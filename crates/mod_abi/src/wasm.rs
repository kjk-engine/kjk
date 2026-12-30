//! The names and sizes of the WASM mod interface (`docs/WASM.md`).
//!
//! A WASM mod is a module built for `wasm32-unknown-unknown`. It exports its
//! memory as `memory`, a function `init_post_load` that the host runs once
//! after loading it, a function `io_buffer` that returns the address of
//! `IO_BYTES` bytes of its memory, and one function for each hook it
//! offers. It may import only the trig functions below.
//!
//! Every hook function has the C signature
//! `extern "C" fn(input: *const u8, input_len: u32, output: *mut u8, output_len: u32) -> i32`.
//! The host writes the hook's inputs at `input` and the value the hook
//! fills in at `output`, both inside the I/O buffer. The function changes
//! the value at `output` in place and returns 0. Any other return value is
//! a fault, and the host then keeps the value as it was before the call.
//!
//! What each hook receives and fills in:
//! - `kjk_on_damage`: the input is a `DamageCtx` followed by the target's
//!   running effects as `LastingView`s and any read-only component rows packed
//!   as `CompHeader` records. The output begins with a `DamageMod`. After
//!   `DamageMod`, an ABI v4 guest may write either a `NOTICE_TRAILER_MAGIC`
//!   notice block directly (when writing no component updates), or a `u32`
//!   component write count (`0..=16`) followed by `CompWriteHeader` records
//!   and an optional trailing `NOTICE_TRAILER_MAGIC` notice block.
//! - `kjk_tick`: the input is a `StatusStep`, which names the step and the
//!   number of entries `count`. The output is `count` `StatusEntry`s
//!   followed by `count` `StatDelta`s, all zero. One call covers at most
//!   `MOST_STATUS_ENTRIES` entries. The host calls the hook several times
//!   in one step when the step has more entries. `status_call` reads the
//!   call's values for a Rust mod.
//! - `kjk_apply`: the input is a `CastCtx`. The output is an `EffectCmds`.
//! - `kjk_score`: the input is an `AiView`. The output is a `TacticBids`.
//! - `kjk_eval_move`: the input is a `MoveActor` (plus optional component
//!   rows). The output is a `MoveMod`.
//! - `kjk_on_action`: the input is an `ActionCtx` followed by `payload_len`
//!   payload bytes. The output is an `EffectCmds` followed on ABI v4 by an
//!   optional `NOTICE_TRAILER_MAGIC` notice block. Returning more than
//!   `MOST_EFFECT_CMDS` commands faults with `BadOutput` and applies nothing.
//! - `kjk_component_tick`: the input is a `ComponentStep`. The output is
//!   `count` `ComponentRowHeader` + padded row slots followed by `count`
//!   `StatDelta`s, plus `NOTICE_TRAILER_RESERVE` (640 bytes) reserved at the
//!   end of every batch for an ABI v4 `NOTICE_TRAILER_MAGIC` notice block.
//!
//! The output starts at the first multiple of 8 bytes after the end of the
//! input.

use crate::{StatDelta, StatusEntry};

/// The module that a mod's imports name.
pub const IMPORT_MODULE: &str = "kjk";

/// The import `sin_cos_deg(degrees: f32) -> u64`. The low 32 bits of the
/// result are the sine's bits and the high 32 bits the cosine's
/// (`collision::trig::sin_cos_deg`).
pub const IMPORT_SIN_COS_DEG: &str = "sin_cos_deg";

/// The import `sin_cos(radians: f32) -> u64`, packed as `sin_cos_deg`'s
/// result is (`collision::trig::sin_cos`).
pub const IMPORT_SIN_COS: &str = "sin_cos";

/// The import `atan2_deg(y: f32, x: f32) -> f32`
/// (`collision::trig::atan2_deg`). When `y` or `x` is infinite or NaN the
/// result is 0, as `sin_cos_deg` treats such an angle as 0.
pub const IMPORT_ATAN2_DEG: &str = "atan2_deg";

/// Legacy Phase 2B.3 sim ABI version accepted for backwards compatibility.
pub const ABI_VERSION_V3: u32 = 3;

/// Phase 3 sim ABI version (discrete `ModNotice` trailers), accepted for backwards compatibility.
pub const ABI_VERSION_V4: u32 = 4;

/// Phase 3.5 / PR 4.1 sim ABI version (`kjk_move_tick`), accepted for backwards compatibility.
pub const ABI_VERSION_V5: u32 = 5;

/// Phase 4.5 / PR 4.5 sim ABI version, accepted for backwards compatibility.
pub const ABI_VERSION_V6: u32 = 6;

