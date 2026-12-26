//! Client-side presentation view WASM ABI (`kjk_view`).
//!
//! This module is `no_std` with zero external dependencies so presentation WASM
//! mods depend only on `mod_abi`. Every data transfer struct is `#[repr(C)]`
//! with fixed-size fields and explicit padding so layout is identical on
//! `wasm32` and 64-bit hosts.
//!
//! ## Camera Guarantee
//! Mod camera commands (`set_camera_additive` and `set_camera_override`) are
//! ignored during conversations (`flags & frame_flags::TALKING != 0`),
//! cutscenes, fixed script cameras (`flags & frame_flags::CAMERA_TAKEN != 0`),
//! spectating another player, and photo mode. When active during normal play,
//! both additive offsets and override positions are limited to
//! [`MAX_CAMERA_OFFSET_M`] (5 m) from the stock camera position and traced
//! against solid walls, and the player's `Aim` ray is recomputed from the
//! final placed camera.

/// Legacy Phase 3 view WASM ABI version accepted for backwards compatibility.
pub const VIEW_ABI_VERSION_V1: i32 = 1;

/// Phase 4 view WASM ABI version. It added the hostcalls `read_entity_ext`,
/// `read_view_inputs`, `has_los`, `set_look_steer` and `set_world_marker`
/// while keeping the v1 struct layouts.
pub const VIEW_ABI_VERSION_V2: i32 = 2;

/// View ABI version 3 (PR 5.3). It added the cursor, pointer, UI event,
/// world pick and projection hostcalls, and the bus icon and position
/// writes.
pub const VIEW_ABI_VERSION_V3: i32 = 3;

/// Current view WASM ABI version returned by `kjk_view_abi_version()`.
///
/// Version 4 adds the hostcall `read_reticle_point`, which gives the point
/// on an object's posed model where the original game centres its targeting
/// reticle. The struct layouts of versions 1, 2 and 3 stay the same, so the
/// host still runs modules that report those versions
/// ([`view_abi_supported`]).
pub const VIEW_ABI_VERSION: i32 = 4;

/// Whether the host runs a module that reports `version` from
/// `kjk_view_abi_version()`. Versions 1, 2, 3 and 4 run.
pub const fn view_abi_supported(version: i32) -> bool {
    version >= VIEW_ABI_VERSION_V1 && version <= VIEW_ABI_VERSION
}

/// Import module name for all view hostcalls.
pub const VIEW_IMPORT_MODULE: &str = "kjk_view";

/// Required guest exports for a `[view_wasm]` module.
pub const EXPORT_VIEW_MEMORY: &str = "memory";
pub const EXPORT_VIEW_ABI_VERSION: &str = "kjk_view_abi_version";
pub const EXPORT_VIEW_INIT: &str = "kjk_view_init";
pub const EXPORT_VIEW_FRAME: &str = "kjk_view_frame";

/// Per-frame fuel budget for `kjk_view_frame()`.
pub const VIEW_FRAME_FUEL: u64 = 2_000_000;

/// Initialization fuel budget for `kjk_view_init()`.
pub const VIEW_INIT_FUEL: u64 = 10_000_000;

/// Hostcall fuel costs debited inside every `"kjk_view"` import.
pub const FUEL_SINGLE_OP: u64 = 20;
pub const FUEL_BATCH_BASE: u64 = 50;

/// Per-frame / per-mod quotas enforced by the host.
pub const MAX_VFX_PER_FRAME: usize = 64;
pub const MAX_LIGHT_PULSES_PER_FRAME: usize = 16;
pub const MAX_BURST_PARTICLES: u32 = 128;
pub const MAX_AUDIO_TRIGGERS_PER_FRAME: usize = 16;
pub const MAX_AUDIO_LOOPS_PER_MOD: usize = 8;
pub const MAX_AUDIO_CLIP_CACHE_BYTES: usize = 16 * 1024 * 1024;
/// A mod may keep up to 256 bus keys at once. Version 2 allowed 64.
pub const MAX_BUS_KEYS_PER_MOD: usize = 256;
pub const MAX_BUS_TEXT_BYTES: usize = 128;
pub const MAX_ACTIONS_PER_TICK: usize = 4;
pub const MAX_ACTION_PAYLOAD_BYTES: usize = 64;
pub const MAX_LOS_CHECKS_PER_FRAME: usize = 16;
pub const MAX_GLOBAL_LOS_CHECKS_PER_FRAME: usize = 64;
pub const MAX_LOS_DISTANCE_M: f32 = 128.0;
pub const MAX_WORLD_MARKERS_PER_FRAME: usize = 32;
pub const FUEL_LOS_CHECK: u64 = 250;

/// Audio clamping bounds.
pub const MIN_AUDIO_GAIN: f32 = 0.0;
pub const MAX_AUDIO_GAIN: f32 = 2.0;
pub const MIN_AUDIO_RATE: f32 = 0.25;
pub const MAX_AUDIO_RATE: f32 = 4.0;

/// Camera clamping bounds.
pub const MAX_CAMERA_OFFSET_M: f32 = 5.0;
pub const MIN_CAMERA_DFOV: f32 = -30.0;
pub const MAX_CAMERA_DFOV: f32 = 35.0;

/// Circuit breaker thresholds.
pub const BREAKER_FAULT_THRESHOLD: u32 = 3;
pub const BREAKER_MAX_TRIPS: u32 = 2;

/// Bits of [`ViewFrameInfo::flags`].
pub mod frame_flags {
    pub const PAUSED: u32 = 1 << 0;
    pub const TALKING: u32 = 1 << 1;
    pub const CAMERA_TAKEN: u32 = 1 << 2;
    pub const UI_OPEN: u32 = 1 << 3;
    /// Set when the current session/area permits `set_look_steer`
    /// (`look_steer_permitted(allow_client_mods, full_friendly_fire)`).
    pub const LOOK_STEER_ALLOWED: u32 = 1 << 4;
    /// Set only for a view mod whose own `[sim]` mod is switchable and is
    /// turned on (listed in `Snapshot::active_sim_modes`). While it is clear
    /// the host keeps the stock locked cursor, ignores the mod's camera
    /// override and clears the mod's bus keys.
    pub const MODE_ACTIVE: u32 = 1 << 5;
    /// Set while a minigame runs: swoop racing, the turret game or pazaak.
    pub const MINIGAME: u32 = 1 << 6;
    /// Set when the player's Click-to-Move option (`game.click_to_move`) is on
    /// so View ABI v3 mods can enable or disable ground click-to-move directly.
    pub const CLICK_TO_MOVE: u32 = 1 << 7;
    /// Set while the developer diagnostic overlay (`rtwp debug on`) is active.
    /// Mods may publish extra `debug_*` bus keys while this bit is set.
    pub const DEBUG_OVERLAY: u32 = 1 << 8;
    /// Set while the party is in combat, which the original game calls its
    /// combat mode (View ABI v4). The original draws a hostile target's
    /// reticle as four red triangles only while it is set.
    pub const IN_COMBAT: u32 = 1 << 9;
    /// Set for one frame when the simulation's mode switch counter
    /// (`Snapshot::mode_epoch`) changes (Phase C).
    pub const MODE_CHANGED: u32 = 1 << 10;
    /// Set when the active game is KOTOR 2 (TSL) and clear for KOTOR 1 (Phase E).
    pub const TSL: u32 = 1 << 11;
}

/// Cursor modes for `set_cursor_mode` (View ABI v3).
pub mod cursor_mode {
    /// The stock shooter cursor. It is hidden and locked to the window's
    /// middle, and the crosshair shows.
    pub const LOCKED: u32 = 0;
    /// A free, visible cursor. The crosshair hides.
    pub const FREE: u32 = 1;
    /// A free cursor. Holding the right mouse button hides it and turns the
    /// camera rig around the character.
    pub const FREE_RMB_ORBIT: u32 = 2;
    /// The highest mode a mod may ask for.
    pub const MAX: u32 = FREE_RMB_ORBIT;
}

