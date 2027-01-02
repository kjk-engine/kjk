//! Stateful, sandboxed client-side presentation view WASM host (Phase 3.4a + 3.4b).
//!
//! Reuses [`crate::Host`]'s single `wasmtime::Engine` and `wasm/module-v2` cache.
//! Unlike deterministic sim hooks (which reset linear memory every call), view
//! guests keep a live `Store<ViewStoreData>` across frames, allow non-exported
//! mutable globals and bounded post-init memory growth up to 16 MiB
//! (`MOST_MEMORY_PAGES = 256` via `ResourceLimiter`), bill fuel inside every
//! `"kjk_view"` hostcall, and recover from any `SceneSwap` or trap/fuel fault
//! by instantiating a fresh `Store` from `InstancePre` + calling `kjk_view_init`.

pub mod screens;
pub mod vehicles;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use mod_abi::screens::{SCREENS_CAPABILITY, SCREENS_MODULE};
use mod_abi::view::{
    BREAKER_FAULT_THRESHOLD, BREAKER_MAX_TRIPS, EXPORT_VIEW_ABI_VERSION, EXPORT_VIEW_FRAME,
    EXPORT_VIEW_INIT, EXPORT_VIEW_MEMORY, FUEL_BATCH_BASE, FUEL_LOS_CHECK, FUEL_SINGLE_OP,
    MAX_ACTION_PAYLOAD_BYTES, MAX_ACTIONS_PER_TICK, MAX_AUDIO_GAIN, MAX_AUDIO_LOOPS_PER_MOD,
    MAX_AUDIO_PATH_BYTES, MAX_AUDIO_RATE, MAX_AUDIO_TRIGGERS_PER_FRAME, MAX_BURST_PARTICLES,
    MAX_BUS_KEYS_PER_MOD, MAX_BUS_TEXT_BYTES, MAX_CAMERA_DFOV, MAX_CAMERA_OFFSET_M,
    MAX_GLOBAL_LOS_CHECKS_PER_FRAME, MAX_LIGHT_PULSES_PER_FRAME, MAX_LOS_CHECKS_PER_FRAME,
    MAX_LOS_DISTANCE_M, MAX_VFX_PER_FRAME, MAX_WORLD_MARKERS_PER_FRAME, MIN_AUDIO_GAIN,
    MIN_AUDIO_RATE, MIN_CAMERA_DFOV, VIEW_ABI_VERSION, VIEW_ABI_VERSION_V1, VIEW_FRAME_FUEL,
    VIEW_IMPORT_MODULE, VIEW_INIT_FUEL, ViewCompHeader, ViewEntity, ViewEntityExt, ViewFrameInfo,
    ViewInputState, ViewNoticeHeader, ViewPointerState, ViewScreenPoint, ViewUiEvent,
    WorldMarkerDesc, WorldPickResult, align4, frame_flags, imports, is_safe_mod_rel_path,
    look_steer_flags, look_steer_status, los_status, marker_flags, min_view_abi_for_import,
    view_abi_supported,
};
use mod_abi::view::{
    FUEL_WORLD_PICK, MAX_CURSOR_ICON_BYTES, MAX_PROJECTIONS_PER_FRAME, MAX_UI_EVENTS_PER_FRAME,
    MAX_WORLD_PICK_DISTANCE_M, MAX_WORLD_PICKS_PER_FRAME, cursor_mode, cursor_status, pick_kind,
};
use mod_abi::view_vehicle::{CraftCamera, VIEW_VEHICLE_CAPABILITY, VIEW_VEHICLE_MODULE};
use mod_abi::wasm::{IMPORT_ATAN2_DEG, IMPORT_MODULE, IMPORT_SIN_COS, IMPORT_SIN_COS_DEG};
use wasmparser::types::{EntityType, TypesRef};
use wasmparser::{ValType, Validator};
use wasmtime::{Caller, InstancePre, Linker, Memory, ResourceLimiter, Store, Trap, TypedFunc};

use crate::fault::ModFault;
use crate::host::{Host, atan2_deg};
use crate::validate::{
    FEATURES, MOST_FUNCTIONS, MOST_MEMORY_PAGES, MOST_TABLE_SLOTS, MOST_TABLES, versioned,
};

/// Maximum memory bytes allowed for a view guest (16 MiB = 256 × 64 KiB pages).
const MOST_MEMORY_BYTES: usize = (MOST_MEMORY_PAGES as usize) * 65_536;

/// Allowed `"kjk"` trig imports (shared with sim WASM mods).
const TRIG_IMPORTS: [(&str, &[ValType], &[ValType]); 3] = [
    (IMPORT_SIN_COS_DEG, &[ValType::F32], &[ValType::I64]),
    (IMPORT_SIN_COS, &[ValType::F32], &[ValType::I64]),
    (
        IMPORT_ATAN2_DEG,
        &[ValType::F32, ValType::F32],
        &[ValType::F32],
    ),
];