/// Current sim mod ABI version (PR 5.2): adds `kjk_combat_tick`,
/// `kjk_on_mode_change`, `"kjk_sim"` deterministic host query imports,
/// per-mod sim PRNG, typed mod settings, and validated `SimCmd` emission.
/// The host accepts `ABI_VERSION_V3` (3) through `ABI_VERSION` (7).
pub const ABI_VERSION: u32 = 7;

/// The module name for Sim ABI v7 deterministic host queries and `SimCmd`s.
pub const SIM_IMPORT_MODULE: &str = "kjk_sim";

/// `"kjk_sim"` deterministic host query & command imports (ABI v7).
pub const IMPORT_LIST_ACTIVE_COMBATANTS: &str = "list_active_combatants";
/// `list_active_combatants_from(start, out_ptr, cap) -> total_count`:
/// writes up to `cap` `CombatantEntry` rows starting at `start` and returns
/// the total number of active combatants in the area (Phase F).
pub const IMPORT_LIST_ACTIVE_COMBATANTS_FROM: &str = "list_active_combatants_from";
pub const IMPORT_READ_ACTOR_SUMMARY: &str = "read_actor_summary";
pub const IMPORT_READ_COMBAT_SHEET: &str = "read_combat_sheet";
pub const IMPORT_HAS_FEAT: &str = "has_feat";
pub const IMPORT_HAS_POWER: &str = "has_power";
pub const IMPORT_QUERY_INVENTORY_CONSUMABLES: &str = "query_inventory_consumables";
pub const IMPORT_CHECK_RELATION: &str = "check_relation";
pub const IMPORT_HAS_LOS: &str = "has_los";
/// `has_seen(observer, other) -> i32`: 1 when `observer` sees `other` now
/// (its perception list holds `other`), 0 when it does not, and a negative
/// error code when the host cannot tell.
pub const IMPORT_HAS_SEEN: &str = "has_seen";
pub const IMPORT_DISTANCE_M: &str = "distance_m";
pub const IMPORT_QUERY_ROUND_ANIM: &str = "query_round_anim";
pub const IMPORT_READ_SCRIPT_QUEUE_HEAD: &str = "read_script_queue_head";
pub const IMPORT_READ_COMPONENT: &str = "read_component";
/// `write_component(entity_id, comp_index, bytes_ptr, len) -> i32` sets the
/// calling mod's own component on a character. A `len` of 0 sets a
/// zero-size component, and a negative `len` removes the row. It returns 0,
/// or `SIM_ERR_NOT_FOUND` for an id that names no character.
pub const IMPORT_WRITE_COMPONENT: &str = "write_component";
pub const IMPORT_RNG_NEXT_U32: &str = "rng_next_u32";
pub const IMPORT_READ_MOD_SETTING: &str = "read_mod_setting";
/// `may_command(actor) -> i32`: 1 when the seat calling the current
/// `kjk_on_action` hook may command `actor`, 0 when it may not, and a
/// negative error code when unavailable.
pub const IMPORT_MAY_COMMAND: &str = "may_command";
pub const IMPORT_EMIT_SIM_CMD: &str = "emit_sim_cmd";

/// Explicit high deterministic fuel budget for one `kjk_combat_tick` call (ABI v7).
pub const COMBAT_TICK_FUEL: u64 = 4_000_000;
/// Maximum validated `SimCmd`s one mod may emit in a single hook invocation.
pub const MAX_SIM_CMDS_PER_TICK: usize = 128;
/// Deterministic fuel charged per lightweight `"kjk_sim"` query hostcall.
pub const FUEL_SIM_QUERY: u64 = 25;
/// Deterministic fuel charged per sheet / inventory `"kjk_sim"` query hostcall.
pub const FUEL_SIM_SHEET_QUERY: u64 = 100;
/// Deterministic fuel charged per LOS raycast `"kjk_sim"` hostcall.
pub const FUEL_SIM_LOS_QUERY: u64 = 75;
/// Deterministic fuel charged per `emit_sim_cmd` hostcall.
pub const FUEL_SIM_CMD: u64 = 50;

/// Negative status codes returned by `"kjk_sim"` hostcalls.
pub const SIM_ERR_UNAVAILABLE: i32 = -1;
pub const SIM_ERR_NOT_FOUND: i32 = -2;
pub const SIM_ERR_INVALID_PTR: i32 = -3;
pub const SIM_ERR_PERMISSION: i32 = -4;
pub const SIM_ERR_LIMIT: i32 = -5;
pub const SIM_ERR_INVALID_CMD: i32 = -6;
pub const SIM_ERR_PAUSED_FORBIDDEN: i32 = -7;