/// KOTOR's own cursor textures (`gui_mp_*`). Each has a pressed form with a
/// `d` in place of the last `u`.
pub mod cursor_icon {
    pub const DEFAULT: &str = "gui_mp_defaultu";
    pub const TALK: &str = "gui_mp_talku";
    pub const ATTACK: &str = "gui_mp_attacku";
    /// The hostile combat cursor texture present in both KOTOR 1 and KOTOR 2
    /// (TSL ships `gui_mp_killu` / `gui_mp_killd` without `gui_mp_attacku`).
    pub const KILL: &str = "gui_mp_killu";
    pub const DOOR: &str = "gui_mp_dooru";
    pub const USE: &str = "gui_mp_useu";
    pub const TRAP: &str = "gui_mp_trapu";
    pub const MINE: &str = "gui_mp_mineu";
    /// Disarm-mine cursor texture present in both KOTOR 1 and KOTOR 2.
    pub const DISMINE: &str = "gui_mp_dismineu";
    /// Recover-mine cursor texture present in both KOTOR 1 and KOTOR 2.
    pub const RECMINE: &str = "gui_mp_recmineu";
    pub const SELECT: &str = "gui_mp_selectu";
    pub const INVALID: &str = "gui_mp_invalidu";
    /// The older name of [`DEFAULT`] in KOTOR 1's files.
    pub const CURSOR: &str = "gui_mp_cursor";
    /// Every cursor texture a mod may name.
    pub const ALL: [&str; 13] = [
        DEFAULT, TALK, ATTACK, KILL, DOOR, USE, TRAP, MINE, DISMINE, RECMINE, SELECT, INVALID,
        CURSOR,
    ];

    /// Fallback cursor texture resref when `name` is absent from the active
    /// game install (for example, TSL omits `gui_mp_attacku` in favour of
    /// `gui_mp_killu`, and both games ship `gui_mp_dismineu` rather than
    /// `gui_mp_mineu` / `gui_mp_trapu`). Letter case does not matter.
    pub fn fallback(name: &str) -> Option<&'static str> {
        if name.eq_ignore_ascii_case(ATTACK) {
            Some(KILL)
        } else if name.eq_ignore_ascii_case("gui_mp_attackd") {
            Some("gui_mp_killd")
        } else if name.eq_ignore_ascii_case(MINE) || name.eq_ignore_ascii_case(TRAP) {
            Some(DISMINE)
        } else if name.eq_ignore_ascii_case("gui_mp_mined")
            || name.eq_ignore_ascii_case("gui_mp_trapd")
        {
            Some("gui_mp_dismined")
        } else if name.eq_ignore_ascii_case(CURSOR) {
            Some(DEFAULT)
        } else {
            None
        }
    }

    /// Whether `name` is one of KOTOR's cursor textures, or the pressed
    /// form of one (`gui_mp_talkd` for `gui_mp_talku`). Letter case does
    /// not matter.
    pub fn is_known(name: &str) -> bool {
        let bytes = name.as_bytes();
        ALL.iter().any(|known| {
            let known = known.as_bytes();
            bytes.len() == known.len()
                && bytes.iter().zip(known).enumerate().all(|(i, (a, b))| {
                    let a = a.to_ascii_lowercase();
                    a == *b || (i + 1 == known.len() && *b == b'u' && a == b'd')
                })
        })
    }
}

/// The longest cursor texture name `set_cursor_mode` reads (a resref).
pub const MAX_CURSOR_ICON_BYTES: usize = 16;

/// Status codes returned by `set_cursor_mode`.
pub mod cursor_status {
    pub const OK: i32 = 0;
    pub const INVALID: i32 = -1;
    /// The mod's mode is not active, so the host keeps the locked cursor.
    pub const DENIED: i32 = -2;
}

/// Bits of [`ViewPointerState::buttons_held`] and the pressed and released
/// masks.
pub mod pointer_buttons {
    pub const LEFT: u8 = 1 << 0;
    pub const RIGHT: u8 = 1 << 1;
    pub const MIDDLE: u8 = 1 << 2;
}

/// Bits of [`ViewPointerState::flags`].
pub mod pointer_flags {
    /// The cursor is inside the window.
    pub const IN_WINDOW: u8 = 1 << 0;
    /// A HUD control or an open screen is under the cursor, so a click
    /// there belongs to the UI and not to the world.
    pub const UI_CAPTURED: u8 = 1 << 1;
    /// The left or right mouse button is held and the cursor moved more
    /// than a few pixels since the press.
    pub const DRAGGING: u8 = 1 << 2;
    /// The cursor is free and shown.
    pub const CURSOR_VISIBLE: u8 = 1 << 3;
}

/// What a world pick hit ([`WorldPickResult::hit_kind`]).
pub mod pick_kind {
    pub const NONE: u32 = 0;
    pub const ACTOR: u32 = 1;
    pub const PLACEABLE: u32 = 2;
    pub const DOOR: u32 = 3;
    pub const TRIGGER: u32 = 4;
    pub const GROUND: u32 = 5;
    pub const MINE: u32 = 6;
}

/// Values of [`WorldPickResult::object_kind`].
pub mod pick_object_kind {
    /// The ground, or nothing.
    pub const NONE: u32 = 0;
    /// A creature or a player's character.
    pub const CREATURE: u32 = 1;
    pub const DOOR: u32 = 2;
    pub const PLACEABLE: u32 = 3;
    /// A trigger, such as a trap or a mine on the floor.
    pub const TRIGGER: u32 = 4;
}

/// Bits of [`WorldPickResult::flags`].
pub mod pick_flags {
    pub const HOSTILE: u32 = 1 << 0;
    pub const PARTY: u32 = 1 << 1;
    pub const TALKABLE: u32 = 1 << 2;
    pub const LOCKED: u32 = 1 << 3;
    pub const USABLE: u32 = 1 << 4;
    /// The cursor's ray met no object, and the pick took the object whose
    /// reticle point stands nearest the cursor on the window, as the
    /// original game does.
    pub const NEAREST: u32 = 1 << 5;
}

/// Bits of [`ViewScreenPoint::flags`].
pub mod screen_flags {
    /// The point is in front of the camera.
    pub const IN_FRONT: u32 = 1 << 0;
    /// The point is in front of the camera and inside the window.
    pub const ON_SCREEN: u32 = 1 << 1;
}

/// Kinds of [`ViewUiEvent`].
pub mod ui_event_kind {
    pub const CLICK: u16 = 1;
    pub const RIGHT_CLICK: u16 = 2;
    pub const WHEEL_UP: u16 = 3;
    pub const WHEEL_DOWN: u16 = 4;
}

/// The most UI events the host keeps for one frame.
pub const MAX_UI_EVENTS_PER_FRAME: usize = 16;
/// The longest input id a [`ViewUiEvent`] carries.
pub const MAX_UI_EVENT_ID_BYTES: usize = 32;
/// The most world picks a mod may make in one frame.
pub const MAX_WORLD_PICKS_PER_FRAME: usize = 4;
/// The farthest a world pick reaches, in metres.
pub const MAX_WORLD_PICK_DISTANCE_M: f32 = 128.0;
/// Fuel debited for each world pick.
pub const FUEL_WORLD_PICK: u64 = 250;
/// The most screen projections a mod may make in one frame.
pub const MAX_PROJECTIONS_PER_FRAME: usize = 64;
/// A camera rig's override may stand up to 12 metres from the controlled
/// character. Other camera overrides stay within [`MAX_CAMERA_OFFSET_M`].
pub const MAX_CAMERA_RIG_RADIUS_M: f32 = 12.0;

/// Bits of [`ViewEntity::flags`].
pub mod entity_flags {
    pub const ALIVE: u32 = 1 << 0;
    pub const FIGHTER: u32 = 1 << 1;
    pub const PARTY: u32 = 1 << 2;
    pub const HOSTILE: u32 = 1 << 3;
    pub const STEALTH: u32 = 1 << 4;
    pub const TARGETABLE: u32 = 1 << 5;
    /// It lies unconscious (`kjk.interact@1`). It is neither `ALIVE` nor `TARGETABLE` then.
    pub const UNCONSCIOUS: u32 = 1 << 6;
    /// A move with another character holds it (`kjk.interact@1`).
    pub const HELD: u32 = 1 << 7;
    /// The story needs it: damage does nothing to it, or it keeps at least 1 point of vitality.
    pub const PROTECTED: u32 = 1 << 8;
    pub const DROID: u32 = 1 << 9;
    /// An animal or another creature without the skeleton of a human.
    pub const BEAST: u32 = 1 << 10;
}

/// Bits of `flags` passed to `set_look_steer`.
pub mod look_steer_flags {
    /// Suppresses raw mouse/right-stick camera turning while look steering is
    /// active, forwarding deltas into [`ViewInputState`] for flick-switching.
    pub const SUPPRESS_LOOK: u32 = 1 << 0;
    /// Also steers pitch toward `pitch_deg` (clamped by `pitch_limit` + `held_pitch`).
    pub const STEER_PITCH: u32 = 1 << 1;
    /// Mask of all recognized `look_steer_flags` bits.
    pub const ALL: u32 = SUPPRESS_LOOK | STEER_PITCH;
}