/// Allowed `"kjk_view"` hostcall imports and their exact signatures.
const VIEW_IMPORTS: [(&str, &[ValType], &[ValType]); 38] = [
    // Reads
    (imports::READ_FRAME_INFO, &[ValType::I32], &[ValType::I32]),
    (
        imports::READ_ENTITIES_BATCH,
        &[ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        imports::READ_ENTITY_BY_ID,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        imports::READ_COMPONENT_BATCH,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        imports::READ_NOTICES_BATCH,
        &[ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    // VFX
    (
        imports::EMIT_VISUAL,
        &[
            ValType::I32,
            ValType::I32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
        ],
        &[ValType::I32],
    ),
    (
        imports::EMIT_BURST,
        &[
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::I32,
            ValType::F32,
            ValType::I32,
        ],
        &[ValType::I32],
    ),
    (
        imports::EMIT_BEAM,
        &[
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::I32,
        ],
        &[ValType::I32],
    ),
    (
        imports::EMIT_LIGHT_PULSE,
        &[
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::I32,
        ],
        &[ValType::I32],
    ),
    (
        imports::EMIT_ENTITY_GLOW,
        &[
            ValType::I32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::I32,
        ],
        &[ValType::I32],
    ),
    // Audio
    (
        imports::EMIT_AUDIO_2D,
        &[ValType::I32, ValType::I32, ValType::F32, ValType::F32],
        &[ValType::I32],
    ),
    (
        imports::EMIT_AUDIO_3D,
        &[
            ValType::I32,
            ValType::I32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::I32,
            ValType::I32,
            ValType::F32,
            ValType::F32,
        ],
        &[ValType::I32],
    ),
    (
        imports::HOLD_AUDIO_LOOP,
        &[
            ValType::I32,
            ValType::I32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
        ],
        &[ValType::I32],
    ),
    (
        imports::STOP_AUDIO_CHANNEL,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    // UiDataBus
    (
        imports::BUS_SET_BOOL,
        &[ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        imports::BUS_SET_I64,
        &[ValType::I32, ValType::I32, ValType::I64],
        &[ValType::I32],
    ),
    (
        imports::BUS_SET_F32,
        &[ValType::I32, ValType::I32, ValType::F32],
        &[ValType::I32],
    ),
    (
        imports::BUS_SET_RATIO,
        &[ValType::I32, ValType::I32, ValType::F32, ValType::F32],
        &[ValType::I32],
    ),
    (
        imports::BUS_SET_STR,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        imports::BUS_SET_COLOR,
        &[
            ValType::I32,
            ValType::I32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
        ],
        &[ValType::I32],
    ),
    (
        imports::BUS_REMOVE,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    // Actions
    (
        imports::SEND_MOD_INPUT,
        &[
            ValType::I32,
            ValType::I32,
            ValType::I32,
            ValType::I32,
            ValType::I32,
        ],
        &[ValType::I32],
    ),
    // Camera (PR 3.4b)
    (
        imports::SET_CAMERA_ADDITIVE,
        &[
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
        ],
        &[ValType::I32],
    ),
    (
        imports::SET_CAMERA_OVERRIDE,
        &[
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
        ],
        &[ValType::I32],
    ),
    // View ABI v2: extended entity state, client view inputs, LOS, look steer, world markers
    (
        imports::READ_ENTITY_EXT,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        imports::READ_ENTITIES_EXT_BATCH,
        &[ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (imports::READ_VIEW_INPUTS, &[ValType::I32], &[ValType::I32]),
    (
        imports::HAS_LOS,
        &[
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
        ],
        &[ValType::I32],
    ),
    (
        imports::SET_LOOK_STEER,
        &[ValType::F32, ValType::F32, ValType::F32, ValType::I32],
        &[ValType::I32],
    ),
    (imports::SET_WORLD_MARKER, &[ValType::I32], &[ValType::I32]),
    // View ABI v3: cursor, pointer, UI events, picks, projection, bus icon and position
    (
        imports::SET_CURSOR_MODE,
        &[ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        imports::READ_POINTER_STATE,
        &[ValType::I32],
        &[ValType::I32],
    ),
    (
        imports::READ_UI_EVENTS,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        imports::PICK_WORLD_AT_CURSOR,
        &[ValType::F32, ValType::F32, ValType::F32, ValType::I32],
        &[ValType::I32],
    ),
    (
        imports::PROJECT_WORLD_TO_SCREEN,
        &[ValType::F32, ValType::F32, ValType::F32, ValType::I32],
        &[ValType::I32],
    ),
    (
        imports::BUS_SET_ICON,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        imports::BUS_SET_POS,
        &[
            ValType::I32,
            ValType::I32,
            ValType::F32,
            ValType::F32,
            ValType::I32,
        ],
        &[ValType::I32],
    ),
    // View ABI v4: the reticle point of an object's posed model
    (
        imports::READ_RETICLE_POINT,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
];

/// Required guest function exports for a view WASM module.
const REQUIRED_VIEW_EXPORTS: [(&str, &[ValType], &[ValType]); 3] = [
    (EXPORT_VIEW_ABI_VERSION, &[], &[ValType::I32]),
    (EXPORT_VIEW_INIT, &[], &[]),
    (EXPORT_VIEW_FRAME, &[], &[]),
];

/// A validated `[view_wasm]` module ready to compile on [`Host`].
#[derive(Clone)]
pub struct ValidatedView {
    mod_id: String,
    bytes: Vec<u8>,
    digest: [u8; 32],
    /// The lowest View ABI version that has every hostcall the module
    /// imports (`min_view_abi_for_import`).
    min_abi: i32,
    capabilities: Vec<&'static str>,
}

impl ValidatedView {
    pub fn mod_id(&self) -> &str {
        &self.mod_id
    }

    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }

    /// The lowest View ABI version that has every hostcall the module
    /// imports.
    pub fn min_abi(&self) -> i32 {
        self.min_abi
    }

    /// The capabilities whose functions the module imports, for example
    /// `kjk.view_vehicle@1`. The mod has to name each of them in its `mod.toml`.
    pub fn capabilities(&self) -> &[&'static str] {
        &self.capabilities
    }
}

fn is_func(types: &TypesRef<'_>, ty: EntityType, params: &[ValType], results: &[ValType]) -> bool {
    let EntityType::Func(id) = ty else {
        return false;
    };
    let wasmparser::CompositeInnerType::Func(func) = &types[id].composite_type.inner else {
        return false;
    };
    func.params() == params && func.results() == results
}

/// Validates a `[view_wasm]` module's bytes against the Phase 3.4a sandbox rules.
///
/// Compared to sim WASM validation:
/// - Allows non-exported mutable globals and post-init `memory.grow` up to
///   16 MiB (`MOST_MEMORY_PAGES = 256`, enforced by `ResourceLimiter`).
/// - Allows ONLY imports from `"kjk"` (trig), `"kjk_view"` and the module of a
///   capability such as `"kjk_view_vehicle_v1"` (exact hostcall signatures);
///   zero WASI, filesystem, or network imports.
/// - Requires exports `memory`, `kjk_view_abi_version() -> i32`,
///   `kjk_view_init()`, and `kjk_view_frame()`.
pub fn validate_view(mod_id: &str, bytes: &[u8]) -> Result<ValidatedView, ModFault> {
    let invalid = |why: String| ModFault::invalid(mod_id, why);

    let types = Validator::new_with_features(FEATURES)
        .validate_all(bytes)
        .map_err(|error| invalid(format!("invalid WebAssembly: {error}")))?;
    let types = types.as_ref();

    let mut min_abi = VIEW_ABI_VERSION_V1;
    let mut capabilities = BTreeSet::new();
    for (module, name, ty) in types.core_imports().into_iter().flatten() {
        let allowed = match module {
            IMPORT_MODULE => TRIG_IMPORTS
                .iter()
                .any(|(imp, p, r)| name == *imp && is_func(&types, ty, p, r)),
            VIEW_IMPORT_MODULE => {
                min_abi = min_abi.max(min_view_abi_for_import(name).unwrap_or(VIEW_ABI_VERSION_V1));
                VIEW_IMPORTS
                    .iter()
                    .any(|(imp, p, r)| name == *imp && is_func(&types, ty, p, r))
            }
            VIEW_VEHICLE_MODULE => {
                capabilities.insert(VIEW_VEHICLE_CAPABILITY);
                (vehicles::IMPORTS.iter()).any(|(own, params)| {
                    name == *own && is_func(&types, ty, params, &[ValType::I32])
                })
            }
            SCREENS_MODULE => {
                capabilities.insert(SCREENS_CAPABILITY);
                (screens::IMPORTS.iter()).any(|(own, params)| {
                    name == *own && is_func(&types, ty, params, &[ValType::I32])
                })
            }
            other if other.starts_with("kjk_view_") && versioned(other).is_some() => {
                let (capability, version) = versioned(other).unwrap_or_else(Default::default);
                return Err(invalid(format!(
                    "it uses `{name}` of the capability `kjk.{capability}@{version}`, which this version of kjk does not have"
                )));
            }
            other => {
                return Err(invalid(format!(
                    "forbidden import module {other:?} (only \"kjk\" and \"kjk_view\" are permitted)"
                )));
            }
        };
        if !allowed {
            return Err(invalid(format!(
                "forbidden or mistyped import `{module}.{name}`"
            )));
        }
    }

    if types.function_count() > MOST_FUNCTIONS {
        return Err(invalid(format!(
            "module has {} functions (limit {MOST_FUNCTIONS})",
            types.function_count()
        )));
    }
    if types.table_count() > MOST_TABLES {
        return Err(invalid(format!(
            "module has {} tables (limit {MOST_TABLES})",
            types.table_count()
        )));
    }
    for index in 0..types.table_count() {
        let table = types.table_at(index);
        if table.initial > MOST_TABLE_SLOTS {
            return Err(invalid(format!(
                "table {index} initial size {} exceeds {MOST_TABLE_SLOTS}",
                table.initial
            )));
        }
        if let Some(max) = table.maximum
            && max > MOST_TABLE_SLOTS
        {
            return Err(invalid(format!(
                "table {index} maximum {max} exceeds {MOST_TABLE_SLOTS}"
            )));
        }
    }

    if types.memory_count() != 1 {
        return Err(invalid(format!(
            "module has {} memories (must have exactly 1)",
            types.memory_count()
        )));
    }
    let mem = types.memory_at(0);
    if mem.shared || mem.memory64 {
        return Err(invalid("memory must be 32-bit and unshared".into()));
    }
    if mem.initial > MOST_MEMORY_PAGES {
        return Err(invalid(format!(
            "initial memory {} pages exceeds {MOST_MEMORY_PAGES} (16 MiB)",
            mem.initial
        )));
    }
    if let Some(max) = mem.maximum
        && max > MOST_MEMORY_PAGES
    {
        return Err(invalid(format!(
            "maximum memory {max} pages exceeds {MOST_MEMORY_PAGES} (16 MiB)"
        )));
    }

    let exports: Vec<(&str, EntityType)> = types.core_exports().into_iter().flatten().collect();
    let export = |name: &str| {
        exports
            .iter()
            .find(|(own, _)| *own == name)
            .map(|(_, ty)| *ty)
    };
    if !matches!(export(EXPORT_VIEW_MEMORY), Some(EntityType::Memory(_))) {
        return Err(invalid(format!(
            "module must export linear memory {EXPORT_VIEW_MEMORY:?}"
        )));
    }
    for (req, params, results) in REQUIRED_VIEW_EXPORTS {
        if !export(req).is_some_and(|ty| is_func(&types, ty, params, results)) {
            return Err(invalid(format!(
                "module missing required export {req:?} with type {params:?} -> {results:?}"
            )));
        }
    }

    Ok(ValidatedView {
        mod_id: mod_id.to_string(),
        bytes: bytes.to_vec(),
        digest: *blake3::hash(bytes).as_bytes(),
        min_abi,
        capabilities: capabilities.into_iter().collect(),
    })
}

/// Line-of-sight predicate provided by the game host for `has_los` (units).
pub type LosChecker = Arc<dyn Fn([f32; 3], [f32; 3]) -> bool + Send + Sync>;

/// The game's world pick for `pick_world_at_cursor` (View ABI v3). It takes
/// the window point `(x, y)` in logical pixels and the farthest distance in
/// metres. The game applies the privacy filter (`view_pick_visible`) before
/// it returns a hit.
pub type WorldPicker = Arc<dyn Fn(f32, f32, f32) -> WorldPickResult + Send + Sync>;

/// The game's projection for `project_world_to_screen` (View ABI v3). It
/// takes a game-space point in metres.
pub type ScreenProjector = Arc<dyn Fn([f32; 3]) -> Option<ViewScreenPoint> + Send + Sync>;

/// Shared read-only per-frame snapshot passed to every mounted view guest.
#[derive(Clone, Default)]
pub struct ViewFrameInput {
    /// Current presented simulation tick, used to limit `send_mod_input` per sim tick.
    pub sim_tick: u64,
    pub info: ViewFrameInfo,
    pub entities: Vec<ViewEntity>,
    /// Extended per-entity state aligned 1:1 with `entities` (View ABI v2).
    pub entities_ext: Vec<ViewEntityExt>,
    /// Shared view input state (mouse/stick deltas + context flags, without
    /// per-mod input tags).
    pub view_inputs: ViewInputState,
    /// Per-mod `ViewInputState` with that mod's own declared `kind = "view"`
    /// tag bits populated (View ABI v2).
    pub view_inputs_by_mod: BTreeMap<String, ViewInputState>,
    /// Optional line-of-sight query against level geometry + closed doors
    /// (`Level::line_unremembered`), billed via `FUEL_LOS_CHECK`, capped at
    /// `MAX_LOS_CHECKS_PER_FRAME` per mod and `MAX_GLOBAL_LOS_CHECKS_PER_FRAME`
    /// across all mods per frame.
    pub los_checker: Option<LosChecker>,
    /// Shared per-frame counter for global `has_los` budget across all mounted
    /// view mods (reset each frame by the host).
    pub global_los_used: Option<Arc<AtomicU32>>,
    /// Public (`all_peers`) mod components keyed by `"<sim_mod_id>:<component_name>"`.
    /// Never contains `authority_components`.
    pub components: BTreeMap<String, Vec<(u32, Vec<u8>)>>,
    /// Discrete `ModNotice` records delivered since the last frame: `(sim_mod_id, tag, payload)`.
    /// Filtered per view mod against `[view_wasm].notices` before delivery.
    pub notices: Vec<(String, u16, Vec<u8>)>,
    /// The mouse cursor and buttons this frame (View ABI v3).
    pub pointer: ViewPointerState,
    /// The HUD's clicks, right clicks and wheel turns for each view mod, by
    /// mod id (View ABI v3).
    pub ui_events_by_mod: BTreeMap<String, Vec<ViewUiEvent>>,
    /// The game's world pick (View ABI v3).
    pub world_picker: Option<WorldPicker>,
    /// The game's projection onto the window (View ABI v3).
    pub projector: Option<ScreenProjector>,
    /// The view mods whose own switchable `[sim]` mode is turned on. Each of
    /// them reads `frame_flags::MODE_ACTIVE` in `read_frame_info`.
    pub mode_active_mods: BTreeSet<String>,
    /// Each object's reticle point on its posed model, in game-space
    /// metres, by entity ID (View ABI v4, `read_reticle_point`).
    pub reticle_points: BTreeMap<u32, [f32; 3]>,
    /// What the player knows of vehicles and star systems (`kjk.view_vehicle@1`).
    pub vehicles: Option<Arc<dyn vehicles::VehicleView>>,
    /// The screens of mods that this player sees (`kjk.view_tables@1`).
    pub screens: Option<Arc<screens::ViewScreens>>,
}

impl ViewFrameInput {
    /// The frame information `mod_id` reads, with `frame_flags::MODE_ACTIVE`
    /// set when that mod's own mode is turned on.
    pub fn info_for(&self, mod_id: &str) -> ViewFrameInfo {
        let mut info = self.info;
        info.flags &= !frame_flags::MODE_ACTIVE;
        if self.mode_active_mods.contains(mod_id) {
            info.flags |= frame_flags::MODE_ACTIVE;
        }
        info
    }
}

impl std::fmt::Debug for ViewFrameInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewFrameInput")
            .field("sim_tick", &self.sim_tick)
            .field("info", &self.info)
            .field("entities", &self.entities.len())
            .field("entities_ext", &self.entities_ext.len())
            .field("view_inputs", &self.view_inputs)
            .field("has_los_checker", &self.los_checker.is_some())
            .field("components", &self.components.len())
            .field("notices", &self.notices.len())
            .field("pointer", &self.pointer)
            .field("ui_events_by_mod", &self.ui_events_by_mod.len())
            .field("has_world_picker", &self.world_picker.is_some())
            .field("has_projector", &self.projector.is_some())
            .field("mode_active_mods", &self.mode_active_mods)
            .field("has_vehicles", &self.vehicles.is_some())
            .finish()
    }
}

/// One typed `UiDataBus` write emitted by a view guest.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewBusValue {
    Bool(bool),
    Int(i64),
    Float(f32),
    Ratio(f32, f32),
    Text(String),
    Color([f32; 3]),
    /// A texture name for a `bind_icon` control, or none to clear the
    /// picture (View ABI v3).
    Icon(Option<String>),
    /// A window position for a `bind_pos` control (View ABI v3).
    Vec2 {
        x: f32,
        y: f32,
        visible: bool,
    },
}

/// The cursor a view mod asked for this frame with `set_cursor_mode`
/// (View ABI v3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewCursorRequest {
    /// A `mod_abi::view::cursor_mode` value.
    pub mode: u32,
    /// A KOTOR cursor texture name, or none for the default arrow.
    pub icon: Option<String>,
}

/// One VFX command emitted by a view guest.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewVfxCommand {
    Visual {
        row: u16,
        entity_id: Option<u32>,
        pos: [f32; 3],
    },
    Burst {
        pos: [f32; 3],
        normal: [f32; 3],
        color: [f32; 3],
        count: u32,
        radius: f32,
        life_ms: u32,
    },
    Beam {
        from: [f32; 3],
        to: [f32; 3],
        color: [f32; 3],
        width: f32,
        life_ms: u32,
    },
    LightPulse {
        pos: [f32; 3],
        color: [f32; 3],
        strength: f32,
        radius: f32,
        life_ms: u32,
    },
    EntityGlow {
        entity_id: u32,
        color: [f32; 3],
        strength: f32,
        life_ms: u32,
    },
}

/// One one-shot audio command emitted by a view guest.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewAudioTrigger {
    Audio2d {
        path: String,
        gain: f32,
        rate: f32,
    },
    Audio3d {
        path: String,
        pos: [f32; 3],
        entity_id: Option<u32>,
        channel: u8,
        gain: f32,
        rate: f32,
    },
}

/// One looping audio hold emitted by a view guest.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewAudioLoop {
    pub path: String,
    pub pos: [f32; 3],
    pub gain: f32,
    pub rate: f32,
}

/// One declared sim mod action call emitted by `send_mod_input`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewModActionCall {
    pub target_mod_id: String,
    pub input_id: String,
    pub payload: Vec<u8>,
}

/// Clamped camera pose emitted by a view guest (PR 3.4b).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewCameraOutput {
    Additive {
        offset: [f32; 3],
        dangles: [f32; 3],
        dfov: f32,
        shake_amp: f32,
        shake_freq: f32,
    },
    Override {
        pos: [f32; 3],
        angles: [f32; 3],
        fov: f32,
        blend: f32,
    },
}