/// Pure import (available in both hot and cold hooks): read an immutable
/// custom record pack entry by 64-bit `TagId` + key string.
pub const IMPORT_RECORD_GET: &str = "record_get";
/// Cold-only host import: synchronous read-only cross-mod service RPC.
pub const IMPORT_SERVICE_CALL: &str = "service_call";
/// Cold-only host import: check whether a service interface is provided.
pub const IMPORT_SERVICE_HAS: &str = "service_has";
/// Cold-only host import: read a key from this mod's `ModKvStore`.
pub const IMPORT_KV_GET: &str = "kv_get";
/// Cold-only host import: write a key into this mod's `ModKvStore`.
pub const IMPORT_KV_SET: &str = "kv_set";
/// Cold-only host import: remove a key from this mod's `ModKvStore`.
pub const IMPORT_KV_REMOVE: &str = "kv_remove";
/// Cold-only host import: read an entity component row owned by this mod.
pub const IMPORT_COMP_GET: &str = "comp_get";
/// Cold-only host import: write an entity component row owned by this mod.
pub const IMPORT_COMP_SET: &str = "comp_set";
/// Cold-only host import: remove an entity component row owned by this mod.
pub const IMPORT_COMP_REMOVE: &str = "comp_remove";
/// Cold-only host import: emit an event onto `ModEventBus`.
pub const IMPORT_EVENT_EMIT: &str = "event_emit";
/// Cold-only host import: draw a deterministic `u32` from this mod's isolated RNG.
pub const IMPORT_RNG_U32: &str = "rng_u32";

/// Maximum synchronous RPC call nesting depth (`active_mods: [u32; 4]`).
pub const MAX_RPC_DEPTH: usize = 4;
/// Maximum fuel granted to one synchronous `kjk_service_call` invocation.
pub const RPC_CALL_FUEL_CAP: u64 = 250_000;
/// Minimum fuel reserved for the caller when invoking `service_call`.
pub const RPC_CALLER_FUEL_RESERVE: u64 = 2_000;
/// Maximum post-init memory image size (128 KiB) for a service RPC provider.
pub const MAX_PROVIDER_IMAGE_BYTES: usize = 131_072;
/// Maximum event dispatch waves per tick before deferring overflow to the next tick.
pub const MAX_EVENT_WAVES: usize = 4;
/// Maximum events processed in a single wave.
pub const MAX_EVENTS_PER_WAVE: usize = 256;

/// RPC status codes returned by `service_call` / `ServiceRespHeader::status`.
pub const RPC_OK: i32 = 0;
pub const RPC_ERR_UNKNOWN_SERVICE: i32 = -1;
pub const RPC_ERR_UNKNOWN_METHOD: i32 = -2;
pub const RPC_ERR_DEPTH_LIMIT: i32 = -3;
pub const RPC_ERR_CYCLE: i32 = -4;
pub const RPC_ERR_PROVIDER_FAULT: i32 = -5;
pub const RPC_ERR_INVALID_BUFFER: i32 = -6;
pub const RPC_ERR_READ_ONLY: i32 = -7;
pub const RPC_ERR_OUT_OF_FUEL: i32 = -8;

/// Maximum payload bytes for a single `ModNotice`.
pub const MAX_MOD_NOTICE_PAYLOAD: usize = 256;
/// Maximum notices a single mod may emit in one tick.
pub const MAX_MOD_NOTICES_PER_MOD_TICK: usize = 8;
/// Maximum total payload bytes a single mod may emit in one tick.
pub const MAX_MOD_NOTICE_BYTES_PER_MOD_TICK: usize = 512;
/// Maximum notices any single seat may receive across all mods in one tick.
pub const MAX_MOD_NOTICES_PER_SEAT_TICK: usize = 16;
/// Maximum total payload bytes any single seat may receive across all mods in one tick.
pub const MAX_MOD_NOTICE_BYTES_PER_SEAT_TICK: usize = 1024;
/// Seat sentinel in `ModNoticeHeader::seat` meaning broadcast to all seats.
pub const NOTICE_SEAT_BROADCAST: u8 = 0xFF;
/// 4-byte magic prefix (`"NOTC"`) marking an ABI v4 trailing notice block.
pub const NOTICE_TRAILER_MAGIC: u32 = 0x4E4F_5443;

/// Header for one trailing mod notice record in an ABI v4 hook output buffer,
/// followed by `align4(len)` payload bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModNoticeHeader {
    /// Target seat (`0..MAX_SEATS`), or `NOTICE_SEAT_BROADCAST` (`0xFF`) for all seats.
    pub seat: u8,
    pub pad0: u8,
    /// Mod-defined event tag.
    pub tag: u16,
    /// Payload byte length (`<= MAX_MOD_NOTICE_PAYLOAD`).
    pub len: u16,
    pub pad1: u16,
}