/// Return status codes for `has_los`.
pub mod los_status {
    /// Ray hit solid world geometry or started inside solid geometry.
    pub const BLOCKED: i32 = 0;
    /// Line of sight is unobstructed.
    pub const CLEAR: i32 = 1;
    /// Invalid coordinates, ray exceeds `MAX_LOS_DISTANCE_M`, or no LOS checker.
    pub const INVALID: i32 = -1;
    /// Per-mod or global per-frame ray budget exhausted.
    pub const BUDGET_EXHAUSTED: i32 = -2;
}

/// Return status codes for `set_look_steer`.
pub mod look_steer_status {
    pub const OK: i32 = 0;
    pub const INVALID: i32 = -1;
    /// Denied by missing `view_look_steer` capability or session/PvP policy.
    pub const DENIED: i32 = -2;
}

/// Visual styles for `set_world_marker` ([`WorldMarkerDesc::style`]).
pub mod marker_style {
    pub const DIAMOND: u32 = 0;
    pub const RETICLE: u32 = 1;
    pub const BRACKETS: u32 = 2;
}

/// Bit flags for [`WorldMarkerDesc::flags`].
pub mod marker_flags {
    /// Sort this marker back-to-front by camera depth (stable tie-break by emission order).
    pub const DEPTH_SORT: u32 = 1 << 0;
    /// Mask of all recognized `marker_flags` bits.
    pub const ALL: u32 = DEPTH_SORT;
}

/// Hostcall function names under [`VIEW_IMPORT_MODULE`] (`"kjk_view"`).
pub mod imports {
    // Reads
    pub const READ_FRAME_INFO: &str = "read_frame_info";
    pub const READ_ENTITIES_BATCH: &str = "read_entities_batch";
    pub const READ_ENTITY_BY_ID: &str = "read_entity_by_id";
    pub const READ_ENTITY_EXT: &str = "read_entity_ext";
    pub const READ_ENTITIES_EXT_BATCH: &str = "read_entities_ext_batch";
    pub const READ_VIEW_INPUTS: &str = "read_view_inputs";
    pub const HAS_LOS: &str = "has_los";
    pub const READ_COMPONENT_BATCH: &str = "read_component_batch";
    pub const READ_NOTICES_BATCH: &str = "read_notices_batch";

    // VFX
    pub const EMIT_VISUAL: &str = "emit_visual";
    pub const EMIT_BURST: &str = "emit_burst";
    pub const EMIT_BEAM: &str = "emit_beam";
    pub const EMIT_LIGHT_PULSE: &str = "emit_light_pulse";
    pub const EMIT_ENTITY_GLOW: &str = "emit_entity_glow";

    // Audio
    pub const EMIT_AUDIO_2D: &str = "emit_audio_2d";
    pub const EMIT_AUDIO_3D: &str = "emit_audio_3d";
    pub const HOLD_AUDIO_LOOP: &str = "hold_audio_loop";
    pub const STOP_AUDIO_CHANNEL: &str = "stop_audio_channel";

    // UiDataBus (layout bindings support bool, i64, f32, ratio, str, color;
    // icon bindings are not part of view ABI v1)
    pub const BUS_SET_BOOL: &str = "bus_set_bool";
    pub const BUS_SET_I64: &str = "bus_set_i64";
    pub const BUS_SET_F32: &str = "bus_set_f32";
    pub const BUS_SET_RATIO: &str = "bus_set_ratio";
    pub const BUS_SET_STR: &str = "bus_set_str";
    pub const BUS_SET_COLOR: &str = "bus_set_color";
    pub const BUS_REMOVE: &str = "bus_remove";

    // Actions
    pub const SEND_MOD_INPUT: &str = "send_mod_input";

    // Camera, steering & projected markers
    pub const SET_CAMERA_ADDITIVE: &str = "set_camera_additive";
    pub const SET_CAMERA_OVERRIDE: &str = "set_camera_override";
    pub const SET_LOOK_STEER: &str = "set_look_steer";
    pub const SET_WORLD_MARKER: &str = "set_world_marker";

    // View ABI v3: cursor, pointer, UI events, picks, projection and the
    // bus icon and position writes
    pub const SET_CURSOR_MODE: &str = "set_cursor_mode";
    pub const READ_POINTER_STATE: &str = "read_pointer_state";
    pub const READ_UI_EVENTS: &str = "read_ui_events";
    pub const PICK_WORLD_AT_CURSOR: &str = "pick_world_at_cursor";
    pub const PROJECT_WORLD_TO_SCREEN: &str = "project_world_to_screen";
    pub const BUS_SET_ICON: &str = "bus_set_icon";
    pub const BUS_SET_POS: &str = "bus_set_pos";

    // View ABI v4: the reticle point of an object's posed model
    pub const READ_RETICLE_POINT: &str = "read_reticle_point";

    /// The hostcalls added in View ABI v2.
    pub const V2: [&str; 6] = [
        READ_ENTITY_EXT,
        READ_ENTITIES_EXT_BATCH,
        READ_VIEW_INPUTS,
        HAS_LOS,
        SET_LOOK_STEER,
        SET_WORLD_MARKER,
    ];

    /// The hostcalls added in View ABI v3.
    pub const V3: [&str; 7] = [
        SET_CURSOR_MODE,
        READ_POINTER_STATE,
        READ_UI_EVENTS,
        PICK_WORLD_AT_CURSOR,
        PROJECT_WORLD_TO_SCREEN,
        BUS_SET_ICON,
        BUS_SET_POS,
    ];

    /// The hostcalls added in View ABI v4.
    pub const V4: [&str; 1] = [READ_RETICLE_POINT];
}

/// The lowest View ABI version that has the hostcall `name`. A name that no
/// version has returns `None`.
pub fn min_view_abi_for_import(name: &str) -> Option<i32> {
    use imports::*;
    if V4.contains(&name) {
        return Some(VIEW_ABI_VERSION);
    }
    if V3.contains(&name) {
        return Some(VIEW_ABI_VERSION_V3);
    }
    if V2.contains(&name) {
        return Some(VIEW_ABI_VERSION_V2);
    }
    const V1: [&str; 24] = [
        READ_FRAME_INFO,
        READ_ENTITIES_BATCH,
        READ_ENTITY_BY_ID,
        READ_COMPONENT_BATCH,
        READ_NOTICES_BATCH,
        EMIT_VISUAL,
        EMIT_BURST,
        EMIT_BEAM,
        EMIT_LIGHT_PULSE,
        EMIT_ENTITY_GLOW,
        EMIT_AUDIO_2D,
        EMIT_AUDIO_3D,
        HOLD_AUDIO_LOOP,
        STOP_AUDIO_CHANNEL,
        BUS_SET_BOOL,
        BUS_SET_I64,
        BUS_SET_F32,
        BUS_SET_RATIO,
        BUS_SET_STR,
        BUS_SET_COLOR,
        BUS_REMOVE,
        SEND_MOD_INPUT,
        SET_CAMERA_ADDITIVE,
        SET_CAMERA_OVERRIDE,
    ];
    V1.contains(&name).then_some(VIEW_ABI_VERSION_V1)
}

/// Maximum byte length of a relative path inside a mod folder.
pub const MAX_MOD_REL_PATH_BYTES: usize = 256;

/// Maximum byte length of a relative audio clip path passed to view audio hostcalls.
pub const MAX_AUDIO_PATH_BYTES: usize = 128;

/// Checks that `path` is a safe relative path inside a mod folder before any
/// filesystem call is made.
///
/// The path must be non-empty, at most `MAX_MOD_REL_PATH_BYTES` bytes long, use
/// `/` as the sole separator, contain only ASCII letters, digits, `.`, `_`, `-`,
/// and `/`, have no leading or trailing `/`, and have no empty, `.`, or `..`
/// segments. Backslashes, colons (Windows drive letters), UNC prefixes, NUL
/// bytes, and control characters are all rejected.
pub fn is_safe_mod_rel_path(path: &str) -> bool {
    if path.is_empty() || path.len() > MAX_MOD_REL_PATH_BYTES {
        return false;
    }
    if path.starts_with('/') || path.ends_with('/') {
        return false;
    }
    if !path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
    {
        return false;
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return false;
        }
    }
    true
}

/// Rounds `n` up to a multiple of 4 bytes (for packed component/notice batches).
#[inline]
pub const fn align4(n: usize) -> usize {
    (n + 3) & !3
}

/// Per-frame timing and focus metadata returned by `read_frame_info` (32 bytes).
///
/// `view_ms` is `presented.current().time_ms`, the same sim millisecond clock
/// as `DamageCtx::now_ms` and frozen during tactical pause, so presentation
/// mods can compare `view_ms` directly against sim-stored timestamps without
/// clock drift. `own_entity` is the local player's active character entity ID
/// (or `NO_ID`), and `target_entity` is the entity ID currently under the
/// player's target block (or `NO_ID`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ViewFrameInfo {
    pub view_ms: u64,
    pub dt_secs: f32,
    pub alpha: f32,
    pub own_entity: u32,
    pub target_entity: u32,
    pub entity_count: u32,
    pub flags: u32,
}

