//! The checks a WASM module must pass before the host loads it.

use std::collections::BTreeSet;

use mod_abi::campaign::{
    ECONOMY_CAPABILITY, ECONOMY_MODULE, EXPORT_PRICE_QUOTE, EXPORT_SYSTEM_TICK,
    EXPORT_TIME_ADVANCE, SYSTEMS_CAPABILITY, WORLD_CAPABILITY, WORLD_MODULE,
};
use mod_abi::faction::{FACTION_CAPABILITY, FACTION_MODULE};
use mod_abi::interact::{EXPORT_ACTOR_TICK, INTERACT_CAPABILITY, INTERACT_MODULE};
use mod_abi::interop::{INTEROP_CAPABILITY, INTEROP_MODULE, STORE_CAPABILITY, STORE_MODULE};
use mod_abi::pilots::{
    EXPORT_MISSILE_GUIDE, EXPORT_PILOT_DECIDE, EXPORT_PILOT_PLAN, EXPORT_TURRET_CHOOSE,
};
use mod_abi::providers::{
    EXPORT_SPACE_DETAIL, EXPORT_SPACE_ENCOUNTER, EXPORT_SPACE_GENERATE, EXPORT_SPACE_PRICES,
    EXPORT_SPACE_SENSORS, EXPORT_SPACE_TRADE, EXPORT_SPACE_TRAVEL,
};
use mod_abi::screens::{SCREENS_CAPABILITY, SCREENS_MODULE};
use mod_abi::space::{SPACE_CAPABILITY, SPACE_MODULE};
use mod_abi::vehicle::{
    EXPORT_CRAFT_DAMAGE, EXPORT_HANDLING, EXPORT_PART_TICK, VEHICLE_CAPABILITY, VEHICLE_MODULE,
};
use mod_abi::wasm::{
    EXPORT_ABI_VERSION, EXPORT_ACTION, EXPORT_COMBAT_TICK, EXPORT_COMPONENT_TICK, EXPORT_DAMAGE,
    EXPORT_INIT, EXPORT_IO, EXPORT_MEMORY, EXPORT_MOVE_TICK, EXPORT_ON_EVENT,
    EXPORT_ON_MODE_CHANGE, EXPORT_POWER, EXPORT_SABER_MOVE, EXPORT_SAVE_UPGRADE,
    EXPORT_SERVICE_CALL, EXPORT_SERVICE_IO, EXPORT_STATUS, EXPORT_TACTIC, IMPORT_ATAN2_DEG,
    IMPORT_CHECK_RELATION, IMPORT_DISTANCE_M, IMPORT_EMIT_SIM_CMD, IMPORT_HAS_FEAT, IMPORT_HAS_LOS,
    IMPORT_HAS_POWER, IMPORT_HAS_SEEN, IMPORT_LIST_ACTIVE_COMBATANTS,
    IMPORT_LIST_ACTIVE_COMBATANTS_FROM, IMPORT_MAY_COMMAND, IMPORT_MODULE,
    IMPORT_QUERY_INVENTORY_CONSUMABLES, IMPORT_QUERY_ROUND_ANIM, IMPORT_READ_ACTOR_SUMMARY,
    IMPORT_READ_COMBAT_SHEET, IMPORT_READ_COMPONENT, IMPORT_READ_MOD_SETTING,
    IMPORT_READ_SCRIPT_QUEUE_HEAD, IMPORT_RNG_NEXT_U32, IMPORT_SIN_COS, IMPORT_SIN_COS_DEG,
    IMPORT_WRITE_COMPONENT, SIM_IMPORT_MODULE,
};
use wasmparser::types::{EntityType, TypesRef};
use wasmparser::{
    DataKind, ElementKind, ExternalKind, Operator, Parser, Payload, ValType, Validator,
    WasmFeatures,
};

use crate::fault::ModFault;