/// Writes an ABI v4 trailing notice block into `buf` (`magic`, `count`, then
/// `(ModNoticeHeader, payload, zero-pad)` entries). Returns bytes written.
pub fn write_notice_trailer(buf: &mut [u8], notices: &[(u8, u16, &[u8])]) -> usize {
    if notices.is_empty() || buf.len() < 8 {
        return 0;
    }
    let mut pos = 8usize;
    let mut count = 0u32;
    for &(seat, tag, payload) in notices {
        if payload.len() > MAX_MOD_NOTICE_PAYLOAD {
            continue;
        }
        let aligned = align4(payload.len());
        if pos + 8 + aligned > buf.len() {
            break;
        }
        buf[pos] = seat;
        buf[pos + 1] = 0;
        buf[pos + 2..pos + 4].copy_from_slice(&tag.to_le_bytes());
        buf[pos + 4..pos + 6].copy_from_slice(&(payload.len() as u16).to_le_bytes());
        buf[pos + 6..pos + 8].copy_from_slice(&0u16.to_le_bytes());
        pos += 8;
        buf[pos..pos + payload.len()].copy_from_slice(payload);
        for b in &mut buf[pos + payload.len()..pos + aligned] {
            *b = 0;
        }
        pos += aligned;
        count += 1;
    }
    if count == 0 {
        return 0;
    }
    buf[0..4].copy_from_slice(&NOTICE_TRAILER_MAGIC.to_le_bytes());
    buf[4..8].copy_from_slice(&count.to_le_bytes());
    pos
}

/// Parses an ABI v4 trailing notice block starting at `buf`, calling `visit`
/// with `(seat, tag, payload)` for each valid record. Does nothing if `buf`
/// does not begin with `NOTICE_TRAILER_MAGIC`.
pub fn parse_notice_trailer<'a>(buf: &'a [u8], mut visit: impl FnMut(u8, u16, &'a [u8])) {
    if buf.len() < 8 {
        return;
    }
    let magic = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if magic != NOTICE_TRAILER_MAGIC {
        return;
    }
    let count = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]) as usize;
    let mut pos = 8usize;
    for _ in 0..count.min(MAX_MOD_NOTICES_PER_MOD_TICK) {
        if pos + 8 > buf.len() {
            break;
        }
        let seat = buf[pos];
        let tag = u16::from_le_bytes([buf[pos + 2], buf[pos + 3]]);
        let len = usize::from(u16::from_le_bytes([buf[pos + 4], buf[pos + 5]]));
        pos += 8;
        if len > MAX_MOD_NOTICE_PAYLOAD || pos + len > buf.len() {
            break;
        }
        visit(seat, tag, &buf[pos..pos + len]);
        pos += align4(len);
    }
}

/// Incremental, zero-allocation ABI v4+ notice trailer builder over a caller's
/// output trailer slice. Writes `NOTICE_TRAILER_MAGIC` and the count header
/// automatically on `finish()` or `Drop` when at least one notice was pushed.
pub struct NoticeWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
    count: u32,
    committed: bool,
}

impl<'a> NoticeWriter<'a> {
    #[inline(always)]
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self {
            buf,
            pos: 8,
            count: 0,
            committed: false,
        }
    }

    /// Appends one discrete notice for `seat` (`NOTICE_SEAT_BROADCAST` for all peers).
    #[inline]
    pub fn push(&mut self, seat: u8, tag: u16, payload: &[u8]) -> bool {
        if payload.len() > MAX_MOD_NOTICE_PAYLOAD
            || self.count as usize >= MAX_MOD_NOTICES_PER_MOD_TICK
            || self.buf.len() < 8
        {
            return false;
        }
        let aligned = align4(payload.len());
        if self.pos + 8 + aligned > self.buf.len() {
            return false;
        }
        let p = self.pos;
        self.buf[p] = seat;
        self.buf[p + 1] = 0;
        self.buf[p + 2..p + 4].copy_from_slice(&tag.to_le_bytes());
        self.buf[p + 4..p + 6].copy_from_slice(&(payload.len() as u16).to_le_bytes());
        self.buf[p + 6..p + 8].copy_from_slice(&0u16.to_le_bytes());
        let data = p + 8;
        self.buf[data..data + payload.len()].copy_from_slice(payload);
        for b in &mut self.buf[data + payload.len()..data + aligned] {
            *b = 0;
        }
        self.pos = data + aligned;
        self.count += 1;
        true
    }

    /// Appends a broadcast notice (`NOTICE_SEAT_BROADCAST`).
    #[inline(always)]
    pub fn broadcast(&mut self, tag: u16, payload: &[u8]) -> bool {
        self.push(NOTICE_SEAT_BROADCAST, tag, payload)
    }

    /// Number of notices pushed so far.
    #[inline(always)]
    pub fn count(&self) -> u32 {
        self.count
    }

    #[inline]
    fn commit(&mut self) {
        if !self.committed && self.count > 0 && self.buf.len() >= 8 {
            self.buf[0..4].copy_from_slice(&NOTICE_TRAILER_MAGIC.to_le_bytes());
            self.buf[4..8].copy_from_slice(&self.count.to_le_bytes());
            self.committed = true;
        }
    }

    /// Finalizes the trailer header and returns total bytes written (`0` if empty).
    #[inline]
    pub fn finish(mut self) -> usize {
        if self.count == 0 {
            self.committed = true;
            return 0;
        }
        self.commit();
        self.pos
    }
}