/// Interpolated entity state returned by `read_entities_batch` and
/// `read_entity_by_id` (48 bytes, explicitly padded).
///
/// `pos` is in game space (Z up, metres) at the entity's movement-box origin,
/// which sits 0.61 m (24 units) above a player's soles. `yaw` is the entity's
/// facing angle in degrees. `anim_id` is the entity's torso `sim::motion::Anim`
/// index (0 when the entity has no movement state). `faction` is the entity's
/// effective faction ID (0 for non-fighters), and `entity_flags::HOSTILE` is
/// set when the entity is hostile to the local player's party.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ViewEntity {
    pub id: u32,
    pub flags: u32,
    pub pos: [f32; 3],
    pub yaw: f32,
    pub hp: i32,
    pub max_hp: i32,
    pub fp: i32,
    pub max_fp: i32,
    pub anim_id: u16,
    pub faction: u8,
    pub pad0: u8,
    pub pad1: u32,
}

/// Header preceding each entity's component payload in `read_component_batch`
/// (8 bytes, followed by `align4(len)` bytes of payload).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ViewCompHeader {
    pub entity_id: u32,
    pub len: u16,
    pub pad: u16,
}

/// Header preceding each discrete `ModNotice` payload in `read_notices_batch`
/// (8 bytes, followed by `align4(len)` bytes of payload).
///
/// `mod_index` is the 0-based position of the emitting sim mod in this view
/// mod's `[view_wasm].notices` subscription list, never the profile's
/// load-order `sim_mod_index`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ViewNoticeHeader {
    pub mod_index: u16,
    pub tag: u16,
    pub len: u16,
    pub pad: u16,
}

/// Extended entity state returned by `read_entity_ext` (40 bytes, align 4).
/// Preserves [`ViewEntity`]'s 48-byte v1 layout unchanged.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ViewEntityExt {
    pub id: u32,
    pub aim_pos: [f32; 3],
    pub velocity: [f32; 3],
    pub saber_style: u8,
    pub saber_lit: u8,
    pub grounded: u8,
    pub pad0: u8,
    pub flags_ext: u32,
    pub pad1: u32,
}

/// Client-local input, mouse/stick deltas, and previous-frame scene camera
/// pose returned by `read_view_inputs` (64 bytes, align 8).
///
/// Note: `camera_*` and `viewport_*` reflect the previous frame's active scene
/// camera (`PostUpdate`), while world markers emitted via `set_world_marker`
/// are projected using the current frame's camera.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ViewInputState {
    pub pressed_mask: u64,
    pub held_mask: u64,
    pub camera_pos: [f32; 3],
    pub camera_yaw: f32,
    pub camera_pitch: f32,
    pub camera_fov: f32,
    pub mouse_dx: f32,
    pub mouse_dy: f32,
    pub stick_rx: f32,
    pub stick_ry: f32,
    pub viewport_w: f32,
    pub viewport_h: f32,
}

/// Extensible descriptor passed by pointer to `set_world_marker` (64 bytes, align 4).
///
/// Guests must set `size = size_of::<WorldMarkerDesc>() as u32` (64) and leave
/// `reserved` zeroed so future fields can be added safely without breaking v2.
/// `entity_id` is reserved for future entity/bone attachment (`0` / `NO_ID` when unused).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WorldMarkerDesc {
    pub size: u32,
    pub id: u32,
    pub entity_id: u32,
    pub style: u32,
    pub flags: u32,
    pub pos: [f32; 3],
    pub color: [f32; 4],
    pub size_px: f32,
    pub reserved: [u32; 3],
}

/// The mouse cursor and buttons returned by `read_pointer_state` (40 bytes,
/// align 4, View ABI v3).
///
/// `cursor_x` and `cursor_y` are in logical window pixels from the top left.
/// `wheel_y` is positive when the wheel turns away from the player.
/// `drag_dx` and `drag_dy` are how far the cursor moved since the button
/// that started the drag went down. The button masks use [`pointer_buttons`]
/// and `flags` uses [`pointer_flags`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ViewPointerState {
    pub cursor_x: f32,
    pub cursor_y: f32,
    pub window_w: f32,
    pub window_h: f32,
    pub scale_factor: f32,
    pub wheel_x: f32,
    pub wheel_y: f32,
    pub drag_dx: f32,
    pub drag_dy: f32,
    pub buttons_held: u8,
    pub buttons_pressed: u8,
    pub buttons_released: u8,
    pub flags: u8,
}

impl ViewPointerState {
    /// Whether a HUD control or an open screen is under the cursor.
    pub const fn ui_captured_pointer(&self) -> bool {
        self.flags & pointer_flags::UI_CAPTURED != 0
    }

    /// Whether `button` ([`pointer_buttons`]) went down this frame.
    pub const fn pressed(&self, button: u8) -> bool {
        self.buttons_pressed & button != 0
    }
}

/// What lies under the cursor, written by `pick_world_at_cursor` (48 bytes,
/// align 4, View ABI v3).
///
/// `hit_kind` uses [`pick_kind`]. `entity_id` is the hit object's view
/// entity ID, or `NO_ID` for the ground. `object_kind` uses
/// [`pick_object_kind`]. `flags` uses [`pick_flags`]. `world_pos` is where
/// the ray hit, in game space (Z up, metres). `menu_pos` is where a radial
/// menu for the object should open. `walkable` is 1 when a character could
/// walk to `world_pos`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WorldPickResult {
    pub hit_kind: u32,
    pub entity_id: u32,
    pub object_kind: u32,
    pub flags: u32,
    pub world_pos: [f32; 3],
    pub menu_pos: [f32; 3],
    pub distance_m: f32,
    pub walkable: u32,
}

/// A world point seen on the window, written by `project_world_to_screen`
/// (24 bytes, align 4, View ABI v3).
///
/// `x` and `y` are logical window pixels. `nx` and `ny` are the same point
/// from 0 to 1 across the window. `depth` is the distance along the camera's
/// view in metres. `flags` uses [`screen_flags`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ViewScreenPoint {
    pub x: f32,
    pub y: f32,
    pub nx: f32,
    pub ny: f32,
    pub depth: f32,
    pub flags: u32,
}

impl ViewScreenPoint {
    /// Whether the point is in front of the camera.
    pub const fn in_front(&self) -> bool {
        self.flags & screen_flags::IN_FRONT != 0
    }
}

/// A click, right click or wheel turn on a HUD control whose layout names a
/// `view:<input_id>:<arg>` event (40 bytes, align 4, View ABI v3).
///
/// `kind` uses [`ui_event_kind`]. `id` holds the input id's first `id_len`
/// bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewUiEvent {
    pub kind: u16,
    pub id_len: u16,
    pub arg: i32,
    pub id: [u8; MAX_UI_EVENT_ID_BYTES],
}

impl Default for ViewUiEvent {
    fn default() -> Self {
        Self {
            kind: 0,
            id_len: 0,
            arg: 0,
            id: [0; MAX_UI_EVENT_ID_BYTES],
        }
    }
}

impl ViewUiEvent {
    /// An event of `kind` for the input `input_id` with `arg`. An input id
    /// longer than [`MAX_UI_EVENT_ID_BYTES`] is cut short.
    pub fn new(kind: u16, input_id: &str, arg: i32) -> Self {
        let mut event = Self {
            kind,
            arg,
            ..Self::default()
        };
        let len = input_id.len().min(MAX_UI_EVENT_ID_BYTES);
        event.id[..len].copy_from_slice(&input_id.as_bytes()[..len]);
        event.id_len = len as u16;
        event
    }

    /// The input id the event carries.
    pub fn input_id(&self) -> &str {
        let len = (self.id_len as usize).min(MAX_UI_EVENT_ID_BYTES);
        core::str::from_utf8(&self.id[..len]).unwrap_or("")
    }
}

const _: () = assert!(size_of::<ViewFrameInfo>() == 32 && align_of::<ViewFrameInfo>() == 8);
const _: () = assert!(size_of::<ViewEntityExt>() == 40 && align_of::<ViewEntityExt>() == 4);
const _: () = assert!(size_of::<ViewInputState>() == 64 && align_of::<ViewInputState>() == 8);
const _: () = assert!(size_of::<WorldMarkerDesc>() == 64 && align_of::<WorldMarkerDesc>() == 4);
const _: () = assert!(size_of::<ViewPointerState>() == 40 && align_of::<ViewPointerState>() == 4);
const _: () = assert!(size_of::<WorldPickResult>() == 48 && align_of::<WorldPickResult>() == 4);
const _: () = assert!(size_of::<ViewScreenPoint>() == 24 && align_of::<ViewScreenPoint>() == 4);
const _: () = assert!(size_of::<ViewUiEvent>() == 40 && align_of::<ViewUiEvent>() == 4);