/// The WebAssembly features a mod may use: those of WebAssembly 2.0 without
/// SIMD. Threads, shared memory, relaxed SIMD, 64-bit memory, several
/// memories, exceptions and garbage-collected types are refused. The
/// engine is built with the same set.
pub const FEATURES: WasmFeatures = WasmFeatures::WASM2.difference(WasmFeatures::SIMD);

/// The most 64 KiB pages a mod's memory may have, which is 16 MiB. The
/// memory must declare a maximum of at most this many pages.
pub const MOST_MEMORY_PAGES: u64 = 256;

/// The most tables a mod may have. A Rust mod has one, the table of the
/// functions it calls through a pointer.
pub const MOST_TABLES: u32 = 1;

/// The most slots a mod's table may have. Each table must declare a
/// maximum of at most this many slots.
pub const MOST_TABLE_SLOTS: u64 = 16_384;

/// The most functions a mod may have, counting both imported and defined
/// functions.
pub const MOST_FUNCTIONS: u32 = 20_000;

/// The most mutable global exports a mod may have. Each export name of a
/// mutable global counts toward this limit.
pub const MOST_EXPORTED_MUTABLE_GLOBALS: u32 = 16;

/// The hook functions a module may export.
pub(crate) const HOOK_EXPORTS: [&str; 31] = [
    EXPORT_DAMAGE,
    EXPORT_STATUS,
    EXPORT_POWER,
    EXPORT_TACTIC,
    EXPORT_SABER_MOVE,
    EXPORT_ACTION,
    EXPORT_COMPONENT_TICK,
    EXPORT_MOVE_TICK,
    EXPORT_SAVE_UPGRADE,
    EXPORT_SERVICE_CALL,
    EXPORT_ON_EVENT,
    EXPORT_COMBAT_TICK,
    EXPORT_ON_MODE_CHANGE,
    EXPORT_SYSTEM_TICK,
    EXPORT_TIME_ADVANCE,
    EXPORT_PRICE_QUOTE,
    EXPORT_HANDLING,
    EXPORT_CRAFT_DAMAGE,
    EXPORT_PART_TICK,
    EXPORT_PILOT_PLAN,
    EXPORT_PILOT_DECIDE,
    EXPORT_TURRET_CHOOSE,
    EXPORT_MISSILE_GUIDE,
    EXPORT_SPACE_SENSORS,
    EXPORT_SPACE_DETAIL,
    EXPORT_SPACE_TRAVEL,
    EXPORT_SPACE_PRICES,
    EXPORT_SPACE_TRADE,
    EXPORT_SPACE_ENCOUNTER,
    EXPORT_SPACE_GENERATE,
    EXPORT_ACTOR_TICK,
];

/// The index of each hook function in `HOOK_EXPORTS`.
pub(crate) mod hook {
    pub const DAMAGE: usize = 0;
    pub const STATUS: usize = 1;
    pub const POWER: usize = 2;
    pub const TACTIC: usize = 3;
    pub const SABER_MOVE: usize = 4;
    pub const ACTION: usize = 5;
    pub const COMPONENT_TICK: usize = 6;
    pub const MOVE_TICK: usize = 7;
    pub const SAVE_UPGRADE: usize = 8;
    pub const SERVICE_CALL: usize = 9;
    pub const ON_EVENT: usize = 10;
    pub const COMBAT_TICK: usize = 11;
    pub const ON_MODE_CHANGE: usize = 12;
    pub const SYSTEM_TICK: usize = 13;
    pub const TIME_ADVANCE: usize = 14;
    pub const PRICE_QUOTE: usize = 15;
    pub const HANDLING: usize = 16;
    pub const CRAFT_DAMAGE: usize = 17;
    pub const PART_TICK: usize = 18;
    pub const PILOT_PLAN: usize = 19;
    pub const PILOT_DECIDE: usize = 20;
    pub const TURRET_CHOOSE: usize = 21;
    pub const MISSILE_GUIDE: usize = 22;
    pub const SPACE_SENSORS: usize = 23;
    pub const SPACE_DETAIL: usize = 24;
    pub const SPACE_TRAVEL: usize = 25;
    pub const SPACE_PRICES: usize = 26;
    pub const SPACE_TRADE: usize = 27;
    pub const SPACE_ENCOUNTER: usize = 28;
    pub const SPACE_GENERATE: usize = 29;
    pub const ACTOR_TICK: usize = 30;
}

