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

/// Current view WASM ABI version returned by `kjk_view_abi_version()`.
/// Adds opt-in v2 hostcalls (`read_entity_ext`, `read_view_inputs`, `has_los`,
/// `set_look_steer`, `set_world_marker`) while preserving v1 struct layouts.
pub const VIEW_ABI_VERSION: i32 = 2;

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
pub const MAX_BUS_KEYS_PER_MOD: usize = 64;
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
}

/// Bits of [`ViewEntity::flags`].
pub mod entity_flags {
    pub const ALIVE: u32 = 1 << 0;
    pub const FIGHTER: u32 = 1 << 1;
    pub const PARTY: u32 = 1 << 2;
    pub const HOSTILE: u32 = 1 << 3;
    pub const STEALTH: u32 = 1 << 4;
    pub const TARGETABLE: u32 = 1 << 5;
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

const _: () = assert!(size_of::<ViewEntityExt>() == 40 && align_of::<ViewEntityExt>() == 4);
const _: () = assert!(size_of::<ViewInputState>() == 64 && align_of::<ViewInputState>() == 8);
const _: () = assert!(size_of::<WorldMarkerDesc>() == 64 && align_of::<WorldMarkerDesc>() == 4);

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