/// Look-angle steering request emitted by a view guest (View ABI v2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewLookSteer {
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub blend: f32,
    pub flags: u32,
}

/// World-space 3D marker projected to the screen by the host (View ABI v2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewWorldMarker {
    pub id: u32,
    pub entity_id: u32,
    pub pos: [f32; 3],
    pub color: [f32; 4],
    pub size_px: f32,
    pub style: u32,
    pub flags: u32,
}

/// All presentation outputs emitted by one view guest in one frame.
/// Discarded completely if `kjk_view_frame()` traps or exhausts fuel.
#[derive(Debug, Clone, Default)]
pub struct ViewFrameOutput {
    pub vfx: Vec<ViewVfxCommand>,
    pub light_pulses_count: usize,
    pub audio_triggers: Vec<ViewAudioTrigger>,
    pub audio_loops: Vec<ViewAudioLoop>,
    pub audio_stops: Vec<(u32, u8)>,
    /// Coalesced per-key bus writes for this frame (bounded by `MAX_BUS_KEYS_PER_MOD`).
    pub bus_writes: BTreeMap<String, ViewBusValue>,
    /// Bus keys removed by `bus_remove` this frame (bounded by `MAX_BUS_KEYS_PER_MOD`).
    pub bus_removals: BTreeSet<String>,
    pub actions: Vec<ViewModActionCall>,
    pub camera: Option<ViewCameraOutput>,
    pub look_steer: Option<ViewLookSteer>,
    pub world_markers: Vec<ViewWorldMarker>,
    pub los_checks_used: u32,
    /// The cursor the mod asked for (View ABI v3). The host refuses the
    /// request while the mod's mode is not active.
    pub cursor: Option<ViewCursorRequest>,
    /// Whether the mod's camera override came while its mode was active, so
    /// the host lets the camera rig stand up to 12 metres from the
    /// controlled character, also while the game is paused.
    pub camera_rig: bool,
    /// Where the camera is beside the player's vehicle (`kjk.view_vehicle@1`). The game holds it
    /// within the limits that `CraftCamera` names.
    pub craft_camera: Option<CraftCamera>,
    /// What the module does with the screens of its mod (`kjk.view_tables@1`).
    pub screens: Vec<screens::ViewScreenCommand>,
    pub world_picks_used: u32,
    pub projections_used: u32,
    pub fuel_used: u64,
    pub hostcall_count: u32,
}

/// Per-mod configuration passed when instantiating a [`ViewGuest`].
#[derive(Debug, Clone, Default)]
pub struct ViewGuestConfig {
    pub mod_id: String,
    pub priority: i32,
    pub load_index: usize,
    /// Declared `[view_wasm].components` subscriptions (`"<sim_mod_id>:<component>"`).
    pub components: Vec<String>,
    /// Declared `[view_wasm].targets` sim mod IDs for `send_mod_input`.
    pub targets: Vec<String>,
    /// Declared `[view_wasm].notices` sim mod IDs for `read_notices_batch`,
    /// numbered 0..len in this list's order.
    pub notices: Vec<String>,
    /// Whether this mod declared `capabilities.view_look_steer = true`.
    pub allow_look_steer: bool,
}

/// Memory/table limiter allowing bounded post-init linear memory growth up to 16 MiB.
struct ViewLimits;

impl ResourceLimiter for ViewLimits {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let cap = maximum.map_or(MOST_MEMORY_BYTES, |m| m.min(MOST_MEMORY_BYTES));
        Ok(desired <= cap)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let cap = maximum.map_or(MOST_TABLE_SLOTS as usize, |m| {
            m.min(MOST_TABLE_SLOTS as usize)
        });
        Ok(desired <= cap)
    }
}

/// Host state attached to a live `Store<ViewStoreData>`.
struct ViewStoreData {
    limits: ViewLimits,
    config: ViewGuestConfig,
    input: Option<Arc<ViewFrameInput>>,
    output: ViewFrameOutput,
    known_bus_keys: BTreeSet<String>,
    actions_on_tick: usize,
    out_of_fuel: bool,
}

/// Compiled view module + pre-linked `InstancePre` for ~12 µs fresh instantiation.
pub struct CompiledView {
    mod_id: String,
    engine: wasmtime::Engine,
    instance_pre: InstancePre<ViewStoreData>,
    min_abi: i32,
    reads_vehicles: bool,
    reads_screens: bool,
}

impl CompiledView {
    pub fn compile(host: &Host, validated: &ValidatedView) -> Result<Self, ModFault> {
        let module = host.compile_raw(&validated.mod_id, &validated.digest, &validated.bytes)?;
        let linker = build_view_linker(&host.engine)
            .map_err(|e| ModFault::invalid(&validated.mod_id, format!("view linker: {e}")))?;
        let instance_pre = linker
            .instantiate_pre(&module)
            .map_err(|e| ModFault::invalid(&validated.mod_id, format!("instantiate_pre: {e}")))?;
        Ok(Self {
            mod_id: validated.mod_id.clone(),
            engine: host.engine.clone(),
            instance_pre,
            min_abi: validated.min_abi,
            reads_vehicles: validated.capabilities.contains(&VIEW_VEHICLE_CAPABILITY),
            reads_screens: validated.capabilities.contains(&SCREENS_CAPABILITY),
        })
    }

    pub fn mod_id(&self) -> &str {
        &self.mod_id
    }
}

/// Outcome of one [`ViewGuest::step`] call.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum ViewStepResult {
    Ok(ViewFrameOutput),
    Fault(ModFault),
    Disabled,
}