impl Drop for NoticeWriter<'_> {
    #[inline]
    fn drop(&mut self) {
        self.commit();
    }
}

/// The exported memory.
pub const EXPORT_MEMORY: &str = "memory";

/// The function `kjk_abi_version() -> u32` that returns the `ABI_VERSION`
/// the module was built against.
pub const EXPORT_ABI_VERSION: &str = "kjk_abi_version";

/// The function `init_post_load()` that the host runs once after loading
/// the module, before it saves the module's image.
pub const EXPORT_INIT: &str = "init_post_load";

/// The function `io_buffer() -> *mut u8` that returns the address of the
/// module's I/O buffer. The address must be a multiple of 8, and the
/// buffer must have `IO_BYTES` bytes.
pub const EXPORT_IO: &str = "io_buffer";

/// The damage hook's function.
pub const EXPORT_DAMAGE: &str = "kjk_on_damage";

/// The status hook's function.
pub const EXPORT_STATUS: &str = "kjk_tick";

/// The power hook's function.
pub const EXPORT_POWER: &str = "kjk_apply";

/// The enemy tactic hook's function.
pub const EXPORT_TACTIC: &str = "kjk_score";

/// The lightsaber move hook's function.
pub const EXPORT_SABER_MOVE: &str = "kjk_eval_move";

/// The mod action hook's function.
pub const EXPORT_ACTION: &str = "kjk_on_action";

/// The component tick hook's function.
pub const EXPORT_COMPONENT_TICK: &str = "kjk_component_tick";

/// The predicted per-tick motion hook's function.
pub const EXPORT_MOVE_TICK: &str = "kjk_move_tick";

/// Authority-only save schema upgrade hook (`SaveUpgradeCtx` 48 B, ABI v6).
pub const EXPORT_SAVE_UPGRADE: &str = "kjk_on_save_upgrade";

/// Synchronous read-only cross-mod service RPC export (`ServiceCallCtx` 64 B, ABI v6).
pub const EXPORT_SERVICE_CALL: &str = "kjk_service_call";

/// Authority-only `ModEventBus` subscriber export (`EventCtx` 48 B, ABI v6).
pub const EXPORT_ON_EVENT: &str = "kjk_on_event";

/// Dedicated service RPC I/O buffer export returning `*mut u8` of `SERVICE_IO_BYTES` (8,320 B, ABI v6).
pub const EXPORT_SERVICE_IO: &str = "service_io_buffer";

/// Authority-only combat tick hook (`kjk_combat_tick(ctx_ptr, dt_ms) -> i32`, ABI v7).
/// Runs in `Stage::ModCombat` only for loaded mods that declare `[capabilities].sim_replace`
/// and whose `"combat.action"` stage is active in `ActiveSimModes`.
pub const EXPORT_COMBAT_TICK: &str = "kjk_combat_tick";

/// Authority-only mode switch hook (`kjk_on_mode_change(ctx_ptr, is_active) -> i32`, ABI v7).
/// Runs in `Stage::ModModeSwitch` only when the mod transitions active <-> inactive.
pub const EXPORT_ON_MODE_CHANGE: &str = "kjk_on_mode_change";

/// The size of a mod's I/O buffer in bytes. A call of the enemy tactic hook
/// takes 1,116 bytes, and a call of the status hook with
/// `MOST_STATUS_ENTRIES` entries takes 4,096 bytes.
pub const IO_BYTES: usize = 4096;

/// Size of the ABI v6 service RPC I/O buffer (`64 B ServiceCallCtx + 4,096 B
/// request payload + 64 B ServiceRespHeader + 4,096 B response payload`).
pub const SERVICE_IO_BYTES: usize = 8_320;
/// Maximum request or response payload bytes for one `kjk_service_call`.
pub const MAX_SERVICE_PAYLOAD_BYTES: usize = 4_096;

/// Input header for `kjk_on_save_upgrade` (48 bytes, 8-byte aligned, ABI v6).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SaveUpgradeCtx {
    pub from_schema: u32,
    pub to_schema: u32,
    pub world_seed: u64,
    pub entity_count: u32,
    pub flags: u32,
    pub reserved: [u64; 3],
}

/// Input header for `kjk_service_call` (64 bytes, 8-byte aligned, ABI v6).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ServiceCallCtx {
    pub caller_mod_index: u32,
    pub method_id: u32,
    pub req_len: u32,
    pub flags: u32,
    pub now_ms: u64,
    pub tick: u64,
    pub interface_hash: [u8; 8],
    pub reserved: [u64; 3],
}