/// Privacy predicate for exposing a fighter entity to client-only `[view_wasm]` mods.
///
/// Always permits the local player's own entity. For any other fighter:
/// - Strips hidden or unseen invisible non-party / hostile fighters (including
///   PvP opponents in `FriendlyFire::Full` areas).
/// - Strips stealthed (`covert.stealth`) hostile fighters regardless of `Kind`
///   so client-only view mods cannot build stealth-radar cheats.
pub const fn view_entity_visible(
    is_own: bool,
    in_party: bool,
    hostile: bool,
    hidden: bool,
    invisible: bool,
    sees_invisible: bool,
    stealth: bool,
) -> bool {
    if is_own {
        return true;
    }
    if (hostile || !in_party) && (hidden || (invisible && !sees_invisible)) {
        return false;
    }
    if hostile && stealth {
        return false;
    }
    true
}

/// Whether View ABI v2 look steering (`set_look_steer` / `SUPPRESS_LOOK`) is
/// permitted for the current session and area.
///
/// Disabled whenever client mods are disallowed by the host/session policy or
/// when area friendly fire is full (PvP arena).
pub const fn look_steer_permitted(allow_client_mods: bool, full_friendly_fire: bool) -> bool {
    allow_client_mods && !full_friendly_fire
}

/// Whether a world pick may return a trap or a mine to a view mod. A trap or
/// mine shows only after the party has found it, and a disarmed one never
/// shows. This matches the trap rule of `read_entities_batch`.
pub const fn view_trap_visible(found_by_party: bool, disarmed: bool) -> bool {
    found_by_party && !disarmed
}

/// What one candidate under the cursor is, for [`view_pick_visible`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PickCandidate {
    /// The [`pick_kind`] the candidate would be reported as.
    pub kind: u32,
    /// The candidate is the local player's own character.
    pub is_own: bool,
    pub in_party: bool,
    pub hostile: bool,
    pub hidden: bool,
    pub invisible: bool,
    /// The local player's character can see invisible characters.
    pub sees_invisible: bool,
    /// The candidate is in stealth.
    pub stealth: bool,
    /// The candidate is a trap or mine the party has found.
    pub found_by_party: bool,
    /// The candidate is a trap or mine that is disarmed.
    pub disarmed: bool,
}

/// The privacy filter of `pick_world_at_cursor`. A pick skips a candidate
/// that this returns false for and goes on to whatever lies behind it.
///
/// - An actor shows by the same rule as `read_entities_batch`
///   ([`view_entity_visible`]). A stealthed hostile and a hidden enemy never
///   show.
/// - A trigger or a mine shows only when it is a trap or mine the party has
///   found and that is not disarmed ([`view_trap_visible`]).
/// - Placeables, doors and the ground always show.
pub const fn view_pick_visible(candidate: PickCandidate) -> bool {
    match candidate.kind {
        pick_kind::ACTOR => view_entity_visible(
            candidate.is_own,
            candidate.in_party,
            candidate.hostile,
            candidate.hidden,
            candidate.invisible,
            candidate.sees_invisible,
            candidate.stealth,
        ),
        pick_kind::TRIGGER | pick_kind::MINE => {
            view_trap_visible(candidate.found_by_party, candidate.disarmed)
        }
        pick_kind::NONE => false,
        _ => !candidate.hidden,
    }
}

// ============================================================================
// SDK v0.2 — Zero-Dep, Zero-Alloc Typed Helpers & Host Wrappers
// ============================================================================

/// Typed return value of `has_los`, eliminating raw `1 / 0 / -1 / -2` ambiguity.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LosResult {
    Clear = los_status::CLEAR,
    Blocked = los_status::BLOCKED,
    Invalid = los_status::INVALID,
    BudgetExhausted = los_status::BUDGET_EXHAUSTED,
}

impl LosResult {
    #[inline(always)]
    pub const fn from_raw(code: i32) -> Self {
        match code {
            los_status::CLEAR => Self::Clear,
            los_status::BLOCKED => Self::Blocked,
            los_status::BUDGET_EXHAUSTED => Self::BudgetExhausted,
            _ => Self::Invalid,
        }
    }

    #[inline(always)]
    pub const fn is_clear(self) -> bool {
        matches!(self, Self::Clear)
    }

    #[inline(always)]
    pub const fn is_blocked(self) -> bool {
        matches!(self, Self::Blocked)
    }
}

/// Typed return value of `set_look_steer`, eliminating raw `0 / -1 / -2` polarity traps.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookSteerResult {
    Ok = look_steer_status::OK,
    Invalid = look_steer_status::INVALID,
    Denied = look_steer_status::DENIED,
}

impl LookSteerResult {
    #[inline(always)]
    pub const fn from_raw(code: i32) -> Self {
        match code {
            look_steer_status::OK => Self::Ok,
            look_steer_status::DENIED => Self::Denied,
            _ => Self::Invalid,
        }
    }

    #[inline(always)]
    pub const fn is_ok(self) -> bool {
        matches!(self, Self::Ok)
    }

    #[inline(always)]
    pub const fn is_denied(self) -> bool {
        matches!(self, Self::Denied)
    }
}

impl ViewFrameInfo {
    /// Active controlled entity ID, or `None` when `NO_ID`.
    #[inline(always)]
    pub const fn own_entity_id(&self) -> Option<u32> {
        if self.own_entity == crate::NO_ID {
            None
        } else {
            Some(self.own_entity)
        }
    }

    /// Current target-block entity ID, or `None` when `NO_ID`.
    #[inline(always)]
    pub const fn target_entity_id(&self) -> Option<u32> {
        if self.target_entity == crate::NO_ID {
            None
        } else {
            Some(self.target_entity)
        }
    }

    #[inline(always)]
    pub const fn is_paused(&self) -> bool {
        (self.flags & frame_flags::PAUSED) != 0
    }

    #[inline(always)]
    pub const fn is_talking(&self) -> bool {
        (self.flags & frame_flags::TALKING) != 0
    }

    #[inline(always)]
    pub const fn is_ui_open(&self) -> bool {
        (self.flags & frame_flags::UI_OPEN) != 0
    }

    #[inline(always)]
    pub const fn look_steer_allowed(&self) -> bool {
        (self.flags & frame_flags::LOOK_STEER_ALLOWED) != 0
    }

    /// True when the stock camera or UI owns presentation (pause, dialogue,
    /// fixed/script camera, or open UI screen).
    #[inline(always)]
    pub const fn is_camera_blocked(&self) -> bool {
        (self.flags
            & (frame_flags::PAUSED
                | frame_flags::TALKING
                | frame_flags::CAMERA_TAKEN
                | frame_flags::UI_OPEN))
            != 0
    }

    /// Whether this view mod's own switchable `[sim]` mode is turned on.
    #[inline(always)]
    pub const fn is_mode_active(&self) -> bool {
        self.flags & frame_flags::MODE_ACTIVE != 0
    }

    /// Whether a minigame runs (swoop racing, the turret game or pazaak).
    #[inline(always)]
    pub const fn is_minigame(&self) -> bool {
        self.flags & frame_flags::MINIGAME != 0
    }

    /// Whether the active game is KOTOR 2 (TSL).
    #[inline(always)]
    pub const fn is_tsl(&self) -> bool {
        self.flags & frame_flags::TSL != 0
    }

    /// Whether the player's Click-to-Move option is turned on.
    #[inline(always)]
    pub const fn click_to_move(&self) -> bool {
        self.flags & frame_flags::CLICK_TO_MOVE != 0
    }

    /// Whether a camera rig may not move the camera this frame. A camera rig
    /// keeps moving while the game is paused, because the player looks
    /// around the paused battle. Conversations, fixed script cameras, open
    /// screens and minigames still stop it, and so does a mode that is not
    /// active.
    #[inline(always)]
    pub const fn is_camera_rig_blocked(&self) -> bool {
        !self.is_mode_active()
            || (self.flags
                & (frame_flags::TALKING
                    | frame_flags::CAMERA_TAKEN
                    | frame_flags::UI_OPEN
                    | frame_flags::MINIGAME))
                != 0
    }
}

impl ViewEntity {
    #[inline(always)]
    pub const fn is_alive(&self) -> bool {
        (self.flags & entity_flags::ALIVE) != 0
    }

    #[inline(always)]
    pub const fn is_fighter(&self) -> bool {
        (self.flags & entity_flags::FIGHTER) != 0
    }