/// One mounted stateful view WASM guest with circuit-breaker fault recovery.
pub struct ViewGuest {
    compiled: CompiledView,
    config: ViewGuestConfig,
    store: Option<Store<ViewStoreData>>,
    frame_fn: Option<TypedFunc<(), ()>>,
    scene_generation: u64,
    consecutive_faults: u32,
    breaker_trips: u32,
    disabled_until_scene_swap: bool,
    disabled_for_session: bool,
    last_action_tick: Option<u64>,
    actions_on_tick: usize,
}

impl ViewGuest {
    pub fn new(compiled: CompiledView, config: ViewGuestConfig) -> Result<Self, ModFault> {
        let mut guest = Self {
            compiled,
            config,
            store: None,
            frame_fn: None,
            scene_generation: 0,
            consecutive_faults: 0,
            breaker_trips: 0,
            disabled_until_scene_swap: false,
            disabled_for_session: false,
            last_action_tick: None,
            actions_on_tick: 0,
        };
        guest.instantiate_fresh()?;
        Ok(guest)
    }

    pub fn mod_id(&self) -> &str {
        &self.config.mod_id
    }

    pub fn config(&self) -> &ViewGuestConfig {
        &self.config
    }

    /// Whether the module uses `kjk.view_vehicle@1`. When no module does, the game does not have to
    /// gather what the player knows of vehicles.
    pub fn reads_vehicles(&self) -> bool {
        self.compiled.reads_vehicles
    }

    /// Whether the module uses the screens of its mod (`kjk.view_tables@1`).
    pub fn reads_screens(&self) -> bool {
        self.compiled.reads_screens
    }

    pub fn scene_generation(&self) -> u64 {
        self.scene_generation
    }

    pub fn is_disabled_until_scene_swap(&self) -> bool {
        self.disabled_until_scene_swap
    }

    pub fn is_disabled_for_session(&self) -> bool {
        self.disabled_for_session
    }

    pub fn breaker_trips(&self) -> u32 {
        self.breaker_trips
    }

    /// Resets transient guest state on `SceneSwap`. Clears a first-trip breaker
    /// disable, while keeping a permanent session disable intact.
    pub fn on_scene_swap(&mut self, generation: u64) {
        self.scene_generation = generation;
        self.store = None;
        self.frame_fn = None;
        self.consecutive_faults = 0;
        self.last_action_tick = None;
        self.actions_on_tick = 0;
        if !self.disabled_for_session {
            self.disabled_until_scene_swap = false;
        }
    }

    /// Resets all guest state and circuit-breaker counters for a new session.
    pub fn reset_for_session(&mut self) {
        self.scene_generation = 0;
        self.store = None;
        self.frame_fn = None;
        self.consecutive_faults = 0;
        self.breaker_trips = 0;
        self.disabled_until_scene_swap = false;
        self.disabled_for_session = false;
        self.last_action_tick = None;
        self.actions_on_tick = 0;
    }

    fn instantiate_fresh(&mut self) -> Result<(), ModFault> {
        let data = ViewStoreData {
            limits: ViewLimits,
            config: self.config.clone(),
            input: None,
            output: ViewFrameOutput::default(),
            known_bus_keys: BTreeSet::new(),
            actions_on_tick: 0,
            out_of_fuel: false,
        };
        let mut store = Store::new(&self.compiled.engine, data);
        store.limiter(|s| &mut s.limits);
        store
            .set_fuel(VIEW_INIT_FUEL)
            .map_err(|e| ModFault::invalid(&self.config.mod_id, format!("set init fuel: {e}")))?;
        let instance = self
            .compiled
            .instance_pre
            .instantiate(&mut store)
            .map_err(|e| classify_error(&self.config.mod_id, &store, e))?;

        let abi_fn = instance
            .get_typed_func::<(), i32>(&mut store, EXPORT_VIEW_ABI_VERSION)
            .map_err(|e| ModFault::invalid(&self.config.mod_id, format!("abi export: {e}")))?;
        let version = abi_fn
            .call(&mut store, ())
            .map_err(|e| classify_error(&self.config.mod_id, &store, e))?;
        if !view_abi_supported(version) {
            return Err(ModFault::invalid(
                &self.config.mod_id,
                format!(
                    "view ABI version {version} is unsupported (expected {VIEW_ABI_VERSION_V1} to {VIEW_ABI_VERSION})"
                ),
            ));
        }
        if version < self.compiled.min_abi {
            return Err(ModFault::invalid(
                &self.config.mod_id,
                format!(
                    "view ABI v{version} module imports hostcall(s) from view ABI v{}; return VIEW_ABI_VERSION = {}",
                    self.compiled.min_abi, self.compiled.min_abi
                ),
            ));
        }

        let init_fn = instance
            .get_typed_func::<(), ()>(&mut store, EXPORT_VIEW_INIT)
            .map_err(|e| ModFault::invalid(&self.config.mod_id, format!("init export: {e}")))?;
        init_fn
            .call(&mut store, ())
            .map_err(|e| classify_error(&self.config.mod_id, &store, e))?;

        let frame_fn = instance
            .get_typed_func::<(), ()>(&mut store, EXPORT_VIEW_FRAME)
            .map_err(|e| ModFault::invalid(&self.config.mod_id, format!("frame export: {e}")))?;

        self.store = Some(store);
        self.frame_fn = Some(frame_fn);
        Ok(())
    }

    /// Runs `kjk_view_frame()` once with `input`.
    pub fn step(&mut self, input: Arc<ViewFrameInput>) -> ViewStepResult {
        if self.disabled_for_session || self.disabled_until_scene_swap {
            return ViewStepResult::Disabled;
        }
        if self.store.is_none()
            && let Err(fault) = self.instantiate_fresh()
        {
            self.record_fault();
            return ViewStepResult::Fault(fault);
        }

        let sim_tick = input.sim_tick;
        let prior_actions = if self.last_action_tick == Some(sim_tick) {
            self.actions_on_tick
        } else {
            0
        };
        let store = self.store.as_mut().expect("store instantiated");
        let frame_fn = self.frame_fn.as_ref().expect("frame_fn instantiated");
        store.data_mut().input = Some(input);
        store.data_mut().output = ViewFrameOutput::default();
        store.data_mut().actions_on_tick = prior_actions;
        store.data_mut().out_of_fuel = false;
        if let Err(err) = store.set_fuel(VIEW_FRAME_FUEL) {
            let fault = ModFault::invalid(&self.config.mod_id, format!("set frame fuel: {err}"));
            self.record_fault();
            return ViewStepResult::Fault(fault);
        }

        match frame_fn.call(&mut *store, ()) {
            Ok(()) => {
                let remaining = store.get_fuel().unwrap_or(0);
                let new_actions = store.data().actions_on_tick;
                let mut out = std::mem::take(&mut store.data_mut().output);
                out.fuel_used = VIEW_FRAME_FUEL.saturating_sub(remaining);
                store.data_mut().input = None;
                self.last_action_tick = Some(sim_tick);
                self.actions_on_tick = new_actions;
                self.consecutive_faults = 0;
                ViewStepResult::Ok(out)
            }
            Err(err) => {
                let fault = classify_error(&self.config.mod_id, store, err);
                // Discard partial output and drop the faulted store completely;
                // next frame (if not tripped) instantiates a clean Store from InstancePre.
                self.store = None;
                self.frame_fn = None;
                self.record_fault();
                ViewStepResult::Fault(fault)
            }
        }
    }

    fn record_fault(&mut self) {
        self.consecutive_faults += 1;
        if self.consecutive_faults >= BREAKER_FAULT_THRESHOLD {
            self.consecutive_faults = 0;
            self.breaker_trips += 1;
            if self.breaker_trips >= BREAKER_MAX_TRIPS {
                self.disabled_for_session = true;
                self.disabled_until_scene_swap = true;
            } else {
                self.disabled_until_scene_swap = true;
            }
        }
    }
}

fn classify_error(mod_id: &str, store: &Store<ViewStoreData>, err: wasmtime::Error) -> ModFault {
    if store.data().out_of_fuel {
        return ModFault::FuelExhausted {
            mod_id: mod_id.to_string(),
        };
    }
    if let Some(trap) = err.downcast_ref::<Trap>() {
        if *trap == Trap::OutOfFuel {
            return ModFault::FuelExhausted {
                mod_id: mod_id.to_string(),
            };
        }
        return ModFault::Trap {
            mod_id: mod_id.to_string(),
            why: trap.to_string(),
        };
    }
    ModFault::Trap {
        mod_id: mod_id.to_string(),
        why: err.to_string(),
    }
}

fn debit_fuel(caller: &mut Caller<'_, ViewStoreData>, cost: u64) -> wasmtime::Result<()> {
    caller.data_mut().output.hostcall_count = caller.data().output.hostcall_count.saturating_add(1);
    let remaining = caller.get_fuel().unwrap_or(0);
    if remaining < cost {
        let _ = caller.set_fuel(0);
        caller.data_mut().out_of_fuel = true;
        return Err(wasmtime::Error::new(Trap::OutOfFuel));
    }
    caller.set_fuel(remaining - cost)?;
    Ok(())
}

fn guest_memory(caller: &mut Caller<'_, ViewStoreData>) -> Option<Memory> {
    caller
        .get_export(EXPORT_VIEW_MEMORY)
        .and_then(|e| e.into_memory())
}

fn read_guest_bytes(
    caller: &mut Caller<'_, ViewStoreData>,
    ptr: i32,
    len: i32,
    max_len: usize,
) -> Option<Vec<u8>> {
    let start = usize::try_from(ptr).ok()?;
    let n = usize::try_from(len).ok()?;
    if n > max_len {
        return None;
    }
    let mem = guest_memory(caller)?;
    let data = mem.data(&*caller);
    let end = start.checked_add(n)?;
    Some(data.get(start..end)?.to_vec())
}

fn read_guest_str(
    caller: &mut Caller<'_, ViewStoreData>,
    ptr: i32,
    len: i32,
    max_len: usize,
) -> Option<String> {
    let bytes = read_guest_bytes(caller, ptr, len, max_len)?;
    String::from_utf8(bytes).ok()
}