/// Output header for `kjk_service_call` (64 bytes, 8-byte aligned, ABI v6).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ServiceRespHeader {
    pub status: i32,
    pub resp_len: u32,
    pub reserved: [u64; 7],
}

/// `EventCtx::flags` bit indicating that `reserved[0..2]` carries packed
/// Seam 6 `(cell, actors[0], actors[1])` values (`PR 4.0b` / `M3`).
///
/// Without this flag, `reserved` is zeroed by legacy callers, so `cell = 0` or
/// `actor = 0` is never confused with an unset field.
pub const EVENT_CTX_HAS_CELL_ACTORS: u16 = 1 << 0;

/// Input header for `kjk_on_event` (48 bytes, 8-byte aligned, ABI v6).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EventCtx {
    pub now_ms: u64,
    pub tick: u64,
    pub emitter_mod_index: u32,
    pub sequence: u32,
    pub topic_len: u16,
    pub payload_len: u16,
    pub wave: u16,
    pub flags: u16,
    pub reserved: [u64; 2],
}

impl EventCtx {
    /// Packs Seam 6 `(cell, actors)` into `reserved[0..2]` and sets
    /// [`EVENT_CTX_HAS_CELL_ACTORS`]. Pass [`crate::NO_ID`] (`u32::MAX`) for
    /// absent actor slots.
    pub const fn with_cell_actors(mut self, cell: u32, actors: [u32; 2]) -> Self {
        self.flags |= EVENT_CTX_HAS_CELL_ACTORS;
        self.reserved[0] = (cell as u64) | ((actors[0] as u64) << 32);
        self.reserved[1] = actors[1] as u64;
        self
    }

    /// Unpacks the Seam 6 originating `cell` id if [`EVENT_CTX_HAS_CELL_ACTORS`] is set.
    pub const fn cell(&self) -> Option<u32> {
        if self.flags & EVENT_CTX_HAS_CELL_ACTORS == 0 {
            None
        } else {
            Some(self.reserved[0] as u32)
        }
    }

    /// Unpacks the Seam 6 `actors` pair (`[Option<u32>; 2]`, mapping `NO_ID` to `None`)
    /// if [`EVENT_CTX_HAS_CELL_ACTORS`] is set.
    pub const fn actors(&self) -> Option<[Option<u32>; 2]> {
        if self.flags & EVENT_CTX_HAS_CELL_ACTORS == 0 {
            None
        } else {
            let a0 = (self.reserved[0] >> 32) as u32;
            let a1 = self.reserved[1] as u32;
            Some([
                if a0 == crate::NO_ID { None } else { Some(a0) },
                if a1 == crate::NO_ID { None } else { Some(a1) },
            ])
        }
    }
}

const _: () = {
    assert!(core::mem::size_of::<SaveUpgradeCtx>() == 48);
    assert!(core::mem::size_of::<ServiceCallCtx>() == 64);
    assert!(core::mem::size_of::<ServiceRespHeader>() == 64);
    assert!(core::mem::size_of::<EventCtx>() == 48);
    assert!(
        core::mem::size_of::<ServiceCallCtx>()
            + MAX_SERVICE_PAYLOAD_BYTES
            + core::mem::size_of::<ServiceRespHeader>()
            + MAX_SERVICE_PAYLOAD_BYTES
            == SERVICE_IO_BYTES
    );
};

/// The input of one call of the status hook `kjk_tick`. The step is `dt_ms`
/// long and ends at `now_ms`. `count` is the number of entries in the
/// call's output, at most `MOST_STATUS_ENTRIES`.
///
/// The layout is 16 bytes with an alignment of 8: `now_ms` at byte 0,
/// `dt_ms` at byte 8 and `count` at byte 12.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusStep {
    pub now_ms: u64,
    pub dt_ms: u32,
    pub count: u32,
}

/// The input of one call of the component tick hook `kjk_component_tick`.
/// The step is `dt_ms` long and ends at `now_ms`. `comp_index` is the 0-based
/// index of the component among the mod's declared components. `count` is the
/// number of rows in this batch, and `stride` is the padded row size (multiple
/// of 4 bytes) of each row slot in the output buffer.
///
/// The layout is 24 bytes with an alignment of 8: `now_ms` at byte 0,
/// `dt_ms` at byte 8, `comp_index` at byte 12, `count` at byte 14, `stride`
/// at byte 16, `reserved` at byte 18, `pad` at byte 20.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ComponentStep {
    pub now_ms: u64,
    pub dt_ms: u32,
    pub comp_index: u16,
    pub count: u16,
    pub stride: u16,
    pub reserved: u16,
    pub pad: u32,
}