/// The imports a module may name from `kjk`, each with its parameters and results.
const IMPORTS: [(&str, &[ValType], &[ValType]); 3] = [
    (IMPORT_SIN_COS_DEG, &[ValType::F32], &[ValType::I64]),
    (IMPORT_SIN_COS, &[ValType::F32], &[ValType::I64]),
    (
        IMPORT_ATAN2_DEG,
        &[ValType::F32, ValType::F32],
        &[ValType::F32],
    ),
];

/// The deterministic `"kjk_sim"` imports an ABI v7 module may name.
const SIM_IMPORTS: [(&str, &[ValType], &[ValType]); 19] = [
    (
        IMPORT_LIST_ACTIVE_COMBATANTS,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_LIST_ACTIVE_COMBATANTS_FROM,
        &[ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_READ_ACTOR_SUMMARY,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_READ_COMBAT_SHEET,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_HAS_FEAT,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_HAS_POWER,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_QUERY_INVENTORY_CONSUMABLES,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_CHECK_RELATION,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_HAS_LOS,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_HAS_SEEN,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_DISTANCE_M,
        &[ValType::I32, ValType::I32],
        &[ValType::F32],
    ),
    (
        IMPORT_QUERY_ROUND_ANIM,
        &[
            ValType::I32,
            ValType::I32,
            ValType::I32,
            ValType::I32,
            ValType::I32,
            ValType::I32,
        ],
        &[ValType::I32],
    ),
    (
        IMPORT_READ_SCRIPT_QUEUE_HEAD,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_READ_COMPONENT,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_WRITE_COMPONENT,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (IMPORT_RNG_NEXT_U32, &[], &[ValType::I32]),
    (
        IMPORT_READ_MOD_SETTING,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (
        IMPORT_EMIT_SIM_CMD,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    ),
    (IMPORT_MAY_COMMAND, &[ValType::I32], &[ValType::I32]),
];

/// The exports every module must have that are functions, with their
/// parameters and results. The hook functions are checked by
/// `HOOK_PARAMS` and `HOOK_RESULTS` instead.
const REQUIRED_FUNCTIONS: [(&str, &[ValType], &[ValType]); 3] = [
    (EXPORT_INIT, &[], &[]),
    (EXPORT_IO, &[], &[ValType::I32]),
    (EXPORT_ABI_VERSION, &[], &[ValType::I32]),
];

/// The parameters of every hook function: the input's address and length,
/// and the output's address and length.
pub(crate) const HOOK_PARAMS: [ValType; 4] = [ValType::I32; 4];

/// The parameters of ABI v7 2-argument hooks (`kjk_combat_tick`, `kjk_on_mode_change`).
pub(crate) const V7_HOOK_PARAMS: [ValType; 2] = [ValType::I32; 2];

/// The result of every hook function: 0 for success.
pub(crate) const HOOK_RESULTS: [ValType; 1] = [ValType::I32];

/// Whether `name` is an ABI v7 2-argument hook (`(i32, i32) -> i32`).
pub(crate) fn is_v7_two_arg_hook(name: &str) -> bool {
    matches!(name, EXPORT_COMBAT_TICK | EXPORT_ON_MODE_CHANGE)
}

/// A module that passed `validate`.
#[derive(Clone)]
pub struct Validated {
    pub(crate) mod_id: String,
    pub(crate) bytes: Vec<u8>,
    pub(crate) digest: [u8; 32],
    pub(crate) hooks: Vec<&'static str>,
    pub(crate) uses_sim_v7_imports: bool,
    pub(crate) capabilities: Vec<&'static str>,
}

impl Validated {
    /// The ID of the mod the module belongs to.
    pub fn mod_id(&self) -> &str {
        &self.mod_id
    }

    /// The BLAKE3 hash of the module's bytes.
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }

    /// The hook functions the module exports, in the order of
    /// `mod_abi::wasm`'s names (damage, status, power, tactic, lightsaber
    /// move).
    pub fn hooks(&self) -> &[&'static str] {
        &self.hooks
    }

    /// The capabilities whose functions the module imports or whose hooks it exports, such as
    /// `kjk.store@1`. The mod has to name them under `[requires] interfaces`.
    pub fn capabilities(&self) -> &[&'static str] {
        &self.capabilities
    }
}

/// Checks the bytes of the WASM module of mod `mod_id`. The module is
/// refused with `ModFault::Invalid` when any of these is true:
/// - It is not valid WebAssembly with the features of `FEATURES`.
/// - It imports anything other than the functions `sin_cos_deg`, `sin_cos`
///   and `atan2_deg` of the module `kjk`, the queries of `kjk_sim`, and the
///   functions of a capability (`cold::IMPORTS`), with their exact types.
/// - It has more than `MOST_FUNCTIONS` functions, counting both imported
///   and defined functions.
/// - It has a mutable global that it does not export. The host could not
///   reset it between calls.
/// - It has more than `MOST_EXPORTED_MUTABLE_GLOBALS` mutable global
///   exports. Each export name of a mutable global counts toward this
///   limit, so a module cannot slow down the reset between calls.
/// - It has a passive data segment or a passive element segment. Such a
///   segment can be dropped during a call, and the host could not undo
///   that.
/// - It has more than `MOST_TABLES` tables, or a table that declares no
///   maximum or a maximum above `MOST_TABLE_SLOTS` slots.
/// - It has an instruction that changes a table (`table.set`, `table.fill`,
///   `table.copy`, `table.grow`, `table.init` or `elem.drop`), or one that
///   reads or drops a data segment (`memory.init` or `data.drop`). The
///   tables are therefore the same in every call, and the host never
///   resets them.
/// - It does not have exactly one memory, exported as `memory`, that is
///   not shared, is 32-bit, and declares a maximum of at most
///   `MOST_MEMORY_PAGES` pages.
/// - It lacks `init_post_load` or `io_buffer`, or one of them or a hook
///   function has the wrong type.
pub fn validate(mod_id: &str, bytes: &[u8]) -> Result<Validated, ModFault> {
    let invalid = |why: String| ModFault::invalid(mod_id, why);
    let types = Validator::new_with_features(FEATURES)
        .validate_all(bytes)
        .map_err(|error| invalid(format!("it is not valid WebAssembly: {error}")))?;
    let types = types.as_ref();

    let mut uses_sim_v7_imports = false;
    let mut capabilities = BTreeSet::new();
    for (module, name, ty) in types.core_imports().into_iter().flatten() {
        let allowed_trig = IMPORTS.iter().any(|(import, params, results)| {
            module == IMPORT_MODULE && name == *import && is_func(&types, ty, params, results)
        });
        let allowed_sim = SIM_IMPORTS.iter().any(|(import, params, results)| {
            module == SIM_IMPORT_MODULE && name == *import && is_func(&types, ty, params, results)
        });
        if allowed_sim {
            uses_sim_v7_imports = true;
        }
        let mut of_capabilities = (crate::cold::IMPORTS.iter())
            .chain(&crate::campaign::IMPORTS)
            .chain(&crate::vehicle::IMPORTS)
            .chain(&crate::factions::IMPORTS)
            .chain(&crate::interact::IMPORTS)
            .chain(&crate::screens::IMPORTS)
            .chain(&crate::space::IMPORTS);
        let allowed_cold = of_capabilities.any(|(of, import, params)| {
            module == *of && name == *import && is_func(&types, ty, params, &HOOK_RESULTS)
        });
        if allowed_cold && let Some(capability) = capability_of(module) {
            capabilities.insert(capability);
        }
        if !allowed_trig && !allowed_sim && !allowed_cold {
            if let Some((capability, version)) = versioned(module) {
                return Err(invalid(format!(
                    "it uses `{name}` of the capability `kjk.{capability}@{version}`, which this version of kjk does not have"
                )));
            }
            return Err(invalid(format!(
                "it imports `{module}.{name}`, and a mod may import only the trig functions of `{IMPORT_MODULE}`, ABI v7 queries of `{SIM_IMPORT_MODULE}`, or the functions of a capability such as `{STORE_MODULE}`"
            )));
        }
    }

    if types.function_count() > MOST_FUNCTIONS {
        return Err(invalid(format!(
            "it has {} functions, and a mod may have at most {MOST_FUNCTIONS}",
            types.function_count()
        )));
    }

    let exported = exported_globals(bytes).map_err(&invalid)?;
    for index in 0..types.global_count() {
        if types.global_at(index).mutable && !exported.contains(&index) {
            return Err(invalid(format!(
                "its mutable global {index} is not exported, so the host could not reset it"
            )));
        }
    }
    let exported_mutable_globals = types
        .core_exports()
        .into_iter()
        .flatten()
        .filter(|(_, ty)| matches!(ty, EntityType::Global(global) if global.mutable))
        .count();
    if exported_mutable_globals > MOST_EXPORTED_MUTABLE_GLOBALS as usize {
        return Err(invalid(format!(
            "it has {exported_mutable_globals} mutable global exports, and a mod may have at most {MOST_EXPORTED_MUTABLE_GLOBALS}"
        )));
    }
    if types.table_count() > MOST_TABLES {
        return Err(invalid(format!(
            "it has {} tables, and a mod may have at most {MOST_TABLES}",
            types.table_count()
        )));
    }
    for index in 0..types.table_count() {
        match types.table_at(index).maximum {
            Some(most) if most <= MOST_TABLE_SLOTS => {}
            Some(most) => {
                return Err(invalid(format!(
                    "its table {index} may grow to {most} slots, and a mod's table may have at most {MOST_TABLE_SLOTS}"
                )));
            }
            None => {
                return Err(invalid(format!(
                    "its table {index} declares no maximum, and a mod's table must declare at most {MOST_TABLE_SLOTS} slots"
                )));
            }
        }
    }
    unchanging_segments_and_tables(bytes).map_err(&invalid)?;

    if types.memory_count() != 1 {
        return Err(invalid(format!(
            "it has {} memories, and a mod must have exactly one",
            types.memory_count()
        )));
    }
    let memory = types.memory_at(0);
    if memory.shared || memory.memory64 {
        return Err(invalid("its memory is shared or 64-bit".to_string()));
    }
    match memory.maximum {
        Some(most) if most <= MOST_MEMORY_PAGES => {}
        Some(most) => {
            return Err(invalid(format!(
                "its memory may grow to {most} pages, and a mod may have at most {MOST_MEMORY_PAGES}"
            )));
        }
        None => {
            return Err(invalid(format!(
                "its memory declares no maximum, and a mod must declare at most {MOST_MEMORY_PAGES} pages"
            )));
        }
    }

    let exports: Vec<(&str, EntityType)> = types.core_exports().into_iter().flatten().collect();
    let export = |name: &str| {
        exports
            .iter()
            .find(|(own, _)| *own == name)
            .map(|(_, ty)| *ty)
    };
    if !matches!(export(EXPORT_MEMORY), Some(EntityType::Memory(_))) {
        return Err(invalid(format!(
            "it does not export its memory as `{EXPORT_MEMORY}`"
        )));
    }
    for (name, params, results) in REQUIRED_FUNCTIONS {
        if !export(name).is_some_and(|ty| is_func(&types, ty, params, results)) {
            if name == EXPORT_ABI_VERSION {
                return Err(invalid(format!(
                    "it does not export `{EXPORT_ABI_VERSION}` (rebuild this mod with the current kjk)"
                )));
            }
            return Err(invalid(format!(
                "it does not export the function `{name}` with the type {params:?} -> {results:?}"
            )));
        }
    }
    for &(name, _) in &exports {
        if name.starts_with("kjk_") && name != EXPORT_ABI_VERSION && !HOOK_EXPORTS.contains(&name) {
            return Err(invalid(format!(
                "it exports unknown hook `{name}` (this kjk build does not recognize it)"
            )));
        }
    }
    let mut hooks = Vec::new();
    for name in HOOK_EXPORTS {
        let want_params: &[ValType] = if is_v7_two_arg_hook(name) {
            &V7_HOOK_PARAMS
        } else {
            &HOOK_PARAMS
        };
        match export(name) {
            None => {}
            Some(ty) if is_func(&types, ty, want_params, &HOOK_RESULTS) => hooks.push(name),
            Some(_) => {
                return Err(invalid(format!(
                    "its hook function `{name}` does not have the type {want_params:?} -> {HOOK_RESULTS:?}"
                )));
            }
        }
    }
    capabilities.extend(hooks.iter().filter_map(|name| capability_of_hook(name)));
    if let Some(ty) = export(EXPORT_SERVICE_IO)
        && !is_func(&types, ty, &[], &[ValType::I32])
    {
        return Err(invalid(format!(
            "`{EXPORT_SERVICE_IO}` must have the type [] -> [I32]"
        )));
    }
    if hooks.contains(&EXPORT_SERVICE_CALL) && export(EXPORT_SERVICE_IO).is_none() {
        return Err(invalid(format!(
            "module exports `{EXPORT_SERVICE_CALL}` without `{EXPORT_SERVICE_IO}`"
        )));
    }

    Ok(Validated {
        mod_id: mod_id.to_string(),
        bytes: bytes.to_vec(),
        digest: *blake3::hash(bytes).as_bytes(),
        hooks,
        uses_sim_v7_imports,
        capabilities: capabilities.into_iter().collect(),
    })
}

/// The capability that the hook `export` belongs to.
fn capability_of_hook(export: &str) -> Option<&'static str> {
    match export {
        EXPORT_SYSTEM_TICK | EXPORT_TIME_ADVANCE => Some(SYSTEMS_CAPABILITY),
        EXPORT_PRICE_QUOTE => Some(ECONOMY_CAPABILITY),
        EXPORT_ACTOR_TICK => Some(INTERACT_CAPABILITY),
        EXPORT_HANDLING | EXPORT_CRAFT_DAMAGE | EXPORT_PART_TICK => Some(VEHICLE_CAPABILITY),
        EXPORT_PILOT_PLAN | EXPORT_PILOT_DECIDE | EXPORT_TURRET_CHOOSE | EXPORT_MISSILE_GUIDE => {
            Some(VEHICLE_CAPABILITY)
        }
        EXPORT_SPACE_SENSORS
        | EXPORT_SPACE_DETAIL
        | EXPORT_SPACE_TRAVEL
        | EXPORT_SPACE_PRICES
        | EXPORT_SPACE_TRADE
        | EXPORT_SPACE_ENCOUNTER
        | EXPORT_SPACE_GENERATE => Some(SPACE_CAPABILITY),
        _ => None,
    }
}

/// The capability whose functions the import module `module` has.
fn capability_of(module: &str) -> Option<&'static str> {
    match module {
        STORE_MODULE => Some(STORE_CAPABILITY),
        INTEROP_MODULE => Some(INTEROP_CAPABILITY),
        ECONOMY_MODULE => Some(ECONOMY_CAPABILITY),
        WORLD_MODULE => Some(WORLD_CAPABILITY),
        VEHICLE_MODULE => Some(VEHICLE_CAPABILITY),
        FACTION_MODULE => Some(FACTION_CAPABILITY),
        INTERACT_MODULE => Some(INTERACT_CAPABILITY),
        SCREENS_MODULE => Some(SCREENS_CAPABILITY),
        SPACE_MODULE => Some(SPACE_CAPABILITY),
        _ => None,
    }
}