fn write_guest_bytes(caller: &mut Caller<'_, ViewStoreData>, ptr: i32, bytes: &[u8]) -> bool {
    let Ok(start) = usize::try_from(ptr) else {
        return false;
    };
    let Some(mem) = guest_memory(caller) else {
        return false;
    };
    let data = mem.data_mut(&mut *caller);
    let Some(end) = start.checked_add(bytes.len()) else {
        return false;
    };
    let Some(slot) = data.get_mut(start..end) else {
        return false;
    };
    slot.copy_from_slice(bytes);
    true
}

fn struct_as_bytes<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: All `mod_abi::view` transfer structs are `#[repr(C)]` plain old data
    // with explicit padding and no uninitialized bytes when zero/field initialized.
    unsafe {
        std::slice::from_raw_parts((value as *const T).cast::<u8>(), std::mem::size_of::<T>())
    }
}

fn finite3(x: f32, y: f32, z: f32) -> Option<[f32; 3]> {
    (x.is_finite() && y.is_finite() && z.is_finite()).then_some([x, y, z])
}

fn clamp_rgb(r: f32, g: f32, b: f32) -> [f32; 3] {
    [
        if r.is_finite() {
            r.clamp(0.0, 1.0)
        } else {
            0.0
        },
        if g.is_finite() {
            g.clamp(0.0, 1.0)
        } else {
            0.0
        },
        if b.is_finite() {
            b.clamp(0.0, 1.0)
        } else {
            0.0
        },
    ]
}

fn clamp_gain(gain: f32) -> f32 {
    if gain.is_finite() {
        gain.clamp(MIN_AUDIO_GAIN, MAX_AUDIO_GAIN)
    } else {
        0.0
    }
}

fn clamp_rate(rate: f32) -> f32 {
    if rate.is_finite() {
        rate.clamp(MIN_AUDIO_RATE, MAX_AUDIO_RATE)
    } else {
        1.0
    }
}

fn truncate_utf8(mut s: String, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
    s
}

fn is_valid_bus_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && !key.starts_with('.')
        && !key.ends_with('.')
        && !key.contains("..")
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

fn record_bus_write(data: &mut ViewStoreData, key: String, value: ViewBusValue) -> i32 {
    if !is_valid_bus_key(&key) {
        return -1;
    }
    if !data.known_bus_keys.contains(&key) {
        if data.known_bus_keys.len() >= MAX_BUS_KEYS_PER_MOD {
            return -1;
        }
        data.known_bus_keys.insert(key.clone());
    }
    data.output.bus_removals.remove(&key);
    data.output.bus_writes.insert(key, value);
    0
}

fn record_bus_remove(data: &mut ViewStoreData, key: String) -> i32 {
    if !is_valid_bus_key(&key) {
        return -1;
    }
    if data.known_bus_keys.remove(&key) {
        data.output.bus_writes.remove(&key);
        data.output.bus_removals.insert(key);
    }
    0
}