    #[inline(always)]
    pub const fn is_party(&self) -> bool {
        (self.flags & entity_flags::PARTY) != 0
    }

    #[inline(always)]
    pub const fn is_hostile(&self) -> bool {
        (self.flags & entity_flags::HOSTILE) != 0
    }

    #[inline(always)]
    pub const fn is_targetable(&self) -> bool {
        (self.flags & entity_flags::TARGETABLE) != 0
    }
}

/// Extensible `const` builder for [`WorldMarkerDesc`] that guarantees `size == 64`
/// and zeroed `reserved` padding.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldMarkerBuilder(WorldMarkerDesc);

impl WorldMarkerBuilder {
    #[inline(always)]
    pub const fn new(id: u32, pos: [f32; 3]) -> Self {
        Self(WorldMarkerDesc {
            size: core::mem::size_of::<WorldMarkerDesc>() as u32,
            id,
            entity_id: crate::NO_ID,
            style: marker_style::DIAMOND,
            flags: 0,
            pos,
            color: [1.0, 1.0, 1.0, 1.0],
            size_px: 20.0,
            reserved: [0; 3],
        })
    }

    #[inline(always)]
    pub const fn entity(mut self, entity_id: u32) -> Self {
        self.0.entity_id = entity_id;
        self
    }

    #[inline(always)]
    pub const fn style(mut self, style: u32) -> Self {
        self.0.style = style;
        self
    }

    #[inline(always)]
    pub const fn depth_sort(mut self, on: bool) -> Self {
        if on {
            self.0.flags |= marker_flags::DEPTH_SORT;
        } else {
            self.0.flags &= !marker_flags::DEPTH_SORT;
        }
        self
    }

    #[inline(always)]
    pub const fn color(mut self, rgba: [f32; 4]) -> Self {
        self.0.color = rgba;
        self
    }

    #[inline(always)]
    pub const fn size_px(mut self, px: f32) -> Self {
        self.0.size_px = px;
        self
    }

    #[inline(always)]
    pub const fn build(self) -> WorldMarkerDesc {
        self.0
    }
}

/// Pure, target-independent decoder for one page written by `read_component_batch`.
///
/// `record_count` is the **record count** returned by `read_component_batch`
/// (not a byte length). Visits `(entity_id, payload)` for each well-formed
/// record and returns the number of records visited.
#[inline]
pub fn parse_component_batch<'a>(
    buf: &'a [u8],
    record_count: usize,
    mut visit: impl FnMut(u32, &'a [u8]),
) -> usize {
    let hdr_size = core::mem::size_of::<ViewCompHeader>();
    let mut pos = 0usize;
    let mut visited = 0usize;
    while visited < record_count && pos + hdr_size <= buf.len() {
        // SAFETY: `pos + hdr_size <= buf.len()` and `read_unaligned` allows any alignment.
        let hdr = unsafe {
            buf.as_ptr()
                .add(pos)
                .cast::<ViewCompHeader>()
                .read_unaligned()
        };
        pos += hdr_size;
        let len = usize::from(hdr.len);
        let padded = align4(len);
        if pos + padded > buf.len() {
            break;
        }
        visit(hdr.entity_id, &buf[pos..pos + len]);
        pos += padded;
        visited += 1;
    }
    visited
}

/// Pure, target-independent decoder for one page written by `read_notices_batch`.
///
/// `record_count` is the **record count** returned by `read_notices_batch`
/// (not a byte length). Visits `(mod_index, tag, payload)` for each well-formed
/// notice and returns the number of notices visited.
#[inline]
pub fn parse_notice_batch<'a>(
    buf: &'a [u8],
    record_count: usize,
    mut visit: impl FnMut(u16, u16, &'a [u8]),
) -> usize {
    let hdr_size = core::mem::size_of::<ViewNoticeHeader>();
    let mut pos = 0usize;
    let mut visited = 0usize;
    while visited < record_count && pos + hdr_size <= buf.len() {
        // SAFETY: `pos + hdr_size <= buf.len()` and `read_unaligned` allows any alignment.
        let hdr = unsafe {
            buf.as_ptr()
                .add(pos)
                .cast::<ViewNoticeHeader>()
                .read_unaligned()
        };
        pos += hdr_size;
        let len = usize::from(hdr.len);
        let padded = align4(len);
        if pos + padded > buf.len() {
            break;
        }
        visit(hdr.mod_index, hdr.tag, &buf[pos..pos + len]);
        pos += padded;
        visited += 1;
    }
    visited
}

/// Safe, zero-allocation `wasm32` wrappers around all `"kjk_view"` hostcalls.
#[cfg(target_arch = "wasm32")]
pub mod host {
    use super::*;
    pub use crate::wasm::host::{atan2_deg, sin_cos, sin_cos_deg};

    #[link(wasm_import_module = "kjk_view")]
    unsafe extern "C" {
        fn read_frame_info(dst: *mut ViewFrameInfo) -> i32;
        fn read_entities_batch(start: i32, dst: *mut ViewEntity, dst_cap: i32) -> i32;
        fn read_entity_by_id(entity_id: i32, dst: *mut ViewEntity) -> i32;
        fn read_entity_ext(entity_id: i32, dst: *mut ViewEntityExt) -> i32;
        fn read_entities_ext_batch(start: i32, dst: *mut ViewEntityExt, dst_cap: i32) -> i32;
        fn read_view_inputs(dst: *mut ViewInputState) -> i32;
        fn has_los(ax: f32, ay: f32, az: f32, bx: f32, by: f32, bz: f32) -> i32;
        fn read_component_batch(comp_idx: i32, start: i32, dst: *mut u8, dst_cap: i32) -> i32;
        fn read_notices_batch(start: i32, dst: *mut u8, dst_cap: i32) -> i32;

        fn emit_visual(row: i32, entity_id: i32, x: f32, y: f32, z: f32) -> i32;
        fn emit_burst(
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
            life_ms: i32,
        ) -> i32;
        fn emit_beam(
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
            life_ms: i32,
        ) -> i32;
        fn emit_light_pulse(
            x: f32,
            y: f32,
            z: f32,
            r: f32,
            g: f32,
            b: f32,
            strength: f32,
            radius: f32,
            life_ms: i32,
        ) -> i32;
        fn emit_entity_glow(
            entity_id: i32,
            r: f32,
            g: f32,
            b: f32,
            strength: f32,
            life_ms: i32,
        ) -> i32;

        fn emit_audio_2d(path_ptr: *const u8, path_len: i32, gain: f32, rate: f32) -> i32;
        fn emit_audio_3d(
            path_ptr: *const u8,
            path_len: i32,
            x: f32,
            y: f32,
            z: f32,
            entity_id: i32,
            channel: i32,
            gain: f32,
            rate: f32,
        ) -> i32;
        fn hold_audio_loop(
            path_ptr: *const u8,
            path_len: i32,
            x: f32,
            y: f32,
            z: f32,
            gain: f32,
            rate: f32,
        ) -> i32;
        fn stop_audio_channel(entity_id: i32, channel: i32) -> i32;

        fn bus_set_bool(key_ptr: *const u8, key_len: i32, val: i32) -> i32;
        fn bus_set_i64(key_ptr: *const u8, key_len: i32, val: i64) -> i32;
        fn bus_set_f32(key_ptr: *const u8, key_len: i32, val: f32) -> i32;
        fn bus_set_ratio(key_ptr: *const u8, key_len: i32, cur: f32, max: f32) -> i32;
        fn bus_set_str(key_ptr: *const u8, key_len: i32, val_ptr: *const u8, val_len: i32) -> i32;
        fn bus_set_color(key_ptr: *const u8, key_len: i32, r: f32, g: f32, b: f32) -> i32;
        fn bus_remove(key_ptr: *const u8, key_len: i32) -> i32;

        fn send_mod_input(
            target_idx: i32,
            input_id_ptr: *const u8,
            input_id_len: i32,
            payload_ptr: *const u8,
            payload_len: i32,
        ) -> i32;

        fn set_camera_additive(
            ox: f32,
            oy: f32,
            oz: f32,
            dpitch: f32,
            dyaw: f32,
            droll: f32,
            dfov: f32,
            shake_amp: f32,
            shake_freq: f32,
        ) -> i32;
        fn set_camera_override(
            px: f32,
            py: f32,
            pz: f32,
            pitch: f32,
            yaw: f32,
            roll: f32,
            fov: f32,
            blend: f32,
        ) -> i32;
        fn set_look_steer(yaw_deg: f32, pitch_deg: f32, blend: f32, flags: i32) -> i32;
        fn set_world_marker(desc: *const WorldMarkerDesc) -> i32;

        fn set_cursor_mode(mode: i32, icon_ptr: *const u8, icon_len: i32) -> i32;
        fn read_pointer_state(dst: *mut ViewPointerState) -> i32;
        fn read_ui_events(dst: *mut ViewUiEvent, dst_cap: i32) -> i32;
        fn pick_world_at_cursor(x: f32, y: f32, max_dist: f32, dst: *mut WorldPickResult) -> i32;
        fn project_world_to_screen(x: f32, y: f32, z: f32, dst: *mut ViewScreenPoint) -> i32;
        fn bus_set_icon(
            key_ptr: *const u8,
            key_len: i32,
            icon_ptr: *const u8,
            icon_len: i32,
        ) -> i32;
        fn bus_set_pos(key_ptr: *const u8, key_len: i32, x: f32, y: f32, visible: i32) -> i32;
        fn read_reticle_point(entity_id: u32, dst: *mut [f32; 3]) -> i32;
    }