/// The name and the version of the capability that an import module such as `kjk_store_v1`
/// belongs to, also when this build does not know it.
pub(crate) fn versioned(module: &str) -> Option<(&str, u32)> {
    let (name, version) = module.strip_prefix("kjk_")?.rsplit_once("_v")?;
    Some((name, version.parse().ok()?))
}

/// Whether `ty` is a function with exactly these parameters and results.
fn is_func(types: &TypesRef<'_>, ty: EntityType, params: &[ValType], results: &[ValType]) -> bool {
    let EntityType::Func(id) = ty else {
        return false;
    };
    let wasmparser::CompositeInnerType::Func(func) = &types[id].composite_type.inner else {
        return false;
    };
    func.params() == params && func.results() == results
}

/// The indices of the globals that a module that `Validator` accepted
/// exports.
fn exported_globals(bytes: &[u8]) -> Result<BTreeSet<u32>, String> {
    let mut exported = BTreeSet::new();
    for payload in Parser::new(0).parse_all(bytes) {
        let Payload::ExportSection(reader) = payload.map_err(|error| error.to_string())? else {
            continue;
        };
        for export in reader {
            let export = export.map_err(|error| error.to_string())?;
            if export.kind == ExternalKind::Global {
                exported.insert(export.index);
            }
        }
    }
    Ok(exported)
}