fn build_view_linker(engine: &wasmtime::Engine) -> wasmtime::Result<Linker<ViewStoreData>> {
    let mut linker = Linker::new(engine);

    // Optional `"kjk"` trig imports.
    let pack = |(sin, cos): (f32, f32)| u64::from(sin.to_bits()) | u64::from(cos.to_bits()) << 32;
    linker.func_wrap(IMPORT_MODULE, IMPORT_SIN_COS_DEG, move |degrees: f32| {
        pack(collision::trig::sin_cos_deg(degrees)) as i64
    })?;
    linker.func_wrap(IMPORT_MODULE, IMPORT_SIN_COS, move |radians: f32| {
        pack(collision::trig::sin_cos(radians)) as i64
    })?;
    linker.func_wrap(IMPORT_MODULE, IMPORT_ATAN2_DEG, atan2_deg)?;

    // --- Reads ---
    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::READ_FRAME_INFO,
        |mut caller: Caller<'_, ViewStoreData>, dst_ptr: i32| -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let data = caller.data();
            let Some(info) = data.input.as_ref().map(|i| i.info_for(&data.config.mod_id)) else {
                return Ok(-1);
            };
            let bytes = struct_as_bytes(&info);
            Ok(if write_guest_bytes(&mut caller, dst_ptr, bytes) {
                bytes.len() as i32
            } else {
                -1
            })
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::READ_ENTITIES_BATCH,
        |mut caller: Caller<'_, ViewStoreData>,
         start: i32,
         dst_ptr: i32,
         dst_cap: i32|
         -> wasmtime::Result<i32> {
            let Ok(start_idx) = usize::try_from(start) else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let Ok(cap_bytes) = usize::try_from(dst_cap) else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let Some(input) = caller.data().input.clone() else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let elem_size = std::mem::size_of::<ViewEntity>();
            let max_count = cap_bytes / elem_size;
            // Frozen View ABI contract: `read_entities_batch` (and
            // `read_entities_ext_batch`) always fills up to `max_count`
            // elements whenever that many remain from `start_idx..`. Guests
            // (including `mod_abi::view::host::EntitiesIter`) rely on a short
            // page (`count < max_count`) to detect EOF without an extra call.
            let slice = input
                .entities
                .get(start_idx..)
                .map(|s| &s[..s.len().min(max_count)])
                .unwrap_or(&[]);
            let byte_len = std::mem::size_of_val(slice);
            debit_fuel(&mut caller, FUEL_BATCH_BASE + (byte_len as u64) / 4)?;
            // `ViewEntity` is `#[repr(C)]` POD with explicit zeroed padding.
            let bytes =
                unsafe { std::slice::from_raw_parts(slice.as_ptr().cast::<u8>(), byte_len) };
            if !write_guest_bytes(&mut caller, dst_ptr, bytes) {
                return Ok(-1);
            }
            Ok(slice.len() as i32)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::READ_ENTITY_BY_ID,
        |mut caller: Caller<'_, ViewStoreData>,
         entity_id: i32,
         dst_ptr: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let id = entity_id as u32;
            let found = caller.data().input.as_ref().and_then(|i| {
                find_entity_index(&i.entities, id).and_then(|idx| i.entities.get(idx).copied())
            });
            let Some(entity) = found else {
                return Ok(0);
            };
            Ok(
                if write_guest_bytes(&mut caller, dst_ptr, struct_as_bytes(&entity)) {
                    1
                } else {
                    -1
                },
            )
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::READ_COMPONENT_BATCH,
        |mut caller: Caller<'_, ViewStoreData>,
         comp_idx: i32,
         start: i32,
         dst_ptr: i32,
         dst_cap: i32|
         -> wasmtime::Result<i32> {
            let Ok(idx) = usize::try_from(comp_idx) else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let Ok(start_idx) = usize::try_from(start) else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let Ok(cap_bytes) = usize::try_from(dst_cap) else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let comp_name = caller.data().config.components.get(idx).cloned();
            let input = caller.data().input.clone();
            let (Some(comp_name), Some(input)) = (comp_name, input) else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let entries = input
                .components
                .get(&comp_name)
                .and_then(|rows| rows.get(start_idx..))
                .unwrap_or(&[]);
            let mut buf = Vec::new();
            let mut count: i32 = 0;
            for (entity_id, payload) in entries {
                let Ok(len_u16) = u16::try_from(payload.len()) else {
                    continue;
                };
                let padded = align4(payload.len());
                let rec_len = std::mem::size_of::<ViewCompHeader>() + padded;
                if buf.len() + rec_len > cap_bytes {
                    break;
                }
                let hdr = ViewCompHeader {
                    entity_id: *entity_id,
                    len: len_u16,
                    pad: 0,
                };
                buf.extend_from_slice(struct_as_bytes(&hdr));
                buf.extend_from_slice(payload);
                buf.resize(buf.len() + (padded - payload.len()), 0);
                count += 1;
            }
            debit_fuel(&mut caller, FUEL_BATCH_BASE + (buf.len() as u64) / 4)?;
            if !write_guest_bytes(&mut caller, dst_ptr, &buf) {
                return Ok(-1);
            }
            Ok(count)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::READ_NOTICES_BATCH,
        |mut caller: Caller<'_, ViewStoreData>,
         start: i32,
         dst_ptr: i32,
         dst_cap: i32|
         -> wasmtime::Result<i32> {
            let Ok(start_idx) = usize::try_from(start) else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let Ok(cap_bytes) = usize::try_from(dst_cap) else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let Some(input) = caller.data().input.clone() else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let subscriptions = caller.data().config.notices.clone();
            let mut buf = Vec::new();
            let mut count: i32 = 0;
            let subscribed = input.notices.iter().filter_map(|(src_mod, tag, payload)| {
                let sub_idx = subscriptions.iter().position(|id| id == src_mod)?;
                let mod_index = u16::try_from(sub_idx).ok()?;
                Some((mod_index, *tag, payload))
            });
            for (mod_index, tag, payload) in subscribed.skip(start_idx) {
                let Ok(len_u16) = u16::try_from(payload.len()) else {
                    continue;
                };
                let padded = align4(payload.len());
                let rec_len = std::mem::size_of::<ViewNoticeHeader>() + padded;
                if buf.len() + rec_len > cap_bytes {
                    break;
                }
                let hdr = ViewNoticeHeader {
                    mod_index,
                    tag,
                    len: len_u16,
                    pad: 0,
                };
                buf.extend_from_slice(struct_as_bytes(&hdr));
                buf.extend_from_slice(payload);
                buf.resize(buf.len() + (padded - payload.len()), 0);
                count += 1;
            }
            debit_fuel(&mut caller, FUEL_BATCH_BASE + (buf.len() as u64) / 4)?;
            if !write_guest_bytes(&mut caller, dst_ptr, &buf) {
                return Ok(-1);
            }
            Ok(count)
        },
    )?;

    // --- VFX ---
    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::EMIT_VISUAL,
        |mut caller: Caller<'_, ViewStoreData>,
         row: i32,
         entity_id: i32,
         x: f32,
         y: f32,
         z: f32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(pos) = finite3(x, y, z) else {
                return Ok(-1);
            };
            let Ok(row_u16) = u16::try_from(row) else {
                return Ok(-1);
            };
            let out = &mut caller.data_mut().output;
            if out.vfx.len() >= MAX_VFX_PER_FRAME {
                return Ok(-1);
            }
            let entity = (entity_id as u32 != mod_abi::NO_ID).then_some(entity_id as u32);
            out.vfx.push(ViewVfxCommand::Visual {
                row: row_u16,
                entity_id: entity,
                pos,
            });
            Ok(0)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::EMIT_BURST,
        |mut caller: Caller<'_, ViewStoreData>,
         x: f32,
         y: f32,
         z: f32,
         nx: f32,
         ny: f32,
         nz: f32,
         r: f32,
         g: f32,
         b: f32,
         count: i32,
         radius: f32,
         life_ms: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let (Some(pos), Some(normal)) = (finite3(x, y, z), finite3(nx, ny, nz)) else {
                return Ok(-1);
            };
            let out = &mut caller.data_mut().output;
            if out.vfx.len() >= MAX_VFX_PER_FRAME {
                return Ok(-1);
            }
            let clamped_count = (count.max(1) as u32).min(MAX_BURST_PARTICLES);
            let clamped_radius = if radius.is_finite() {
                radius.clamp(0.05, 16.0)
            } else {
                0.5
            };
            let clamped_life = (life_ms.max(16) as u32).min(10_000);
            out.vfx.push(ViewVfxCommand::Burst {
                pos,
                normal,
                color: clamp_rgb(r, g, b),
                count: clamped_count,
                radius: clamped_radius,
                life_ms: clamped_life,
            });
            Ok(0)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::EMIT_BEAM,
        |mut caller: Caller<'_, ViewStoreData>,
         x0: f32,
         y0: f32,
         z0: f32,
         x1: f32,
         y1: f32,
         z1: f32,
         r: f32,
         g: f32,
         b: f32,
         width: f32,
         life_ms: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let (Some(from), Some(to)) = (finite3(x0, y0, z0), finite3(x1, y1, z1)) else {
                return Ok(-1);
            };
            let out = &mut caller.data_mut().output;
            if out.vfx.len() >= MAX_VFX_PER_FRAME {
                return Ok(-1);
            }
            let clamped_width = if width.is_finite() {
                width.clamp(0.01, 2.0)
            } else {
                0.1
            };
            let clamped_life = (life_ms.max(16) as u32).min(10_000);
            out.vfx.push(ViewVfxCommand::Beam {
                from,
                to,
                color: clamp_rgb(r, g, b),
                width: clamped_width,
                life_ms: clamped_life,
            });
            Ok(0)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::EMIT_LIGHT_PULSE,
        |mut caller: Caller<'_, ViewStoreData>,
         x: f32,
         y: f32,
         z: f32,
         r: f32,
         g: f32,
         b: f32,
         strength: f32,
         radius: f32,
         life_ms: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(pos) = finite3(x, y, z) else {
                return Ok(-1);
            };
            let out = &mut caller.data_mut().output;
            if out.vfx.len() >= MAX_VFX_PER_FRAME
                || out.light_pulses_count >= MAX_LIGHT_PULSES_PER_FRAME
            {
                return Ok(-1);
            }
            out.light_pulses_count += 1;
            out.vfx.push(ViewVfxCommand::LightPulse {
                pos,
                color: clamp_rgb(r, g, b),
                strength: if strength.is_finite() {
                    strength.clamp(0.0, 20.0)
                } else {
                    1.0
                },
                radius: if radius.is_finite() {
                    radius.clamp(0.1, 20.0)
                } else {
                    2.0
                },
                life_ms: (life_ms.max(16) as u32).min(5_000),
            });
            Ok(0)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::EMIT_ENTITY_GLOW,
        |mut caller: Caller<'_, ViewStoreData>,
         entity_id: i32,
         r: f32,
         g: f32,
         b: f32,
         strength: f32,
         life_ms: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let out = &mut caller.data_mut().output;
            if out.vfx.len() >= MAX_VFX_PER_FRAME
                || out.light_pulses_count >= MAX_LIGHT_PULSES_PER_FRAME
            {
                return Ok(-1);
            }
            out.light_pulses_count += 1;
            out.vfx.push(ViewVfxCommand::EntityGlow {
                entity_id: entity_id as u32,
                color: clamp_rgb(r, g, b),
                strength: if strength.is_finite() {
                    strength.clamp(0.0, 10.0)
                } else {
                    1.0
                },
                life_ms: (life_ms.max(16) as u32).min(5_000),
            });
            Ok(0)
        },
    )?;

    // --- Audio ---
    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::EMIT_AUDIO_2D,
        |mut caller: Caller<'_, ViewStoreData>,
         path_ptr: i32,
         path_len: i32,
         gain: f32,
         rate: f32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(path) = read_guest_str(&mut caller, path_ptr, path_len, MAX_AUDIO_PATH_BYTES)
            else {
                return Ok(-1);
            };
            if !is_safe_mod_rel_path(&path) {
                return Ok(-1);
            }
            let out = &mut caller.data_mut().output;
            if out.audio_triggers.len() >= MAX_AUDIO_TRIGGERS_PER_FRAME {
                return Ok(-1);
            }
            out.audio_triggers.push(ViewAudioTrigger::Audio2d {
                path,
                gain: clamp_gain(gain),
                rate: clamp_rate(rate),
            });
            Ok(0)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::EMIT_AUDIO_3D,
        |mut caller: Caller<'_, ViewStoreData>,
         path_ptr: i32,
         path_len: i32,
         x: f32,
         y: f32,
         z: f32,
         entity_id: i32,
         channel: i32,
         gain: f32,
         rate: f32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(pos) = finite3(x, y, z) else {
                return Ok(-1);
            };
            let Some(path) = read_guest_str(&mut caller, path_ptr, path_len, MAX_AUDIO_PATH_BYTES)
            else {
                return Ok(-1);
            };
            if !is_safe_mod_rel_path(&path) {
                return Ok(-1);
            }
            let out = &mut caller.data_mut().output;
            if out.audio_triggers.len() >= MAX_AUDIO_TRIGGERS_PER_FRAME {
                return Ok(-1);
            }
            let entity = (entity_id as u32 != mod_abi::NO_ID).then_some(entity_id as u32);
            out.audio_triggers.push(ViewAudioTrigger::Audio3d {
                path,
                pos,
                entity_id: entity,
                channel: (channel & 0xFF) as u8,
                gain: clamp_gain(gain),
                rate: clamp_rate(rate),
            });
            Ok(0)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::HOLD_AUDIO_LOOP,
        |mut caller: Caller<'_, ViewStoreData>,
         path_ptr: i32,
         path_len: i32,
         x: f32,
         y: f32,
         z: f32,
         gain: f32,
         rate: f32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(pos) = finite3(x, y, z) else {
                return Ok(-1);
            };
            let Some(path) = read_guest_str(&mut caller, path_ptr, path_len, MAX_AUDIO_PATH_BYTES)
            else {
                return Ok(-1);
            };
            if !is_safe_mod_rel_path(&path) {
                return Ok(-1);
            }
            let out = &mut caller.data_mut().output;
            if out.audio_loops.len() >= MAX_AUDIO_LOOPS_PER_MOD {
                return Ok(-1);
            }
            out.audio_loops.push(ViewAudioLoop {
                path,
                pos,
                gain: clamp_gain(gain),
                rate: clamp_rate(rate),
            });
            Ok(0)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::STOP_AUDIO_CHANNEL,
        |mut caller: Caller<'_, ViewStoreData>,
         entity_id: i32,
         channel: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let out = &mut caller.data_mut().output;
            if out.audio_stops.len() >= MAX_AUDIO_TRIGGERS_PER_FRAME {
                return Ok(-1);
            }
            out.audio_stops
                .push((entity_id as u32, (channel & 0xFF) as u8));
            Ok(0)
        },
    )?;

    // --- UiDataBus ---
    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_BOOL,
        |mut caller: Caller<'_, ViewStoreData>,
         key_ptr: i32,
         key_len: i32,
         val: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(key) = read_guest_str(&mut caller, key_ptr, key_len, 64) else {
                return Ok(-1);
            };
            Ok(record_bus_write(
                caller.data_mut(),
                key,
                ViewBusValue::Bool(val != 0),
            ))
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_I64,
        |mut caller: Caller<'_, ViewStoreData>,
         key_ptr: i32,
         key_len: i32,
         val: i64|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(key) = read_guest_str(&mut caller, key_ptr, key_len, 64) else {
                return Ok(-1);
            };
            Ok(record_bus_write(
                caller.data_mut(),
                key,
                ViewBusValue::Int(val),
            ))
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_F32,
        |mut caller: Caller<'_, ViewStoreData>,
         key_ptr: i32,
         key_len: i32,
         val: f32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(key) = read_guest_str(&mut caller, key_ptr, key_len, 64) else {
                return Ok(-1);
            };
            Ok(record_bus_write(
                caller.data_mut(),
                key,
                ViewBusValue::Float(if val.is_finite() { val } else { 0.0 }),
            ))
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_RATIO,
        |mut caller: Caller<'_, ViewStoreData>,
         key_ptr: i32,
         key_len: i32,
         cur: f32,
         max: f32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(key) = read_guest_str(&mut caller, key_ptr, key_len, 64) else {
                return Ok(-1);
            };
            Ok(record_bus_write(
                caller.data_mut(),
                key,
                ViewBusValue::Ratio(
                    if cur.is_finite() { cur } else { 0.0 },
                    if max.is_finite() { max } else { 1.0 },
                ),
            ))
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_STR,
        |mut caller: Caller<'_, ViewStoreData>,
         key_ptr: i32,
         key_len: i32,
         val_ptr: i32,
         val_len: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(key) = read_guest_str(&mut caller, key_ptr, key_len, 64) else {
                return Ok(-1);
            };
            let Some(raw) = read_guest_str(&mut caller, val_ptr, val_len, 512) else {
                return Ok(-1);
            };
            let text = truncate_utf8(raw, MAX_BUS_TEXT_BYTES);
            Ok(record_bus_write(
                caller.data_mut(),
                key,
                ViewBusValue::Text(text),
            ))
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_COLOR,
        |mut caller: Caller<'_, ViewStoreData>,
         key_ptr: i32,
         key_len: i32,
         r: f32,
         g: f32,
         b: f32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(key) = read_guest_str(&mut caller, key_ptr, key_len, 64) else {
                return Ok(-1);
            };
            Ok(record_bus_write(
                caller.data_mut(),
                key,
                ViewBusValue::Color(clamp_rgb(r, g, b)),
            ))
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::BUS_REMOVE,
        |mut caller: Caller<'_, ViewStoreData>,
         key_ptr: i32,
         key_len: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(key) = read_guest_str(&mut caller, key_ptr, key_len, 64) else {
                return Ok(-1);
            };
            Ok(record_bus_remove(caller.data_mut(), key))
        },
    )?;

    // --- Actions ---
    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::SEND_MOD_INPUT,
        |mut caller: Caller<'_, ViewStoreData>,
         target_idx: i32,
         input_id_ptr: i32,
         input_id_len: i32,
         payload_ptr: i32,
         payload_len: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Ok(idx) = usize::try_from(target_idx) else {
                return Ok(-1);
            };
            let Some(target_mod_id) = caller.data().config.targets.get(idx).cloned() else {
                return Ok(-1);
            };
            let Some(input_id) = read_guest_str(&mut caller, input_id_ptr, input_id_len, 64) else {
                return Ok(-1);
            };
            if input_id.is_empty() {
                return Ok(-1);
            }
            let Some(payload) = read_guest_bytes(
                &mut caller,
                payload_ptr,
                payload_len,
                MAX_ACTION_PAYLOAD_BYTES,
            ) else {
                return Ok(-1);
            };
            let data = caller.data_mut();
            if data.actions_on_tick >= MAX_ACTIONS_PER_TICK {
                return Ok(-1);
            }
            data.actions_on_tick += 1;
            data.output.actions.push(ViewModActionCall {
                target_mod_id,
                input_id,
                payload,
            });
            Ok(0)
        },
    )?;

    // --- Camera (PR 3.4b) ---
    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::SET_CAMERA_ADDITIVE,
        |mut caller: Caller<'_, ViewStoreData>,
         ox: f32,
         oy: f32,
         oz: f32,
         dpitch: f32,
         dyaw: f32,
         droll: f32,
         dfov: f32,
         shake_amp: f32,
         shake_freq: f32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let (Some(mut offset), Some(dangles)) =
                (finite3(ox, oy, oz), finite3(dpitch, dyaw, droll))
            else {
                return Ok(-1);
            };
            let len_sq = offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2];
            if len_sq > MAX_CAMERA_OFFSET_M * MAX_CAMERA_OFFSET_M {
                let scale = MAX_CAMERA_OFFSET_M / len_sq.sqrt();
                offset = [offset[0] * scale, offset[1] * scale, offset[2] * scale];
            }
            let clamped_dfov = if dfov.is_finite() {
                dfov.clamp(MIN_CAMERA_DFOV, MAX_CAMERA_DFOV)
            } else {
                0.0
            };
            let clamped_amp = if shake_amp.is_finite() {
                shake_amp.clamp(0.0, 10.0)
            } else {
                0.0
            };
            let clamped_freq = if shake_freq.is_finite() {
                shake_freq.clamp(0.0, 60.0)
            } else {
                0.0
            };
            caller.data_mut().output.camera = Some(ViewCameraOutput::Additive {
                offset,
                dangles: [
                    dangles[0].clamp(-89.0, 89.0),
                    dangles[1].clamp(-180.0, 180.0),
                    dangles[2].clamp(-45.0, 45.0),
                ],
                dfov: clamped_dfov,
                shake_amp: clamped_amp,
                shake_freq: clamped_freq,
            });
            Ok(0)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::SET_CAMERA_OVERRIDE,
        |mut caller: Caller<'_, ViewStoreData>,
         px: f32,
         py: f32,
         pz: f32,
         pitch: f32,
         yaw: f32,
         roll: f32,
         fov: f32,
         blend: f32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let (Some(pos), Some(angles)) = (finite3(px, py, pz), finite3(pitch, yaw, roll)) else {
                return Ok(-1);
            };
            let clamped_fov = if fov.is_finite() {
                fov.clamp(20.0, 120.0)
            } else {
                55.0
            };
            let clamped_blend = if blend.is_finite() {
                blend.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let rig = mode_active(caller.data());
            let out = &mut caller.data_mut().output;
            out.camera = Some(ViewCameraOutput::Override {
                pos,
                angles: [
                    angles[0].clamp(-89.0, 89.0),
                    angles[1],
                    angles[2].clamp(-45.0, 45.0),
                ],
                fov: clamped_fov,
                blend: clamped_blend,
            });
            out.camera_rig = rig;
            Ok(0)
        },
    )?;

    // --- View ABI v2 ---
    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::READ_ENTITY_EXT,
        |mut caller: Caller<'_, ViewStoreData>,
         entity_id: i32,
         dst_ptr: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let id = entity_id as u32;
            let found = caller.data().input.as_ref().and_then(|input| {
                let idx = find_entity_index(&input.entities, id)?;
                input.entities_ext.get(idx).copied()
            });
            let Some(ext) = found else {
                return Ok(0);
            };
            Ok(
                if write_guest_bytes(&mut caller, dst_ptr, struct_as_bytes(&ext)) {
                    1
                } else {
                    -1
                },
            )
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::READ_ENTITIES_EXT_BATCH,
        |mut caller: Caller<'_, ViewStoreData>,
         start: i32,
         dst_ptr: i32,
         dst_cap: i32|
         -> wasmtime::Result<i32> {
            let (Ok(start_idx), Ok(cap_bytes)) = (usize::try_from(start), usize::try_from(dst_cap))
            else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let Some(input) = caller.data().input.clone() else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let elem_size = std::mem::size_of::<ViewEntityExt>();
            let max_count = cap_bytes / elem_size;
            let slice = input
                .entities_ext
                .get(start_idx..)
                .map(|s| &s[..s.len().min(max_count)])
                .unwrap_or(&[]);
            let byte_len = std::mem::size_of_val(slice);
            debit_fuel(&mut caller, FUEL_BATCH_BASE + (byte_len as u64) / 4)?;
            // `ViewEntityExt` is `#[repr(C)]` POD with explicit zeroed padding.
            let bytes =
                unsafe { std::slice::from_raw_parts(slice.as_ptr().cast::<u8>(), byte_len) };
            if !write_guest_bytes(&mut caller, dst_ptr, bytes) {
                return Ok(-1);
            }
            Ok(slice.len() as i32)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::READ_VIEW_INPUTS,
        |mut caller: Caller<'_, ViewStoreData>, dst_ptr: i32| -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let state = {
                let data = caller.data();
                let Some(input) = data.input.as_ref() else {
                    return Ok(-1);
                };
                input
                    .view_inputs_by_mod
                    .get(&data.config.mod_id)
                    .copied()
                    .unwrap_or(input.view_inputs)
            };
            let bytes = struct_as_bytes(&state);
            Ok(if write_guest_bytes(&mut caller, dst_ptr, bytes) {
                bytes.len() as i32
            } else {
                -1
            })
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::HAS_LOS,
        |mut caller: Caller<'_, ViewStoreData>,
         ax: f32,
         ay: f32,
         az: f32,
         bx: f32,
         by: f32,
         bz: f32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_LOS_CHECK)?;
            let (Some(a), Some(b)) = (finite3(ax, ay, az), finite3(bx, by, bz)) else {
                return Ok(los_status::INVALID);
            };
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let dz = b[2] - a[2];
            let dist_sq = dx * dx + dy * dy + dz * dz;
            if !dist_sq.is_finite() || dist_sq > MAX_LOS_DISTANCE_M * MAX_LOS_DISTANCE_M {
                return Ok(los_status::INVALID);
            }
            let used = caller.data().output.los_checks_used;
            if used as usize >= MAX_LOS_CHECKS_PER_FRAME {
                return Ok(los_status::BUDGET_EXHAUSTED);
            }
            let (checker, global_counter) = match caller.data().input.as_ref() {
                Some(input) => (input.los_checker.clone(), input.global_los_used.clone()),
                None => (None, None),
            };
            let Some(checker) = checker else {
                return Ok(los_status::INVALID);
            };
            if let Some(counter) = global_counter {
                let reserved = counter
                    .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                        ((n as usize) < MAX_GLOBAL_LOS_CHECKS_PER_FRAME).then_some(n + 1)
                    })
                    .is_ok();
                if !reserved {
                    return Ok(los_status::BUDGET_EXHAUSTED);
                }
            }
            caller.data_mut().output.los_checks_used = used + 1;
            let clear = checker(a, b);
            Ok(if clear {
                los_status::CLEAR
            } else {
                los_status::BLOCKED
            })
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::SET_LOOK_STEER,
        |mut caller: Caller<'_, ViewStoreData>,
         yaw_deg: f32,
         pitch_deg: f32,
         blend: f32,
         flags: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            if !yaw_deg.is_finite() || !pitch_deg.is_finite() || !blend.is_finite() {
                return Ok(look_steer_status::INVALID);
            }
            let permitted = {
                let data = caller.data();
                data.config.allow_look_steer
                    && data
                        .input
                        .as_ref()
                        .is_some_and(|i| (i.info.flags & frame_flags::LOOK_STEER_ALLOWED) != 0)
            };
            if !permitted {
                return Ok(look_steer_status::DENIED);
            }
            caller.data_mut().output.look_steer = Some(ViewLookSteer {
                yaw_deg,
                pitch_deg: pitch_deg.clamp(-89.0, 89.0),
                blend: blend.clamp(0.0, 1.0),
                flags: (flags as u32) & look_steer_flags::ALL,
            });
            Ok(look_steer_status::OK)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::SET_WORLD_MARKER,
        |mut caller: Caller<'_, ViewStoreData>, desc_ptr: i32| -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let desc_size = std::mem::size_of::<WorldMarkerDesc>();
            let Some(raw) = read_guest_bytes(&mut caller, desc_ptr, desc_size as i32, desc_size)
            else {
                return Ok(-1);
            };
            if raw.len() != desc_size {
                return Ok(-1);
            }
            let mut desc = WorldMarkerDesc::default();
            // `WorldMarkerDesc` is `#[repr(C)]` POD with size 64, align 4.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    raw.as_ptr(),
                    (&raw mut desc).cast::<u8>(),
                    desc_size,
                );
            }
            if desc.size as usize != desc_size || desc.reserved != [0; 3] {
                return Ok(-1);
            }
            if (desc.flags & !marker_flags::ALL) != 0 {
                return Ok(-1);
            }
            let Some(pos) = finite3(desc.pos[0], desc.pos[1], desc.pos[2]) else {
                return Ok(-1);
            };
            let rgb = clamp_rgb(desc.color[0], desc.color[1], desc.color[2]);
            let alpha = if desc.color[3].is_finite() {
                desc.color[3].clamp(0.0, 1.0)
            } else {
                1.0
            };
            let size = if desc.size_px.is_finite() {
                desc.size_px.clamp(4.0, 128.0)
            } else {
                20.0
            };
            let out = &mut caller.data_mut().output;
            let marker = ViewWorldMarker {
                id: desc.id,
                entity_id: desc.entity_id,
                pos,
                color: [rgb[0], rgb[1], rgb[2], alpha],
                size_px: size,
                style: desc.style,
                flags: desc.flags,
            };
            if let Some(existing) = out.world_markers.iter_mut().find(|m| m.id == marker.id) {
                *existing = marker;
                return Ok(0);
            }
            if out.world_markers.len() >= MAX_WORLD_MARKERS_PER_FRAME {
                return Ok(-1);
            }
            out.world_markers.push(marker);
            Ok(0)
        },
    )?;

    add_v3_hostcalls(&mut linker)?;
    screens::register(&mut linker)?;
    vehicles::register(&mut linker)?;
    Ok(linker)
}