/// Header preceding each component row in a `kjk_component_tick` output batch.
/// Immediately followed by `step.stride` bytes of row data (the first `len`
/// bytes are meaningful). Setting `flags |= COMP_FLAG_REMOVE` deletes the row.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ComponentRowHeader {
    pub entity: u32,
    pub len: u16,
    pub flags: u16,
}

/// Flag bit in `ComponentRowHeader::flags` asking the host to delete this row.
pub const COMP_FLAG_REMOVE: u16 = 1;

/// Rounds `n` up to a multiple of 4 bytes.
#[inline]
pub const fn align4(n: usize) -> usize {
    n.div_ceil(4) * 4
}

/// Bytes reserved at the end of a `kjk_component_tick` output buffer so an ABI v4
/// guest can append a full per-mod-tick notice trailer even on a full batch.
/// Eight bytes for the trailer header, 64 bytes for up to 8 notice headers, and
/// 512 bytes for payloads total 584 bytes, rounded up to 640 bytes.
pub const NOTICE_TRAILER_RESERVE: usize = 640;

/// Maximum number of rows that fit in one `kjk_component_tick` call for a
/// component with padded `stride` bytes per row, leaving `NOTICE_TRAILER_RESERVE`
/// bytes for trailing ABI v4 notices.
#[inline]
pub const fn most_component_rows(stride: usize) -> usize {
    let per_row = size_of::<ComponentRowHeader>() + stride + size_of::<StatDelta>();
    let avail = IO_BYTES - output_offset(size_of::<ComponentStep>()) - NOTICE_TRAILER_RESERVE;
    match avail.checked_div(per_row) {
        Some(n) => n,
        None => 0,
    }
}

/// Byte offset of the `StatDelta` array inside a `kjk_component_tick` output
/// buffer of `count` rows with padded `stride`.
#[inline]
pub const fn component_deltas_offset(count: usize, stride: usize) -> usize {
    count * (size_of::<ComponentRowHeader>() + stride)
}

/// The most entries one call of the status hook covers: 85. The call's
/// input and output then fit the I/O buffer. The host splits a step with
/// more entries into calls of at most this many, in order, with the same
/// `now_ms` and `dt_ms`.
pub const MOST_STATUS_ENTRIES: usize =
    (IO_BYTES - size_of::<StatusStep>()) / (size_of::<StatusEntry>() + size_of::<StatDelta>());

/// The values of one call of the status hook, as `status_call` reads them.
/// `entries[i]` is one running lasting effect and `out[i]` is what the hook
/// adds to its bearer. The hook may change the slot of each entry and must
/// leave `bearer` and `reserved` alone. The host ignores what the hook
/// writes there.
pub struct StatusCall<'a> {
    pub now_ms: u64,
    pub dt_ms: u32,
    pub entries: &'a mut [StatusEntry],
    pub out: &'a mut [StatDelta],
}

/// The values of a call of `kjk_tick`, from the hook function's `input`
/// and `output` arguments. A count above `MOST_STATUS_ENTRIES` is read as
/// `MOST_STATUS_ENTRIES`.
///
/// # Safety
/// `input` and `output` must be the addresses the host passed to
/// `kjk_tick`, and nothing else may refer to the output while the result
/// lives.
pub unsafe fn status_call<'a>(input: *const u8, output: *mut u8) -> StatusCall<'a> {
    // SAFETY: the host writes a `StatusStep` at `input`, aligned to 8.
    let step = unsafe { input.cast::<StatusStep>().read() };
    let count = (step.count as usize).min(MOST_STATUS_ENTRIES);
    let deltas = count * size_of::<StatusEntry>();
    // SAFETY: the host writes `count` entries at `output`, aligned to 8, and
    // `count` deltas right after them.
    let (entries, out) = unsafe {
        (
            core::slice::from_raw_parts_mut(output.cast::<StatusEntry>(), count),
            core::slice::from_raw_parts_mut(output.add(deltas).cast::<StatDelta>(), count),
        )
    };
    StatusCall {
        now_ms: step.now_ms,
        dt_ms: step.dt_ms,
        entries,
        out,
    }
}

/// The offset of a hook's output from the start of its input, for an
/// input of `input_len` bytes.
pub const fn output_offset(input_len: usize) -> usize {
    input_len.div_ceil(8) * 8
}

/// The most numbers the host passes to `init_post_load`.
///
/// Before the host runs `init_post_load`, it writes the mod's init numbers
/// at the start of the I/O buffer. The first 4 bytes are the count as a
/// little-endian `u32`, and the next 4 bytes are 0. Each number follows as
/// a little-endian `f64`, at offset `INIT_NUMBERS_AT + 8 * index`. The
/// numbers are the mod's rule numbers that `mod.toml` lists in
/// `[wasm].rules`, in that order, followed by the row numbers of the labels
/// it lists in `[wasm].rows`, in that order. A rule that the rule book does
/// not have is written as NaN, and so is a label that no row has.
///
/// The buffer is overwritten by the first hook call, so a mod copies the
/// numbers it needs into its own statics in `init_post_load`. The host
/// saves the module's image after `init_post_load`, so the statics keep
/// these values in every call.
pub const MOST_INIT_NUMBERS: usize = 64;