/// Checks that a module that `Validator` accepted has no passive data or
/// element segment, and no instruction that changes a table or uses a
/// segment after the module is instantiated. The error says what was
/// found.
fn unchanging_segments_and_tables(bytes: &[u8]) -> Result<(), String> {
    let text = |error: wasmparser::BinaryReaderError| error.to_string();
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.map_err(text)? {
            Payload::DataSection(reader) => {
                for (index, data) in reader.into_iter().enumerate() {
                    if matches!(data.map_err(text)?.kind, DataKind::Passive) {
                        return Err(format!(
                            "its data segment {index} is passive, so a call could drop it and the host could not undo that"
                        ));
                    }
                }
            }
            Payload::ElementSection(reader) => {
                for (index, element) in reader.into_iter().enumerate() {
                    if matches!(element.map_err(text)?.kind, ElementKind::Passive) {
                        return Err(format!(
                            "its element segment {index} is passive, so a call could drop it and the host could not undo that"
                        ));
                    }
                }
            }
            Payload::CodeSectionEntry(body) => {
                for operator in body.get_operators_reader().map_err(text)? {
                    if let Some(name) = refused_instruction(&operator.map_err(text)?) {
                        return Err(format!(
                            "it has the instruction `{name}`, and a mod may not change a table or use a segment after it is loaded"
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The name of `operator` when it changes a table or uses a segment.
fn refused_instruction(operator: &Operator<'_>) -> Option<&'static str> {
    Some(match operator {
        Operator::TableSet { .. } => "table.set",
        Operator::TableFill { .. } => "table.fill",
        Operator::TableCopy { .. } => "table.copy",
        Operator::TableGrow { .. } => "table.grow",
        Operator::TableInit { .. } => "table.init",
        Operator::ElemDrop { .. } => "elem.drop",
        Operator::MemoryInit { .. } => "memory.init",
        Operator::DataDrop { .. } => "data.drop",
        _ => return None,
    })
}