    /// The point on the object `entity_id`'s posed model where the original
    /// game centres its targeting reticle, in game-space metres (View ABI
    /// v4). For a creature it is the head. For a door or a placeable it is
    /// the model's look-at point. `None` when the object has no drawn model
    /// or a view mod may not see it.
    #[inline(always)]
    pub fn reticle_point(entity_id: u32) -> Option<[f32; 3]> {
        let mut out = [0.0f32; 3];
        let n = unsafe { read_reticle_point(entity_id, &raw mut out) };
        (n == core::mem::size_of::<[f32; 3]>() as i32).then_some(out)
    }

    /// Asks for a cursor mode ([`cursor_mode`]) and a KOTOR cursor texture
    /// ([`cursor_icon`]). An empty `icon` keeps the default arrow. Returns a
    /// [`cursor_status`] code.
    #[inline(always)]
    pub fn set_cursor(mode: u32, icon: &str) -> i32 {
        unsafe { set_cursor_mode(mode as i32, icon.as_ptr(), icon.len() as i32) }
    }

    /// Reads [`ViewPointerState`] (View ABI v3).
    #[inline(always)]
    pub fn read_pointer_state_checked() -> Option<ViewPointerState> {
        let mut state = ViewPointerState::default();
        let n = unsafe { read_pointer_state(&raw mut state) };
        (n == core::mem::size_of::<ViewPointerState>() as i32).then_some(state)
    }

    /// Fills `dst` with this frame's UI events and returns how many it
    /// wrote.
    #[inline(always)]
    pub fn read_ui_events_into(dst: &mut [ViewUiEvent]) -> usize {
        let n = unsafe { read_ui_events(dst.as_mut_ptr(), dst.len() as i32) };
        n.max(0) as usize
    }

    /// Picks what lies under the window point `(x, y)` within `max_dist`
    /// metres. Returns `None` for no hit, a used-up pick count or a bad
    /// argument.
    #[inline(always)]
    pub fn pick_world(x: f32, y: f32, max_dist: f32) -> Option<WorldPickResult> {
        let mut out = WorldPickResult::default();
        let n = unsafe { pick_world_at_cursor(x, y, max_dist, &raw mut out) };
        (n > 0 && out.hit_kind != pick_kind::NONE).then_some(out)
    }

    /// Projects the game-space point `pos` onto the window.
    #[inline(always)]
    pub fn project_to_screen(pos: [f32; 3]) -> Option<ViewScreenPoint> {
        let mut out = ViewScreenPoint::default();
        let n = unsafe { project_world_to_screen(pos[0], pos[1], pos[2], &raw mut out) };
        (n == core::mem::size_of::<ViewScreenPoint>() as i32).then_some(out)
    }

    /// Writes a texture name to the mod's bus key `key`. An empty `icon`
    /// clears the picture.
    #[inline(always)]
    pub fn bus_icon(key: &str, icon: &str) -> i32 {
        unsafe {
            bus_set_icon(
                key.as_ptr(),
                key.len() as i32,
                icon.as_ptr(),
                icon.len() as i32,
            )
        }
    }

    /// Writes a window position to the mod's bus key `key`.
    #[inline(always)]
    pub fn bus_pos(key: &str, x: f32, y: f32, visible: bool) -> i32 {
        unsafe { bus_set_pos(key.as_ptr(), key.len() as i32, x, y, visible as i32) }
    }

    /// Reads [`ViewFrameInfo`], verifying the exact byte count written.
    #[inline(always)]
    pub fn read_frame_info_checked() -> Option<ViewFrameInfo> {
        let mut info = ViewFrameInfo::default();
        let n = unsafe { read_frame_info(&raw mut info) };
        (n == core::mem::size_of::<ViewFrameInfo>() as i32).then_some(info)
    }

    /// Reads [`ViewInputState`] (View ABI v2), verifying the exact byte count written.
    #[inline(always)]
    pub fn read_view_inputs_checked() -> Option<ViewInputState> {
        let mut inp = ViewInputState::default();
        let n = unsafe { read_view_inputs(&raw mut inp) };
        (n == core::mem::size_of::<ViewInputState>() as i32).then_some(inp)
    }

    /// Looks up a visible [`ViewEntity`] by `entity_id`.
    #[inline(always)]
    pub fn read_entity_by_id_checked(entity_id: u32) -> Option<ViewEntity> {
        let mut ent = ViewEntity::default();
        (unsafe { read_entity_by_id(entity_id as i32, &raw mut ent) } == 1).then_some(ent)
    }

    /// Looks up a visible [`ViewEntityExt`] by `entity_id` (View ABI v2).
    #[inline(always)]
    pub fn read_entity_ext_checked(entity_id: u32) -> Option<ViewEntityExt> {
        let mut ext = ViewEntityExt::default();
        (unsafe { read_entity_ext(entity_id as i32, &raw mut ext) } == 1).then_some(ext)
    }

    /// Auto-paginating component batch reader over a caller-owned scratch buffer.
    /// Returns total component rows visited.
    #[inline]
    pub fn for_each_component(
        comp_idx: u32,
        buf: &mut [u8],
        mut visit: impl FnMut(u32, &[u8]),
    ) -> usize {
        let cap = buf.len().min(i32::MAX as usize) as i32;
        let mut start = 0i32;
        let mut total = 0usize;
        loop {
            let count =
                unsafe { read_component_batch(comp_idx as i32, start, buf.as_mut_ptr(), cap) };
            if count <= 0 {
                break;
            }
            let n = parse_component_batch(buf, count as usize, &mut visit);
            total += n;
            if n == 0 {
                break;
            }
            start = start.saturating_add(count);
        }
        total
    }

    /// Auto-paginating discrete notice reader over a caller-owned scratch buffer.
    /// Calls `visit(mod_index, tag, payload)` and returns total notices visited.
    #[inline]
    pub fn for_each_notice(buf: &mut [u8], mut visit: impl FnMut(u16, u16, &[u8])) -> usize {
        let cap = buf.len().min(i32::MAX as usize) as i32;
        let mut start = 0i32;
        let mut total = 0usize;
        loop {
            let count = unsafe { read_notices_batch(start, buf.as_mut_ptr(), cap) };
            if count <= 0 {
                break;
            }
            let n = parse_notice_batch(buf, count as usize, &mut visit);
            total += n;
            if n == 0 {
                break;
            }
            start = start.saturating_add(count);
        }
        total
    }