/// Whether the store's mod has its own switchable mode turned on this frame.
fn mode_active(data: &ViewStoreData) -> bool {
    data.input
        .as_ref()
        .is_some_and(|input| input.mode_active_mods.contains(&data.config.mod_id))
}

/// Whether `name` reads as a texture name (a resref): letters, digits and
/// underscores, at most `MAX_CURSOR_ICON_BYTES` bytes.
fn is_resref(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_CURSOR_ICON_BYTES
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Reads an optional texture name. An empty name is `Some(None)` and a bad
/// one is `None`.
fn read_icon(caller: &mut Caller<'_, ViewStoreData>, ptr: i32, len: i32) -> Option<Option<String>> {
    if len == 0 {
        return Some(None);
    }
    let icon = read_guest_str(caller, ptr, len, MAX_CURSOR_ICON_BYTES)?;
    is_resref(&icon).then(|| Some(icon.to_ascii_lowercase()))
}

/// The View ABI v3 hostcalls: the cursor, the pointer, UI events, world
/// picks, projection and the bus icon and position writes.
fn add_v3_hostcalls(linker: &mut Linker<ViewStoreData>) -> wasmtime::Result<()> {
    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::SET_CURSOR_MODE,
        |mut caller: Caller<'_, ViewStoreData>,
         mode: i32,
         icon_ptr: i32,
         icon_len: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Ok(mode) = u32::try_from(mode) else {
                return Ok(cursor_status::INVALID);
            };
            if mode > cursor_mode::MAX {
                return Ok(cursor_status::INVALID);
            }
            let Some(icon) = read_icon(&mut caller, icon_ptr, icon_len) else {
                return Ok(cursor_status::INVALID);
            };
            if !mode_active(caller.data()) {
                return Ok(cursor_status::DENIED);
            }
            caller.data_mut().output.cursor = Some(ViewCursorRequest { mode, icon });
            Ok(cursor_status::OK)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::READ_POINTER_STATE,
        |mut caller: Caller<'_, ViewStoreData>, dst_ptr: i32| -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(pointer) = caller.data().input.as_ref().map(|i| i.pointer) else {
                return Ok(-1);
            };
            let bytes = struct_as_bytes(&pointer);
            Ok(if write_guest_bytes(&mut caller, dst_ptr, bytes) {
                bytes.len() as i32
            } else {
                -1
            })
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::READ_UI_EVENTS,
        |mut caller: Caller<'_, ViewStoreData>,
         dst_ptr: i32,
         dst_cap: i32|
         -> wasmtime::Result<i32> {
            let Ok(cap) = usize::try_from(dst_cap) else {
                debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
                return Ok(-1);
            };
            let events: Vec<ViewUiEvent> = {
                let data = caller.data();
                data.input
                    .as_ref()
                    .and_then(|input| input.ui_events_by_mod.get(&data.config.mod_id))
                    .map(|events| {
                        let n = events.len().min(cap).min(MAX_UI_EVENTS_PER_FRAME);
                        events[..n].to_vec()
                    })
                    .unwrap_or_else(Vec::new)
            };
            debit_fuel(
                &mut caller,
                FUEL_BATCH_BASE + FUEL_SINGLE_OP * events.len() as u64,
            )?;
            let bytes: Vec<u8> = events
                .iter()
                .flat_map(|event| struct_as_bytes(event).iter().copied())
                .collect();
            if !bytes.is_empty() && !write_guest_bytes(&mut caller, dst_ptr, &bytes) {
                return Ok(-1);
            }
            Ok(events.len() as i32)
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::PICK_WORLD_AT_CURSOR,
        |mut caller: Caller<'_, ViewStoreData>,
         x: f32,
         y: f32,
         max_dist: f32,
         dst_ptr: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_WORLD_PICK)?;
            if !x.is_finite() || !y.is_finite() || !max_dist.is_finite() || max_dist <= 0.0 {
                return Ok(-1);
            }
            let used = caller.data().output.world_picks_used;
            if used as usize >= MAX_WORLD_PICKS_PER_FRAME {
                return Ok(-2);
            }
            caller.data_mut().output.world_picks_used = used + 1;
            let picker = caller
                .data()
                .input
                .as_ref()
                .and_then(|input| input.world_picker.clone());
            let result = picker.map_or_else(
                || WorldPickResult {
                    hit_kind: pick_kind::NONE,
                    entity_id: mod_abi::NO_ID,
                    ..WorldPickResult::default()
                },
                |pick| pick(x, y, max_dist.min(MAX_WORLD_PICK_DISTANCE_M)),
            );
            let bytes = struct_as_bytes(&result);
            Ok(if write_guest_bytes(&mut caller, dst_ptr, bytes) {
                bytes.len() as i32
            } else {
                -1
            })
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::PROJECT_WORLD_TO_SCREEN,
        |mut caller: Caller<'_, ViewStoreData>,
         x: f32,
         y: f32,
         z: f32,
         dst_ptr: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(pos) = finite3(x, y, z) else {
                return Ok(-1);
            };
            let used = caller.data().output.projections_used;
            if used as usize >= MAX_PROJECTIONS_PER_FRAME {
                return Ok(-2);
            }
            caller.data_mut().output.projections_used = used + 1;
            let projector = caller
                .data()
                .input
                .as_ref()
                .and_then(|input| input.projector.clone());
            let Some(point) = projector.and_then(|project| project(pos)) else {
                return Ok(-1);
            };
            let bytes = struct_as_bytes(&point);
            Ok(if write_guest_bytes(&mut caller, dst_ptr, bytes) {
                bytes.len() as i32
            } else {
                -1
            })
        },
    )?;

    // The point is written only for an object the mod may see, which is
    // one in this frame's entity list.
    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::READ_RETICLE_POINT,
        |mut caller: Caller<'_, ViewStoreData>,
         entity_id: i32,
         dst_ptr: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let id = entity_id as u32;
            let point = caller.data().input.as_ref().and_then(|input| {
                input
                    .entities
                    .binary_search_by_key(&id, |entity| entity.id)
                    .ok()?;
                input.reticle_points.get(&id).copied()
            });
            let Some(point) = point else {
                return Ok(0);
            };
            let mut bytes = [0u8; 12];
            for (slot, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(point) {
                slot.copy_from_slice(&value.to_le_bytes());
            }
            Ok(if write_guest_bytes(&mut caller, dst_ptr, &bytes) {
                bytes.len() as i32
            } else {
                -1
            })
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_ICON,
        |mut caller: Caller<'_, ViewStoreData>,
         key_ptr: i32,
         key_len: i32,
         icon_ptr: i32,
         icon_len: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(key) = read_guest_str(&mut caller, key_ptr, key_len, 64) else {
                return Ok(-1);
            };
            let Some(icon) = read_icon(&mut caller, icon_ptr, icon_len) else {
                return Ok(-1);
            };
            Ok(record_bus_write(
                caller.data_mut(),
                key,
                ViewBusValue::Icon(icon),
            ))
        },
    )?;

    linker.func_wrap(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_POS,
        |mut caller: Caller<'_, ViewStoreData>,
         key_ptr: i32,
         key_len: i32,
         x: f32,
         y: f32,
         visible: i32|
         -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let Some(key) = read_guest_str(&mut caller, key_ptr, key_len, 64) else {
                return Ok(-1);
            };
            if !x.is_finite() || !y.is_finite() {
                return Ok(-1);
            }
            Ok(record_bus_write(
                caller.data_mut(),
                key,
                ViewBusValue::Vec2 {
                    x,
                    y,
                    visible: visible != 0,
                },
            ))
        },
    )?;
    Ok(())
}

/// O(log N) lookup when `entities` is sorted by `id` (the production host path),
/// falling back to a linear scan for unsorted synthetic test inputs.
fn find_entity_index(entities: &[ViewEntity], id: u32) -> Option<usize> {
    if let Ok(idx) = entities.binary_search_by_key(&id, |e| e.id) {
        return Some(idx);
    }
    entities.iter().position(|e| e.id == id)
}