/// The offset in the I/O buffer of the first init number.
pub const INIT_NUMBERS_AT: usize = 8;

/// The init numbers in `buffer`, the start of a module's I/O buffer as the
/// host leaves it before `init_post_load`: the count, then each number.
/// A count above `MOST_INIT_NUMBERS` reads as `MOST_INIT_NUMBERS`.
pub fn init_numbers(buffer: &[u8; IO_BYTES]) -> impl Iterator<Item = f64> + '_ {
    let mut count = [0; 4];
    count.copy_from_slice(&buffer[..4]);
    let count = (u32::from_le_bytes(count) as usize).min(MOST_INIT_NUMBERS);
    (0..count).map(|index| {
        let at = INIT_NUMBERS_AT + 8 * index;
        let mut number = [0; 8];
        number.copy_from_slice(&buffer[at..at + 8]);
        f64::from_le_bytes(number)
    })
}

/// Writes `numbers` as the init numbers at the start of `buffer`, as the
/// host does before `init_post_load`. Numbers past `MOST_INIT_NUMBERS` are
/// left out.
pub fn put_init_numbers(buffer: &mut [u8], numbers: &[f64]) {
    let numbers = &numbers[..numbers.len().min(MOST_INIT_NUMBERS)];
    buffer[..4].copy_from_slice(&(numbers.len() as u32).to_le_bytes());
    buffer[4..INIT_NUMBERS_AT].fill(0);
    for (index, number) in numbers.iter().enumerate() {
        let at = INIT_NUMBERS_AT + 8 * index;
        buffer[at..at + 8].copy_from_slice(&number.to_le_bytes());
    }
}

/// The trig functions that the host provides, for a mod to call.
#[cfg(target_arch = "wasm32")]
pub mod host {
    #[link(wasm_import_module = "kjk")]
    unsafe extern "C" {
        #[link_name = "sin_cos_deg"]
        fn import_sin_cos_deg(degrees: f32) -> u64;
        #[link_name = "sin_cos"]
        fn import_sin_cos(radians: f32) -> u64;
        #[link_name = "atan2_deg"]
        fn import_atan2_deg(y: f32, x: f32) -> f32;
    }

    fn unpack(both: u64) -> (f32, f32) {
        (
            f32::from_bits(both as u32),
            f32::from_bits((both >> 32) as u32),
        )
    }

    /// The sine and cosine of `degrees`.
    pub fn sin_cos_deg(degrees: f32) -> (f32, f32) {
        // SAFETY: the host defines the import with this signature.
        unpack(unsafe { import_sin_cos_deg(degrees) })
    }

    /// The sine and cosine of `radians`.
    pub fn sin_cos(radians: f32) -> (f32, f32) {
        // SAFETY: the host defines the import with this signature.
        unpack(unsafe { import_sin_cos(radians) })
    }

    /// The angle of the vector (`x`, `y`) in degrees.
    pub fn atan2_deg(y: f32, x: f32) -> f32 {
        // SAFETY: the host defines the import with this signature.
        unsafe { import_atan2_deg(y, x) }
    }
}

/// Defines a mod's I/O buffer of `IO_BYTES` bytes, aligned to 8, and exports
/// the function `io_buffer` that returns its address. A mod's module calls
/// it once at its top level.
#[macro_export]
macro_rules! export_io_buffer {
    () => {
        #[repr(C, align(8))]
        struct KjkIoBuffer([u8; $crate::wasm::IO_BYTES]);

        static mut KJK_IO_BUFFER: KjkIoBuffer = KjkIoBuffer([0; $crate::wasm::IO_BYTES]);

        #[unsafe(no_mangle)]
        pub extern "C" fn io_buffer() -> *mut u8 {
            (&raw mut KJK_IO_BUFFER).cast()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn kjk_abi_version() -> u32 {
            $crate::wasm::ABI_VERSION
        }

        /// The init numbers the host wrote into the I/O buffer before
        /// `init_post_load` (`mod_abi::wasm::init_numbers`). They are there
        /// only while `init_post_load` runs.
        #[allow(dead_code)]
        fn kjk_init_numbers() -> impl Iterator<Item = f64> {
            // SAFETY: the guest runs on one thread, and the host does not
            // touch the buffer while the guest runs.
            $crate::wasm::init_numbers(unsafe { &(*(&raw const KJK_IO_BUFFER)).0 })
        }
    };
}