    /// Zero-allocation paginating iterator over all visible [`ViewEntity`] rows.
    ///
    /// Stops immediately on a short page (`count < buf.len()`), honoring the
    /// frozen host full-page contract to save one `FUEL_BATCH_BASE` hostcall.
    pub struct EntitiesIter<'a> {
        buf: &'a mut [ViewEntity],
        start: i32,
        len: usize,
        pos: usize,
        done: bool,
    }

    impl<'a> EntitiesIter<'a> {
        #[inline(always)]
        pub fn new(buf: &'a mut [ViewEntity]) -> Self {
            Self {
                done: buf.is_empty(),
                buf,
                start: 0,
                len: 0,
                pos: 0,
            }
        }
    }

    impl Iterator for EntitiesIter<'_> {
        type Item = ViewEntity;

        #[inline]
        fn next(&mut self) -> Option<ViewEntity> {
            if self.pos >= self.len {
                if self.done {
                    return None;
                }
                let cap_bytes = (self.buf.len() * core::mem::size_of::<ViewEntity>())
                    .min(i32::MAX as usize) as i32;
                let count =
                    unsafe { read_entities_batch(self.start, self.buf.as_mut_ptr(), cap_bytes) };
                if count <= 0 {
                    self.done = true;
                    return None;
                }
                self.len = (count as usize).min(self.buf.len());
                self.pos = 0;
                self.start = self.start.saturating_add(self.len as i32);
                if self.len < self.buf.len() {
                    self.done = true;
                }
            }
            let item = self.buf[self.pos];
            self.pos += 1;
            Some(item)
        }
    }

    /// Zero-allocation paginating iterator over all visible [`ViewEntityExt`] rows (View ABI v2).
    pub struct EntitiesExtIter<'a> {
        buf: &'a mut [ViewEntityExt],
        start: i32,
        len: usize,
        pos: usize,
        done: bool,
    }

    impl<'a> EntitiesExtIter<'a> {
        #[inline(always)]
        pub fn new(buf: &'a mut [ViewEntityExt]) -> Self {
            Self {
                done: buf.is_empty(),
                buf,
                start: 0,
                len: 0,
                pos: 0,
            }
        }
    }

    impl Iterator for EntitiesExtIter<'_> {
        type Item = ViewEntityExt;

        #[inline]
        fn next(&mut self) -> Option<ViewEntityExt> {
            if self.pos >= self.len {
                if self.done {
                    return None;
                }
                let cap_bytes = (self.buf.len() * core::mem::size_of::<ViewEntityExt>())
                    .min(i32::MAX as usize) as i32;
                let count = unsafe {
                    read_entities_ext_batch(self.start, self.buf.as_mut_ptr(), cap_bytes)
                };
                if count <= 0 {
                    self.done = true;
                    return None;
                }
                self.len = (count as usize).min(self.buf.len());
                self.pos = 0;
                self.start = self.start.saturating_add(self.len as i32);
                if self.len < self.buf.len() {
                    self.done = true;
                }
            }
            let item = self.buf[self.pos];
            self.pos += 1;
            Some(item)
        }
    }

    #[inline(always)]
    pub fn check_los(from: [f32; 3], to: [f32; 3]) -> LosResult {
        LosResult::from_raw(unsafe { has_los(from[0], from[1], from[2], to[0], to[1], to[2]) })
    }

    #[inline(always)]
    pub fn steer_look(yaw_deg: f32, pitch_deg: f32, blend: f32, flags: u32) -> LookSteerResult {
        LookSteerResult::from_raw(unsafe {
            set_look_steer(yaw_deg, pitch_deg, blend, flags as i32)
        })
    }

    #[inline(always)]
    pub fn draw_world_marker(desc: &WorldMarkerDesc) -> bool {
        unsafe { set_world_marker(desc as *const WorldMarkerDesc) == 0 }
    }

    #[inline(always)]
    pub fn emit_visual_at(row: u16, entity_id: Option<u32>, pos: [f32; 3]) -> bool {
        let id = entity_id.unwrap_or(crate::NO_ID) as i32;
        unsafe { emit_visual(i32::from(row), id, pos[0], pos[1], pos[2]) == 0 }
    }

    #[inline(always)]
    pub fn emit_particle_burst(
        pos: [f32; 3],
        normal: [f32; 3],
        color: [f32; 3],
        count: u32,
        radius: f32,
        life_ms: u32,
    ) -> bool {
        unsafe {
            emit_burst(
                pos[0],
                pos[1],
                pos[2],
                normal[0],
                normal[1],
                normal[2],
                color[0],
                color[1],
                color[2],
                count as i32,
                radius,
                life_ms as i32,
            ) == 0
        }
    }

    #[inline(always)]
    pub fn emit_vfx_beam(
        from: [f32; 3],
        to: [f32; 3],
        color: [f32; 3],
        width: f32,
        life_ms: u32,
    ) -> bool {
        unsafe {
            emit_beam(
                from[0],
                from[1],
                from[2],
                to[0],
                to[1],
                to[2],
                color[0],
                color[1],
                color[2],
                width,
                life_ms as i32,
            ) == 0
        }
    }

    #[inline(always)]
    pub fn emit_light(
        pos: [f32; 3],
        color: [f32; 3],
        strength: f32,
        radius: f32,
        life_ms: u32,
    ) -> bool {
        unsafe {
            emit_light_pulse(
                pos[0],
                pos[1],
                pos[2],
                color[0],
                color[1],
                color[2],
                strength,
                radius,
                life_ms as i32,
            ) == 0
        }
    }

    #[inline(always)]
    pub fn emit_glow(entity_id: u32, color: [f32; 3], strength: f32, life_ms: u32) -> bool {
        unsafe {
            emit_entity_glow(
                entity_id as i32,
                color[0],
                color[1],
                color[2],
                strength,
                life_ms as i32,
            ) == 0
        }
    }

    #[inline(always)]
    pub fn play_audio_2d(path: &str, gain: f32, rate: f32) -> bool {
        unsafe { emit_audio_2d(path.as_ptr(), path.len() as i32, gain, rate) == 0 }
    }

    #[inline(always)]
    pub fn play_audio_3d(
        path: &str,
        pos: [f32; 3],
        entity_id: Option<u32>,
        channel: u8,
        gain: f32,
        rate: f32,
    ) -> bool {
        let id = entity_id.unwrap_or(crate::NO_ID) as i32;
        unsafe {
            emit_audio_3d(
                path.as_ptr(),
                path.len() as i32,
                pos[0],
                pos[1],
                pos[2],
                id,
                i32::from(channel),
                gain,
                rate,
            ) == 0
        }
    }

    #[inline(always)]
    pub fn hold_loop(path: &str, pos: [f32; 3], gain: f32, rate: f32) -> bool {
        unsafe {
            hold_audio_loop(
                path.as_ptr(),
                path.len() as i32,
                pos[0],
                pos[1],
                pos[2],
                gain,
                rate,
            ) == 0
        }
    }

    #[inline(always)]
    pub fn stop_audio(entity_id: u32, channel: u8) -> bool {
        unsafe { stop_audio_channel(entity_id as i32, i32::from(channel)) == 0 }
    }

    #[inline(always)]
    pub fn set_bus_bool(key: &str, val: bool) -> bool {
        unsafe { bus_set_bool(key.as_ptr(), key.len() as i32, i32::from(val)) == 0 }
    }

    #[inline(always)]
    pub fn set_bus_i64(key: &str, val: i64) -> bool {
        unsafe { bus_set_i64(key.as_ptr(), key.len() as i32, val) == 0 }
    }

    #[inline(always)]
    pub fn set_bus_f32(key: &str, val: f32) -> bool {
        unsafe { bus_set_f32(key.as_ptr(), key.len() as i32, val) == 0 }
    }

    #[inline(always)]
    pub fn set_bus_ratio(key: &str, cur: f32, max: f32) -> bool {
        unsafe { bus_set_ratio(key.as_ptr(), key.len() as i32, cur, max) == 0 }
    }

    #[inline(always)]
    pub fn set_bus_str(key: &str, val: &str) -> bool {
        unsafe {
            bus_set_str(
                key.as_ptr(),
                key.len() as i32,
                val.as_ptr(),
                val.len() as i32,
            ) == 0
        }
    }

    #[inline(always)]
    pub fn set_bus_color(key: &str, rgb: [f32; 3]) -> bool {
        unsafe { bus_set_color(key.as_ptr(), key.len() as i32, rgb[0], rgb[1], rgb[2]) == 0 }
    }

    #[inline(always)]
    pub fn remove_bus_key(key: &str) -> bool {
        unsafe { bus_remove(key.as_ptr(), key.len() as i32) == 0 }
    }

    #[inline(always)]
    pub fn send_input(target_idx: u32, input_id: &str, payload: &[u8]) -> bool {
        unsafe {
            send_mod_input(
                target_idx as i32,
                input_id.as_ptr(),
                input_id.len() as i32,
                payload.as_ptr(),
                payload.len() as i32,
            ) == 0
        }
    }

    #[inline(always)]
    pub fn camera_additive(
        offset: [f32; 3],
        dangles: [f32; 3],
        dfov: f32,
        shake_amp: f32,
        shake_freq: f32,
    ) -> bool {
        unsafe {
            set_camera_additive(
                offset[0], offset[1], offset[2], dangles[0], dangles[1], dangles[2], dfov,
                shake_amp, shake_freq,
            ) == 0
        }
    }

    #[inline(always)]
    pub fn camera_override(pos: [f32; 3], angles: [f32; 3], fov: f32, blend: f32) -> bool {
        unsafe {
            set_camera_override(
                pos[0], pos[1], pos[2], angles[0], angles[1], angles[2], fov, blend,
            ) == 0
        }
    }
}

/// Exports `kjk_view_abi_version() -> i32` returning [`VIEW_ABI_VERSION`].
#[macro_export]
macro_rules! export_view_mod {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn kjk_view_abi_version() -> i32 {
            $crate::view::VIEW_ABI_VERSION
        }
    };
}
