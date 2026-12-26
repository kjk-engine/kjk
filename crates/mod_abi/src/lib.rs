//! The flat values that a mod's hooks receive and fill in, and the names
//! and sizes of the WASM mod interface (`docs/SIM.md`, section "Hooks", and
//! `docs/WASM.md`).
//!
//! Every value a hook receives or fills in is a `#[repr(C)]` struct of plain
//! numbers and fixed arrays, or a slice of such structs. None of them refers
//! to an ECS type, a `String` or a `Vec`. The mod host can therefore copy
//! them into a WASM module's memory and back without knowing `sim`. The
//! fields are integers and floats of fixed size, so a struct has the same
//! size and field offsets on `wasm32` as on a 64-bit host. The approved
//! test `phase2a3_mod_abi_layout` pins them.
//!
//! The values a hook fills in hold their kinds as plain integers, not as
//! enums. A hook in another language can write any byte there, and the host
//! reads each one with a function that refuses an unknown number.
//!
//! The crate has no dependencies and builds without `std`, so a WASM mod
//! depends on it and on nothing else of kjk. The hook traits and the hook
//! list are in `sim_core::hooks`, which re-exports everything here.

#![no_std]

pub mod campaign;
pub mod faction;
pub mod interact;
pub mod interop;
pub mod pilots;
pub mod providers;
pub mod screens;
pub mod sim_v7;
pub mod space;
pub mod vehicle;
pub mod view;
pub mod view_vehicle;
pub mod wasm;

pub use sim_v7::*;

/// The ID that stands for "no character" in a hook's value.
pub const NO_ID: u32 = u32::MAX;

/// The damage type that stands for "untyped" in a hook's value.
pub const UNTYPED: u8 = u8::MAX;

/// The largest factor a damage hook may scale a hit's damage by, in
/// thousandths. A factor of 4000 is 4 times the damage.
pub const MOST_SCALE_PERMILLE: u32 = 4000;

/// The most vitality or Force points that the status hooks together may add
/// to or take from one character in one step, in hundredths of a point.
pub const MOST_STAT_DELTA: i32 = 10_000;

/// The most targets a cast names to a power hook. A cast that caught more
/// names only the first ones, in the order the power caught them.
pub const MOST_CAST_TARGETS: usize = 16;

/// The most commands one power hook may give for one cast.
pub const MOST_EFFECT_CMDS: usize = 8;

/// The most characters an enemy tactic hook sees. A chooser that sees more
/// lists only the nearest ones.
pub const MOST_AI_SEEN: usize = 16;

/// The most power rows of running lasting effects that an enemy tactic hook
/// sees on one character. Each row counts once, however many lasting
/// effects it applied. A character with more rows lists only the first
/// ones, in slot order.
pub const MOST_AI_SPELLS: usize = 8;

/// The most bids one enemy tactic hook may make for one choice.
pub const MOST_TACTIC_BIDS: usize = 8;

/// The least factor a lightsaber move hook may set, in thousandths. A
/// factor of 500 is half the base style's number.
pub const LEAST_MOVE_PERMILLE: u32 = 500;

/// The largest factor a lightsaber move hook may set, in thousandths. A
/// factor of 2000 is twice the base style's number.
pub const MOST_MOVE_PERMILLE: u32 = 2000;

/// The highest score a bid may have, in thousandths. The engine's own
/// choices score from 0 to 1000 on the same scale. A higher score is
/// lowered to this one after each hook has run.
pub const MOST_BID_PERMILLE: u32 = 1000;

/// How long before its end a lasting effect of a power may be renewed by a
/// bid, in milliseconds. The engine's own choices never cast a power that
/// only its script casts while a lasting effect of that power runs on the
/// target. A bid may cast it again once every lasting effect of that power
/// on the target ends within this time.
pub const RENEW_WITHIN_MS: u64 = 1000;

/// The bits of `AiSeen::statuses`: the engine's own effects that run on a
/// character. Valor, Energy Resistance, Slow (or Affliction or Plague),
/// a stun, a knock-down, Burst of Speed, Force Armor (Protect) and
/// Force Absorb.
pub mod status {
    pub const VALOR: u16 = 1 << 0;
    pub const RESIST: u16 = 1 << 1;
    pub const SLOWED: u16 = 1 << 2;
    pub const STUNNED: u16 = 1 << 3;
    pub const FLOORED: u16 = 1 << 4;
    pub const SPEED: u16 = 1 << 5;
    pub const PROTECT: u16 = 1 << 6;
    pub const ABSORB: u16 = 1 << 7;
}

/// What dealt a hit.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// A weapon's attack: a blade's, a gun's, fists' or a beast's claws.
    Weapon = 0,
    /// A Force power's hit that the power's own code deals.
    Power = 1,
    /// A script's damage effect.
    Script = 2,
    /// A grenade's blast.
    Blast = 3,
    /// A script's death effect.
    Death = 4,
}

/// What the attacker struck with.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryKind {
    /// No weapon: a power, a script or a blast.
    None = 0,
    Unarmed = 1,
    Baton = 2,
    /// A sword, a vibroblade or a staff.
    Melee = 3,
    Lightsaber = 4,
    Blaster = 5,
}

/// One lasting effect on a character, as a hook sees it. `modifies` is the
/// sim's number for what the effect changes, `spell` the power's row
/// (`u16::MAX` for none), `by` the ID of the character who applied it, and
/// `until` the moment it ends (sim milliseconds).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LastingView {
    pub until: u64,
    pub by: u32,
    pub id: u32,
    pub third: u32,
    pub spell: u16,
    pub amount: i16,
    pub modifies: u8,
    pub of: u8,
}

/// Maximum byte size of a fixed-size mod component (`[components.<id>]`, `size = N`).
pub const MAX_FIXED_COMPONENT_BYTES: usize = 64;

/// Maximum byte size of a variable-size mod component (`[components.<id>]`, `max = N`).
pub const MAX_VAR_COMPONENT_BYTES: usize = 512;

/// Operation tag in `CompWriteHeader::op`: set or overwrite the target's row.
pub const COMP_WRITE_SET: u8 = 1;

/// Operation tag in `CompWriteHeader::op`: remove the target's row.
pub const COMP_WRITE_REMOVE: u8 = 2;

/// A hit whose damage a damage hook may change. `damage` is the damage
/// after every first-party multiplier, in hundredths of a point.
/// `damage_type` is the damage type's row, or `UNTYPED`. `attacker` is
/// `NO_ID` when nobody dealt the hit. `spell` is the `spells.2da` row when
/// the hit came from a spell/script cast, or 0 otherwise.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageCtx {
    pub now_ms: u64,
    pub attacker: u32,
    pub target: u32,
    pub damage: i32,
    pub spell: u16,
    pub source: SourceKind,
    pub delivery: DeliveryKind,
    pub damage_type: u8,
    pub lasting_count: u8,
    pub comp_count: u8,
    pub reserved: u8,
    pub pad: u32,
}

/// Header of one read-only component row appended to a hook's input buffer
/// (after `LastingView`s in `kjk_on_damage`, or after `MoveActor` in
/// `kjk_eval_move`). Followed immediately by `len` payload bytes, padded to
/// 4-byte alignment.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CompHeader {
    pub entity: u32,
    pub comp_index: u16,
    pub len: u16,
}

/// Header of one component write entry appended after `DamageMod` in the
/// `kjk_on_damage` output buffer (preceded by a `u32` write count at
/// `output + size_of::<DamageMod>()`). Followed by `len` payload bytes,
/// padded to 4-byte alignment.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CompWriteHeader {
    pub comp_index: u16,
    pub len: u16,
    pub op: u8,
    pub pad: [u8; 3],
}

/// Finds a read-only component row for `(entity, comp_index)` inside a flat
/// sequence of `CompHeader` + aligned payload entries starting at `offset` in
/// `buf[..total_len]`.
///
/// # Safety
/// `buf` must point to at least `total_len` readable bytes aligned to at least 4.
pub unsafe fn find_comp<'a>(
    buf: *const u8,
    offset: usize,
    total_len: usize,
    entity: u32,
    comp_index: u16,
) -> Option<&'a [u8]> {
    let mut pos = offset;
    let hdr_size = core::mem::size_of::<CompHeader>();
    while pos + hdr_size <= total_len {
        // SAFETY: caller guarantees `buf[..total_len]` is valid and 4-byte aligned.
        let hdr = unsafe { buf.add(pos).cast::<CompHeader>().read_unaligned() };
        pos += hdr_size;
        let len = usize::from(hdr.len);
        if pos + len > total_len {
            return None;
        }
        if hdr.entity == entity && hdr.comp_index == comp_index {
            // SAFETY: slice lies within `buf[..total_len]`.
            return Some(unsafe { core::slice::from_raw_parts(buf.add(pos), len) });
        }
        pos += wasm::align4(len);
    }
    None
}

/// Finds a read-only component row for `(entity, comp_index)` in a
/// `kjk_on_damage` input buffer.
///
/// # Safety
/// `input` must be the pointer and `input_len` the length passed by the host to `kjk_on_damage`.
pub unsafe fn damage_comp<'a>(
    input: *const u8,
    input_len: u32,
    ctx: &DamageCtx,
    entity: u32,
    comp_index: u16,
) -> Option<&'a [u8]> {
    let offset = core::mem::size_of::<DamageCtx>()
        + usize::from(ctx.lasting_count) * core::mem::size_of::<LastingView>();
    unsafe { find_comp(input, offset, input_len as usize, entity, comp_index) }
}

/// Appends a component write (`COMP_WRITE_SET` or `COMP_WRITE_REMOVE`) to an
/// output trailer starting at `count_off` (e.g. `size_of::<DamageMod>()`,
/// `size_of::<EffectCmds>()`, or `size_of::<MotionOut>()`). Returns `Some(end)`
/// with the byte offset immediately after the appended write on success, or
/// `None` if it did not fit within `output_len`.
///
/// # Safety
/// `output` must point to at least `output_len` writable bytes.
pub unsafe fn push_comp_write_at_end(
    output: *mut u8,
    output_len: u32,
    count_off: usize,
    comp_index: u16,
    op: u8,
    bytes: &[u8],
) -> Option<usize> {
    let cap = output_len as usize;
    if count_off + 4 > cap {
        return None;
    }
    // SAFETY: `count_off + 4 <= cap`.
    let count = unsafe { output.add(count_off).cast::<u32>().read_unaligned() };
    let mut pos = count_off + 4;
    let hdr_size = core::mem::size_of::<CompWriteHeader>();
    for _ in 0..count {
        if pos + hdr_size > cap {
            return None;
        }
        let hdr = unsafe { output.add(pos).cast::<CompWriteHeader>().read_unaligned() };
        pos += hdr_size + wasm::align4(usize::from(hdr.len));
    }
    let payload_len = if op == COMP_WRITE_REMOVE {
        0
    } else {
        bytes.len()
    };
    let padded = wasm::align4(payload_len);
    if pos + hdr_size + padded > cap {
        return None;
    }
    let hdr = CompWriteHeader {
        comp_index,
        len: payload_len as u16,
        op,
        pad: [0; 3],
    };
    // SAFETY: bounds verified above.
    unsafe {
        output
            .add(pos)
            .cast::<CompWriteHeader>()
            .write_unaligned(hdr);
        pos += hdr_size;
        if payload_len > 0 {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), output.add(pos), payload_len);
        }
        for i in payload_len..padded {
            *output.add(pos + i) = 0;
        }
        output
            .add(count_off)
            .cast::<u32>()
            .write_unaligned(count + 1);
    }
    Some(pos + padded)
}

/// Appends a component write (`COMP_WRITE_SET` or `COMP_WRITE_REMOVE`) to an
/// output trailer starting at `count_off` (e.g. `size_of::<DamageMod>()`,
/// `size_of::<EffectCmds>()`, or `size_of::<MotionOut>()`). Returns `true` if
/// the write fit within `output_len`.
///
/// # Safety
/// `output` must point to at least `output_len` writable bytes.
pub unsafe fn push_comp_write_at(
    output: *mut u8,
    output_len: u32,
    count_off: usize,
    comp_index: u16,
    op: u8,
    bytes: &[u8],
) -> bool {
    unsafe {
        push_comp_write_at_end(output, output_len, count_off, comp_index, op, bytes).is_some()
    }
}

/// Appends a target component write (`COMP_WRITE_SET` or `COMP_WRITE_REMOVE`)
/// to the `kjk_on_damage` output trailer (after `DamageMod`). Returns `true`
/// if the write fit within `output_len`.
///
/// # Safety
/// `output` must be the pointer and `output_len` the capacity passed by the
/// host to `kjk_on_damage`.
pub unsafe fn push_damage_comp_write(
    output: *mut u8,
    output_len: u32,
    comp_index: u16,
    op: u8,
    bytes: &[u8],
) -> bool {
    unsafe {
        push_comp_write_at(
            output,
            output_len,
            core::mem::size_of::<DamageMod>(),
            comp_index,
            op,
            bytes,
        )
    }
}

/// Appends an actor component write (`COMP_WRITE_SET` or `COMP_WRITE_REMOVE`)
/// to the `kjk_move_tick` output trailer (at `MotionOut::writes_offset`,
/// falling back to `size_of::<MotionOut>()`), returning the byte offset
/// immediately after the appended write so a trailing notice block can be
/// placed without manual size arithmetic.
///
/// # Safety
/// `output` must be the pointer and `output_len` the capacity passed by the
/// host to `kjk_move_tick`.
pub unsafe fn push_motion_comp_write_end(
    output: *mut u8,
    output_len: u32,
    comp_index: u16,
    op: u8,
    bytes: &[u8],
) -> Option<usize> {
    let cap = output_len as usize;
    let count_off = if cap >= 4 {
        let off = usize::from(unsafe { output.add(2).cast::<u16>().read_unaligned() });
        if off >= core::mem::size_of::<MotionOut>() && off.is_multiple_of(4) {
            off
        } else {
            core::mem::size_of::<MotionOut>()
        }
    } else {
        core::mem::size_of::<MotionOut>()
    };
    unsafe { push_comp_write_at_end(output, output_len, count_off, comp_index, op, bytes) }
}

/// Appends an actor component write (`COMP_WRITE_SET` or `COMP_WRITE_REMOVE`)
/// to the `kjk_move_tick` output trailer (after `MotionOut`).
///
/// # Safety
/// `output` must be the pointer and `output_len` the capacity passed by the
/// host to `kjk_move_tick`.
pub unsafe fn push_motion_comp_write(
    output: *mut u8,
    output_len: u32,
    comp_index: u16,
    op: u8,
    bytes: &[u8],
) -> bool {
    unsafe { push_motion_comp_write_end(output, output_len, comp_index, op, bytes).is_some() }
}

/// Appends an actor component write (`COMP_WRITE_SET` or `COMP_WRITE_REMOVE`)
/// to the `kjk_on_action` output trailer (after `EffectCmds`).
///
/// # Safety
/// `output` must be the pointer and `output_len` the capacity passed by the
/// host to `kjk_on_action`.
pub unsafe fn push_action_comp_write(
    output: *mut u8,
    output_len: u32,
    comp_index: u16,
    op: u8,
    bytes: &[u8],
) -> bool {
    unsafe {
        push_comp_write_at(
            output,
            output_len,
            core::mem::size_of::<EffectCmds>(),
            comp_index,
            op,
            bytes,
        )
    }
}

/// Reads a little-endian `u16` at `offset` from a fixed component row slice.
#[inline]
pub fn read_u16_le(row: &[u8], offset: usize) -> Option<u16> {
    let slice = row.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

/// Writes a little-endian `u16` at `offset` into a fixed component row slice.
#[inline]
pub fn write_u16_le(row: &mut [u8], offset: usize, val: u16) -> bool {
    let Some(dst) = row.get_mut(offset..offset + 2) else {
        return false;
    };
    dst.copy_from_slice(&val.to_le_bytes());
    true
}

/// Reads a little-endian `i16` at `offset` from a fixed component row slice.
#[inline]
pub fn read_i16_le(row: &[u8], offset: usize) -> Option<i16> {
    read_u16_le(row, offset).map(|v| v as i16)
}

/// Writes a little-endian `i16` at `offset` into a fixed component row slice.
#[inline]
pub fn write_i16_le(row: &mut [u8], offset: usize, val: i16) -> bool {
    write_u16_le(row, offset, val as u16)
}

/// Reads a little-endian `u32` at `offset` from a fixed component row slice.
#[inline]
pub fn read_u32_le(row: &[u8], offset: usize) -> Option<u32> {
    let slice = row.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Writes a little-endian `u32` at `offset` into a fixed component row slice.
#[inline]
pub fn write_u32_le(row: &mut [u8], offset: usize, val: u32) -> bool {
    let Some(dst) = row.get_mut(offset..offset + 4) else {
        return false;
    };
    dst.copy_from_slice(&val.to_le_bytes());
    true
}

/// Reads a little-endian `f32` at `offset` from a fixed component row slice.
#[inline]
pub fn read_f32_le(row: &[u8], offset: usize) -> Option<f32> {
    read_u32_le(row, offset).map(f32::from_bits)
}

/// Writes a little-endian `f32` at `offset` into a fixed component row slice.
#[inline]
pub fn write_f32_le(row: &mut [u8], offset: usize, val: f32) -> bool {
    write_u32_le(row, offset, val.to_bits())
}

/// Reads a little-endian `i32` at `offset` from a fixed component row slice.
#[inline]
pub fn read_i32_le(row: &[u8], offset: usize) -> Option<i32> {
    read_u32_le(row, offset).map(|v| v as i32)
}

/// Writes a little-endian `i32` at `offset` into a fixed component row slice.
#[inline]
pub fn write_i32_le(row: &mut [u8], offset: usize, val: i32) -> bool {
    write_u32_le(row, offset, val as u32)
}

/// Reads a little-endian `u64` at `offset` from a fixed component row slice.
#[inline]
pub fn read_u64_le(row: &[u8], offset: usize) -> Option<u64> {
    let slice = row.get(offset..offset + 8)?;
    Some(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

/// Writes a little-endian `u64` at `offset` into a fixed component row slice.
#[inline]
pub fn write_u64_le(row: &mut [u8], offset: usize, val: u64) -> bool {
    let Some(dst) = row.get_mut(offset..offset + 8) else {
        return false;
    };
    dst.copy_from_slice(&val.to_le_bytes());
    true
}

/// A lasting effect a hook asks to put on a character. It is put on only
/// when `wanted` is 1. It lasts `duration_ms` and carries the power's row
/// `spell`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusRequest {
    pub duration_ms: u32,
    pub spell: u16,
    pub amount: i16,
    pub modifies: u8,
    pub of: u8,
    pub wanted: u8,
}

/// What the damage hooks of one hit change. All hooks of the hit fill in the
/// same value, one after the other. `scale_permille` starts at 1000, which
/// leaves the damage as it is. After each hook the host lowers it to
/// `MOST_SCALE_PERMILLE` if it is higher, so the next hook starts from a
/// factor of at most 4 times. A later hook's status request replaces an
/// earlier hook's.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageMod {
    pub scale_permille: u32,
    pub status: StatusRequest,
}

impl Default for DamageMod {
    #[inline]
    fn default() -> Self {
        DamageMod {
            scale_permille: 1000,
            status: StatusRequest::default(),
        }
    }
}

impl DamageMod {
    /// Multiplies the damage by `percent` percent. A hook that adds 10%
    /// calls it with 110.
    #[inline]
    pub fn scale_percent(&mut self, percent: u32) {
        self.scale_permille = self.scale_permille.saturating_mul(percent) / 100;
    }

    /// Asks for `status` to be put on the target.
    #[inline]
    pub fn request(&mut self, status: StatusRequest) {
        self.status = StatusRequest {
            wanted: 1,
            ..status
        };
    }

    /// The same value with its factor lowered to `MOST_SCALE_PERMILLE` if it
    /// is higher. The host calls it after each hook.
    #[inline]
    pub fn bounded(self) -> DamageMod {
        DamageMod {
            scale_permille: self.scale_permille.min(MOST_SCALE_PERMILLE),
            ..self
        }
    }

    /// `damage` (hundredths) scaled by the factor, held between 0 and
    /// `MOST_SCALE_PERMILLE`.
    #[inline]
    pub fn scaled(&self, damage: i32) -> i32 {
        let scale = i64::from(self.scale_permille.min(MOST_SCALE_PERMILLE));
        i32::try_from(i64::from(damage) * scale / 1000).unwrap_or(i32::MAX)
    }

    /// The status the hooks asked for, if any.
    #[inline]
    pub fn status(&self) -> Option<StatusRequest> {
        (self.status.wanted == 1).then_some(self.status)
    }
}

/// What a status hook adds to the bearer of one lasting effect in one step,
/// in hundredths of a point. The host adds up what every hook wrote for
/// every lasting effect of one bearer. It holds that sum between
/// `-MOST_STAT_DELTA` and `MOST_STAT_DELTA`. It never takes the bearer below
/// 1 vitality point or 0 Force points, and never raises either past the
/// bearer's most at that moment.
///
/// The layout is 8 bytes: `vitality` at byte 0 and `force_points` at byte 4.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatDelta {
    pub vitality: i32,
    pub force_points: i32,
}

impl StatDelta {
    /// The change held within `MOST_STAT_DELTA` each way.
    #[inline]
    pub fn bounded(self) -> StatDelta {
        let within = |points: i32| points.clamp(-MOST_STAT_DELTA, MOST_STAT_DELTA);
        StatDelta {
            vitality: within(self.vitality),
            force_points: within(self.force_points),
        }
    }

    /// The two changes added together, each saturating at the ends of
    /// `i32`.
    #[inline]
    pub fn plus(self, other: StatDelta) -> StatDelta {
        StatDelta {
            vitality: self.vitality.saturating_add(other.vitality),
            force_points: self.force_points.saturating_add(other.force_points),
        }
    }
}

/// One lasting effect running on one character, as a status hook sees it
/// in a step. `bearer` is the ID of the character it runs on, and `slot` is
/// the effect. `reserved` is always 0.
///
/// The host gives a hook every running lasting effect of the step in one
/// slice. The slice lists the characters in the sim's own order, and the
/// effects of each character in the order of its lasting slots. All the
/// entries of one character stand next to each other.
///
/// The layout is 40 bytes with an alignment of 8. `slot` takes bytes 0 to
/// 31: `until` at 0, `by` at 8, `id` at 12, `third` at 16, `spell` at 20,
/// `amount` at 22, `modifies` at 24, `of` at 25, and 6 bytes of padding.
/// `bearer` is at byte 32 and `reserved` at byte 36.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusEntry {
    pub slot: LastingView,
    pub bearer: u32,
    pub reserved: u32,
}

const _: () = assert!(size_of::<LastingView>() == 32 && align_of::<LastingView>() == 8);
const _: () = assert!(size_of::<StatusEntry>() == 40 && align_of::<StatusEntry>() == 8);
const _: () = assert!(size_of::<StatDelta>() == 8 && align_of::<StatDelta>() == 4);

/// One cast of a Force power, as a power hook sees it. `row` is the power's
/// row. `target` is the character aimed at, or `NO_ID`. The first
/// `caught_count` entries of `caught` are the characters the power caught.
/// `at` is where the power struck (metres).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CastCtx {
    pub now_ms: u64,
    pub at: [f32; 3],
    pub caster: u32,
    pub target: u32,
    pub caught: [u32; MOST_CAST_TARGETS],
    pub row: u16,
    pub caught_count: u16,
}

impl CastCtx {
    /// The characters the power caught.
    #[inline]
    pub fn caught(&self) -> &[u32] {
        &self.caught[..usize::from(self.caught_count).min(MOST_CAST_TARGETS)]
    }

    /// Whether a power hook may name `who`: the caster, the character aimed
    /// at, or one the power caught.
    #[inline]
    pub fn names(&self, who: u32) -> bool {
        who != NO_ID && (who == self.caster || who == self.target || self.caught().contains(&who))
    }
}

/// What a power hook's command does.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmdKind {
    /// Deals `amount` whole points of the damage type `damage_type` to `who`.
    /// The damage type is a row of the game's damage types, 0 to 12, or
    /// `UNTYPED`. The host refuses a command with any other damage type.
    Damage = 1,
    /// Puts a lasting effect on `who`: what it changes (`modifies`), by
    /// `amount`, of `of`, for `duration_ms`. The host refuses a kind of
    /// effect that mods may not use, and a duration of 0 (`sim::hooks`
    /// lists the kinds mods may use and the limits on their amounts).
    AddLasting = 2,
    /// Takes the lasting effect of ID `id` off `who`.
    RemoveLasting = 3,
    /// Throws `who` back and down, away from the caster.
    Push = 4,
}

impl CmdKind {
    /// The kind a command's byte names, or `None` for an unknown byte.
    #[inline]
    pub fn of(byte: u8) -> Option<CmdKind> {
        [
            CmdKind::Damage,
            CmdKind::AddLasting,
            CmdKind::RemoveLasting,
            CmdKind::Push,
        ]
        .into_iter()
        .find(|kind| *kind as u8 == byte)
    }
}

/// One command of a power hook. `kind` is a `CmdKind`'s byte. The other
/// fields mean what that kind says, and the kinds that do not read a field
/// leave it at 0.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EffectCmd {
    pub who: u32,
    pub amount: i32,
    pub duration_ms: u32,
    pub id: u32,
    pub kind: u8,
    pub modifies: u8,
    pub of: u8,
    pub damage_type: u8,
}

impl EffectCmd {
    /// A command of `kind` on `who`.
    #[inline]
    pub fn new(kind: CmdKind, who: u32) -> EffectCmd {
        EffectCmd {
            who,
            kind: kind as u8,
            ..EffectCmd::default()
        }
    }
}

/// The commands a power hook gives for one cast, at most
/// `MOST_EFFECT_CMDS`. The first `len` entries of `cmds` count.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EffectCmds {
    pub len: u32,
    pub cmds: [EffectCmd; MOST_EFFECT_CMDS],
}

impl EffectCmds {
    /// Adds `cmd`. Returns false, and adds nothing, when the list is full.
    #[inline]
    pub fn push(&mut self, cmd: EffectCmd) -> bool {
        let at = self.len as usize;
        if at >= MOST_EFFECT_CMDS {
            return false;
        }
        self.cmds[at] = cmd;
        self.len += 1;
        true
    }

    /// The commands given.
    #[inline]
    pub fn given(&self) -> &[EffectCmd] {
        &self.cmds[..(self.len as usize).min(MOST_EFFECT_CMDS)]
    }
}

/// One character an enemy tactic hook sees. `foe` is 1 for a hostile and 0
/// for an ally or the chooser itself. `distance_m` is how far it stands from
/// the chooser (metres). `vitality_permille` is its vitality as thousandths
/// of its most. The first `spell_count` entries of `spells` are the power
/// rows of the lasting effects running on it, each row once. The same entry
/// of `spells_left_ms` is how long the last of that row's effects still
/// runs, in milliseconds. `statuses` has a bit of `status` set for each of
/// the engine's own effects that runs on it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AiSeen {
    pub id: u32,
    pub distance_m: f32,
    pub vitality_permille: u16,
    pub spell_count: u16,
    pub spells: [u16; MOST_AI_SPELLS],
    pub spells_left_ms: [u32; MOST_AI_SPELLS],
    pub statuses: u16,
    pub foe: u8,
}

impl AiSeen {
    /// The power rows of the lasting effects running on it.
    #[inline]
    pub fn spells(&self) -> &[u16] {
        &self.spells[..usize::from(self.spell_count).min(MOST_AI_SPELLS)]
    }
}

/// What an enemy tactic hook sees when a character chooses a power. `me` is
/// the chooser's ID and `target` the ID of the character it fights, or
/// `NO_ID`. The first `seen_count` entries of `seen` are the chooser itself
/// and the living foes and allies it sees, nearest first, so the chooser
/// comes first. A foe or an ally counts as seen when it stands within the
/// chooser's sight range, the chooser has a line of sight to it, and the
/// chooser spots it if it is in stealth mode. These are the rules the
/// chooser uses to pick its own foes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AiView {
    pub now_ms: u64,
    pub me: u32,
    pub target: u32,
    pub seen_count: u32,
    pub seen: [AiSeen; MOST_AI_SEEN],
}

impl AiView {
    /// The characters it sees.
    #[inline]
    pub fn seen(&self) -> &[AiSeen] {
        &self.seen[..(self.seen_count as usize).min(MOST_AI_SEEN)]
    }
}

/// One bid of an enemy tactic hook: cast the power of row `row` at the
/// chooser's target, with a score in thousandths. A score above
/// `MOST_BID_PERMILLE` counts as `MOST_BID_PERMILLE`. `tag` is a number the
/// mod picks to tell its own bids apart, and it breaks ties.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TacticBid {
    pub score_permille: u32,
    pub row: u16,
    pub tag: u16,
}

/// The bids one enemy tactic hook makes for one choice, at most
/// `MOST_TACTIC_BIDS`. The first `len` entries of `bids` count.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TacticBids {
    pub len: u32,
    pub bids: [TacticBid; MOST_TACTIC_BIDS],
}

impl TacticBids {
    /// Adds `bid`. Returns false, and adds nothing, when the list is full.
    #[inline]
    pub fn push(&mut self, bid: TacticBid) -> bool {
        let at = self.len as usize;
        if at >= MOST_TACTIC_BIDS {
            return false;
        }
        self.bids[at] = bid;
        self.len += 1;
        true
    }

    /// The bids made.
    #[inline]
    pub fn given(&self) -> &[TacticBid] {
        &self.bids[..(self.len as usize).min(MOST_TACTIC_BIDS)]
    }

    /// The same bids, each score lowered to at most `MOST_BID_PERMILLE`.
    #[inline]
    pub fn bounded(mut self) -> TacticBids {
        for bid in &mut self.bids {
            bid.score_permille = bid.score_permille.min(MOST_BID_PERMILLE);
        }
        self
    }
}

/// The most bytes a mod action's payload may carry (`Action::Mod`, Phase 2B.2).
pub const MAX_MOD_ACTION_PAYLOAD: usize = 64;

/// The bit offset in `Command::extra` where mod `held` inputs begin. Bits
/// `0..MOD_INPUT_BIT_OFFSET` are reserved for first-party inputs.
pub const MOD_INPUT_BIT_OFFSET: u8 = 16;

/// The most `held` inputs all mods in one profile may declare together (bits
/// 16..64 of `Command::extra`).
pub const MOST_MOD_HELD_INPUTS: usize = 48;

/// One lightsaber move of one character, as a move hook sees it. `id` is the
/// character's ID. `style` is its base style's number as Jedi Academy
/// numbers the styles (1 fast, 2 medium, 3 strong, 6 dual, 7 staff), and 0
/// for none. `stance_set` is the number of the stance set it
/// stands in, counted from 1, and 0 for none. `saber_move` is the move's
/// number in the lightsaber move table. `inputs` holds only this hook's
/// mod's `held` input bits from `Command::extra`, shifted down to bit 0.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MoveActor {
    pub id: u32,
    pub saber_move: u16,
    pub stance_set: u8,
    pub style: u8,
    pub inputs: u64,
}

/// One mod action delivered to a mod's `ModAction` hook (`kjk_on_action`,
/// Phase 2B.2). `inputs` holds only this mod's `held` input bits shifted down
/// to bit 0. `actor` is the acting body's ID, `target` is its current target's
/// ID (or `NO_ID`), `tag` is the action tag from `mod.toml`, and `payload_len`
/// is the byte length of the payload following this struct (at most
/// `MAX_MOD_ACTION_PAYLOAD`). `reserved` carries the caller's seat and pause
/// state: bits `0..=7` are the seat number, bit 8 (`CALLER_SEAT_SET`) says
/// that the seat is set, and bit 9 (`CALLER_PAUSED`) says that the party is
/// paused. Bit 10 (`CALLER_IN_CRAFT`) says that the last 16 bytes of the
/// payload are a [`vehicle::ActionSeat`]. These bytes come on top of
/// `MAX_MOD_ACTION_PAYLOAD`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ActionCtx {
    pub now_ms: u64,
    pub inputs: u64,
    pub actor: u32,
    pub target: u32,
    pub tag: u16,
    pub payload_len: u16,
    pub reserved: u32,
}

impl ActionCtx {
    /// Mask of the caller seat number in [`Self::reserved`] (bits 0..=7).
    pub const CALLER_SEAT_MASK: u32 = 0xFF;
    /// Bit 8 of [`Self::reserved`]: set when the caller seat is populated.
    pub const CALLER_SEAT_SET: u32 = 1 << 8;
    /// Bit 9 of [`Self::reserved`]: set when the party is paused.
    pub const CALLER_PAUSED: u32 = 1 << 9;
    /// Bit 10 of [`Self::reserved`]: set when the key belongs to a channel of a seat. The
    /// payload then ends with a [`vehicle::ActionSeat`].
    pub const CALLER_IN_CRAFT: u32 = 1 << 10;

    /// Packs `seat` and `paused` into the [`Self::reserved`] word.
    #[inline]
    pub const fn encode_caller(seat: u8, paused: bool) -> u32 {
        (seat as u32) | Self::CALLER_SEAT_SET | if paused { Self::CALLER_PAUSED } else { 0 }
    }

    /// Returns the calling seat number when [`Self::CALLER_SEAT_SET`] is set.
    #[inline]
    pub const fn caller_seat(&self) -> Option<u8> {
        if self.reserved & Self::CALLER_SEAT_SET != 0 {
            Some((self.reserved & Self::CALLER_SEAT_MASK) as u8)
        } else {
            None
        }
    }

    /// Returns true when the party was paused as this action ran.
    #[inline]
    pub const fn is_paused(&self) -> bool {
        self.reserved & Self::CALLER_PAUSED != 0
    }
}

/// What the move hooks of one move change, each in thousandths of the base
/// style's number. `damage_permille` scales the damage of the move's blow,
/// `swing_time_permille` the time the swing takes, and `block_cost_permille`
/// the block points a block spends. All hooks of the move fill in the same
/// value, one after the other. Each factor starts at 1000, which leaves the
/// number as it is. The host holds each between `LEAST_MOVE_PERMILLE` and
/// `MOST_MOVE_PERMILLE`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveMod {
    pub damage_permille: u32,
    pub swing_time_permille: u32,
    pub block_cost_permille: u32,
}

impl Default for MoveMod {
    #[inline]
    fn default() -> Self {
        MoveMod {
            damage_permille: 1000,
            swing_time_permille: 1000,
            block_cost_permille: 1000,
        }
    }
}

impl MoveMod {
    /// Each factor held between `LEAST_MOVE_PERMILLE` and
    /// `MOST_MOVE_PERMILLE`.
    #[inline]
    pub fn bounded(self) -> MoveMod {
        let within = |permille: u32| permille.clamp(LEAST_MOVE_PERMILLE, MOST_MOVE_PERMILLE);
        MoveMod {
            damage_permille: within(self.damage_permille),
            swing_time_permille: within(self.swing_time_permille),
            block_cost_permille: within(self.block_cost_permille),
        }
    }

    /// Multiplies each factor by the matching factor of `other`, in
    /// thousandths.
    #[inline]
    pub fn scale_by(&mut self, other: MoveMod) {
        let times =
            |a: u32, b: u32| (u64::from(a) * u64::from(b) / 1000).min(u64::from(u32::MAX)) as u32;
        self.damage_permille = times(self.damage_permille, other.damage_permille);
        self.swing_time_permille = times(self.swing_time_permille, other.swing_time_permille);
        self.block_cost_permille = times(self.block_cost_permille, other.block_cost_permille);
    }

    /// Whether every factor is 1000, so that the move plays as the base
    /// style's.
    #[inline]
    pub fn is_plain(&self) -> bool {
        *self == MoveMod::default()
    }

    /// `amount` scaled by `permille` thousandths, rounded toward zero.
    #[inline]
    pub fn apply(amount: i64, permille: u32) -> i64 {
        amount.saturating_mul(i64::from(permille)) / 1000
    }
}

/// Clamping bounds for [`MotionOut`].
pub const MAX_MOTION_ACCEL: f32 = 4000.0;
pub const MAX_MOTION_IMPULSE: f32 = 1500.0;
pub const MIN_GRAVITY_PERMILLE: i32 = -2000;
pub const MAX_GRAVITY_PERMILLE: i32 = 2000;
pub const MIN_AIR_ACCEL_PERMILLE: u32 = 0;
pub const MAX_AIR_ACCEL_PERMILLE: u32 = 10_000;
pub const MIN_MAX_SPEED_PERMILLE: u32 = 250;
pub const MAX_MAX_SPEED_PERMILLE: u32 = 3000;

/// Flag bits in [`MotionOut::flags`].
pub mod motion_out_flags {
    /// Detaches the actor from walkable ground before locomotion runs (liftoff).
    pub const LEAVE_GROUND: u32 = 1 << 0;
    /// Skips `force_jump()` for this tick so Jump-driven mods do not clash with Force Jump.
    pub const SUPPRESS_FORCE_JUMP: u32 = 1 << 1;
    /// Skips the 250 ms hard-landing movement hold (`LAND_HOLD`) on touchdown.
    pub const SUPPRESS_FALL_HOLD: u32 = 1 << 2;
    /// Downgrades `events::FALL` to `events::LAND` on touchdown.
    pub const SUPPRESS_FALL_EVENT: u32 = 1 << 3;
    /// Applies `MotionOut::legs_anim` if valid.
    pub const SET_LEGS_ANIM: u32 = 1 << 4;
    /// Applies `MotionOut::torso_anim` if valid.
    pub const SET_TORSO_ANIM: u32 = 1 << 5;
    /// Skips the engine's `footsteps()` gait pass on this tick.
    pub const SUPPRESS_FOOTSTEPS: u32 = 1 << 6;
}

/// Crowd-control and traversal restriction flags in [`MotionCtx::cc_flags`].
pub mod motion_cc_flags {
    /// Actor is stunned or immobilized by a Force power or script status.
    pub const STUNNED: u16 = 1 << 0;
    /// Actor is knocked down or getting up (`SaberState::floored`).
    pub const FLOORED: u16 = 1 << 1;
    /// Actor is held by Force Grip (`ForceState::gripped_by`).
    pub const GRIPPED: u16 = 1 << 2;
    /// Actor is in a restricted/non-combat traversal zone (e.g. spacesuit/seafloor) or scene-held.
    pub const RESTRICTED: u16 = 1 << 3;
}

/// Input to the predicted per-tick motion hook `kjk_move_tick` (120 bytes,
/// align 8). Starts with a self-describing `(struct_size, comp_offset)` header
/// so future fields can be appended without breaking existing guests. Followed
/// at `comp_offset` by `comp_count` packed `CompHeader` + 4-byte-aligned
/// `all_peers` component rows for `entity`.
///
/// Guests are never told whether the host is executing on authority or client
/// prediction so prediction and authority remain bit-identical.
///
/// Note: `sim::motion` rounds entity velocity with `f32::round_ties_even` at
/// the end of every 125 Hz tick (`8 ms`). Accelerations below ~62 units/s²
/// round to 0; use `gravity_permille` (e.g. `0..=150`) to hover cleanly.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionCtx {
    pub struct_size: u16,
    pub comp_offset: u16,
    pub cc_flags: u16,
    pub motion_flags: u16,
    pub now_ms: u64,
    pub mod_inputs: u64,
    pub feat_mask: u64,
    pub origin: [f32; 3],
    pub velocity: [f32; 3],
    pub view: [f32; 3],
    pub ground_normal: [f32; 3],
    pub takeoff_z: f32,
    pub gravity: f32,
    pub run_speed: f32,
    pub dt_ms: u32,
    pub entity: u32,
    pub fp: i32,
    pub max_fp: i32,
    pub buttons: u16,
    pub holds: u8,
    pub grounded: u8,
    pub forward: i8,
    pub right: i8,
    pub up: i8,
    pub comp_count: u8,
    pub pad: u32,
}

impl Default for MotionCtx {
    #[inline]
    fn default() -> Self {
        let size = core::mem::size_of::<MotionCtx>() as u16;
        MotionCtx {
            struct_size: size,
            comp_offset: size,
            cc_flags: 0,
            motion_flags: 0,
            now_ms: 0,
            mod_inputs: 0,
            feat_mask: 0,
            origin: [0.0; 3],
            velocity: [0.0; 3],
            view: [0.0; 3],
            ground_normal: [0.0; 3],
            takeoff_z: 0.0,
            gravity: 0.0,
            run_speed: 0.0,
            dt_ms: 0,
            entity: 0,
            fp: 0,
            max_fp: 0,
            buttons: 0,
            holds: 0,
            grounded: 0,
            forward: 0,
            right: 0,
            up: 0,
            comp_count: 0,
            pad: 0,
        }
    }
}

/// Output of the predicted per-tick motion hook `kjk_move_tick` (56 bytes,
/// align 4). Starts with a self-describing header (`struct_size`,
/// `writes_offset`, `notices_offset`, `claim_priority`). May be followed at
/// `writes_offset` by a `u32` component write count + `CompWriteHeader`
/// records and/or an ABI v4+ `NOTICE_TRAILER_MAGIC` block (notices are emitted
/// only on authority steps and dropped automatically by the host during
/// prediction).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionOut {
    pub struct_size: u16,
    pub writes_offset: u16,
    pub notices_offset: u16,
    pub claim_priority: u8,
    pub pad_hdr: u8,
    pub accel: [f32; 3],
    pub impulse: [f32; 3],
    pub gravity_permille: i32,
    pub air_accel_permille: u32,
    pub max_speed_permille: u32,
    pub flags: u32,
    pub legs_anim: u16,
    pub torso_anim: u16,
    pub pad: u32,
}

impl Default for MotionOut {
    #[inline]
    fn default() -> Self {
        let size = core::mem::size_of::<MotionOut>() as u16;
        MotionOut {
            struct_size: size,
            writes_offset: size,
            notices_offset: 0,
            claim_priority: 0,
            pad_hdr: 0,
            accel: [0.0; 3],
            impulse: [0.0; 3],
            gravity_permille: 1000,
            air_accel_permille: 1000,
            max_speed_permille: 1000,
            flags: 0,
            legs_anim: 0,
            torso_anim: 0,
            pad: 0,
        }
    }
}

impl MotionOut {
    /// Clamps every field into safe deterministic bounds and sanitizes NaN/Inf.
    #[inline]
    pub fn bounded(self) -> MotionOut {
        let clamp_f = |v: f32, lim: f32| {
            if v.is_finite() {
                v.clamp(-lim, lim)
            } else {
                0.0
            }
        };
        let size = core::mem::size_of::<MotionOut>() as u16;
        MotionOut {
            struct_size: size,
            writes_offset: if self.writes_offset >= size {
                self.writes_offset
            } else {
                size
            },
            notices_offset: self.notices_offset,
            claim_priority: self.claim_priority,
            pad_hdr: 0,
            accel: [
                clamp_f(self.accel[0], MAX_MOTION_ACCEL),
                clamp_f(self.accel[1], MAX_MOTION_ACCEL),
                clamp_f(self.accel[2], MAX_MOTION_ACCEL),
            ],
            impulse: [
                clamp_f(self.impulse[0], MAX_MOTION_IMPULSE),
                clamp_f(self.impulse[1], MAX_MOTION_IMPULSE),
                clamp_f(self.impulse[2], MAX_MOTION_IMPULSE),
            ],
            gravity_permille: self
                .gravity_permille
                .clamp(MIN_GRAVITY_PERMILLE, MAX_GRAVITY_PERMILLE),
            air_accel_permille: self
                .air_accel_permille
                .clamp(MIN_AIR_ACCEL_PERMILLE, MAX_AIR_ACCEL_PERMILLE),
            max_speed_permille: self
                .max_speed_permille
                .clamp(MIN_MAX_SPEED_PERMILLE, MAX_MAX_SPEED_PERMILLE),
            flags: self.flags & 0x7F,
            legs_anim: self.legs_anim,
            torso_anim: self.torso_anim,
            pad: 0,
        }
    }

    /// Whether this output leaves movement completely unchanged.
    #[inline]
    pub fn is_plain(&self) -> bool {
        self.accel == [0.0; 3]
            && self.impulse == [0.0; 3]
            && self.gravity_permille == 1000
            && self.air_accel_permille == 1000
            && self.max_speed_permille == 1000
            && self.flags == 0
    }
}

/// Finds a read-only component row for `(entity, comp_index)` in a
/// `kjk_move_tick` input buffer, respecting `MotionCtx::comp_offset` so guests
/// remain forward-compatible with future `MotionCtx` extensions.
///
/// # Safety
/// `input` must be the pointer and `input_len` the length passed by the host
/// to `kjk_move_tick`.
pub unsafe fn motion_comp<'a>(
    input: *const u8,
    input_len: u32,
    entity: u32,
    comp_index: u16,
) -> Option<&'a [u8]> {
    let total = input_len as usize;
    let offset = if total >= 4 {
        let hdr_off = usize::from(unsafe { input.add(2).cast::<u16>().read_unaligned() });
        if hdr_off > 0 && hdr_off <= total {
            hdr_off
        } else {
            core::mem::size_of::<MotionCtx>()
        }
    } else {
        core::mem::size_of::<MotionCtx>()
    };
    unsafe { find_comp(input, offset, total, entity, comp_index) }
}

const _: () = assert!(size_of::<MotionCtx>() == 120 && align_of::<MotionCtx>() == 8);
const _: () = assert!(size_of::<MotionOut>() == 56 && align_of::<MotionOut>() == 4);

// ============================================================================
// SDK v0.2 — Zero-Alloc Sim Hook Wrappers & TrailerWriter
// ============================================================================

impl MotionCtx {
    #[inline(always)]
    pub const fn has_feat(&self, bit: u8) -> bool {
        bit < 64 && (self.feat_mask & (1u64 << bit)) != 0
    }

    #[inline(always)]
    pub const fn has_input(&self, bit: u8) -> bool {
        bit < 64 && (self.mod_inputs & (1u64 << bit)) != 0
    }

    #[inline(always)]
    pub const fn is_grounded(&self) -> bool {
        self.grounded != 0
    }

    #[inline(always)]
    pub const fn is_stunned(&self) -> bool {
        (self.cc_flags & motion_cc_flags::STUNNED) != 0
    }

    #[inline(always)]
    pub const fn is_floored(&self) -> bool {
        (self.cc_flags & motion_cc_flags::FLOORED) != 0
    }

    #[inline(always)]
    pub const fn is_gripped(&self) -> bool {
        (self.cc_flags & motion_cc_flags::GRIPPED) != 0
    }

    #[inline(always)]
    pub const fn is_restricted(&self) -> bool {
        (self.cc_flags & motion_cc_flags::RESTRICTED) != 0
    }

    #[inline(always)]
    pub const fn is_incapacitated(&self) -> bool {
        self.cc_flags != 0
    }
}

impl MotionOut {
    #[inline(always)]
    pub fn set_flag(&mut self, flag: u32) -> &mut Self {
        self.flags |= flag;
        self
    }

    #[inline(always)]
    pub fn set_legs_anim(&mut self, anim: u16) -> &mut Self {
        self.legs_anim = anim;
        self.flags |= motion_out_flags::SET_LEGS_ANIM;
        self
    }

    #[inline(always)]
    pub fn set_torso_anim(&mut self, anim: u16) -> &mut Self {
        self.torso_anim = anim;
        self.flags |= motion_out_flags::SET_TORSO_ANIM;
        self
    }
}

/// Unified zero-allocation builder for hook output trailers (`kjk_on_damage`,
/// `kjk_on_action`, `kjk_move_tick`), eliminating manual `CompWriteHeader`
/// offset arithmetic between component writes and ABI v4+ notice trailers.
pub struct TrailerWriter<'a> {
    buf: &'a mut [u8],
    write_count: u32,
    pos: usize,
}

impl<'a> TrailerWriter<'a> {
    #[inline(always)]
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self {
            buf,
            write_count: 0,
            pos: 0,
        }
    }

    #[inline]
    fn push_write(&mut self, comp_index: u16, op: u8, bytes: &[u8]) -> bool {
        let payload_len = if op == COMP_WRITE_REMOVE {
            0
        } else {
            bytes.len()
        };
        let padded = wasm::align4(payload_len);
        let hdr_size = core::mem::size_of::<CompWriteHeader>();
        let start = if self.write_count == 0 { 4 } else { self.pos };
        if start + hdr_size + padded > self.buf.len() {
            return false;
        }
        let hdr = CompWriteHeader {
            comp_index,
            len: payload_len as u16,
            op,
            pad: [0; 3],
        };
        // SAFETY: `start + hdr_size + padded <= self.buf.len()`.
        unsafe {
            self.buf
                .as_mut_ptr()
                .add(start)
                .cast::<CompWriteHeader>()
                .write_unaligned(hdr);
        }
        let data = start + hdr_size;
        if payload_len > 0 {
            self.buf[data..data + payload_len].copy_from_slice(bytes);
        }
        for b in &mut self.buf[data + payload_len..data + padded] {
            *b = 0;
        }
        self.write_count += 1;
        self.buf[0..4].copy_from_slice(&self.write_count.to_le_bytes());
        self.pos = data + padded;
        true
    }

    /// Appends a `COMP_WRITE_SET` record for `comp_index`.
    #[inline(always)]
    pub fn set_comp(&mut self, comp_index: u16, bytes: &[u8]) -> bool {
        self.push_write(comp_index, COMP_WRITE_SET, bytes)
    }

    /// Appends a `COMP_WRITE_REMOVE` record for `comp_index`.
    #[inline(always)]
    pub fn remove_comp(&mut self, comp_index: u16) -> bool {
        self.push_write(comp_index, COMP_WRITE_REMOVE, &[])
    }

    /// Number of component writes pushed so far.
    #[inline(always)]
    pub fn write_count(&self) -> u32 {
        self.write_count
    }

    /// Transitions into a [`wasm::NoticeWriter`] starting immediately after the
    /// last component write (or at byte `0` when zero writes were pushed).
    /// Returns `(notices_rel_offset, NoticeWriter)`.
    #[inline]
    pub fn into_notices(self) -> (usize, wasm::NoticeWriter<'a>) {
        let off = self.pos;
        let tail = if off <= self.buf.len() {
            &mut self.buf[off..]
        } else {
            &mut self.buf[0..0]
        };
        (off, wasm::NoticeWriter::new(tail))
    }
}

/// Returns the `LastingView` slice appended after `DamageCtx` in a `kjk_on_damage` input.
///
/// # Safety
/// `input` and `input_len` must be the arguments passed by the host to `kjk_on_damage`.
#[inline]
pub unsafe fn damage_lasting<'a>(
    input: *const u8,
    input_len: u32,
    ctx: &DamageCtx,
) -> &'a [LastingView] {
    let base = core::mem::size_of::<DamageCtx>();
    let avail = (input_len as usize).saturating_sub(base) / core::mem::size_of::<LastingView>();
    let count = usize::from(ctx.lasting_count).min(avail);
    if count == 0 {
        return &[];
    }
    // SAFETY: host lays out `DamageCtx` followed immediately by `LastingView`s, aligned to 4.
    unsafe { core::slice::from_raw_parts(input.add(base).cast::<LastingView>(), count) }
}

/// Finds a read-only component row for `(entity, comp_index)` in a `kjk_eval_move` input.
///
/// # Safety
/// `input` and `input_len` must be the arguments passed by the host to `kjk_eval_move`.
#[inline]
pub unsafe fn move_comp<'a>(
    input: *const u8,
    input_len: u32,
    entity: u32,
    comp_index: u16,
) -> Option<&'a [u8]> {
    unsafe {
        find_comp(
            input,
            core::mem::size_of::<MoveActor>(),
            input_len as usize,
            entity,
            comp_index,
        )
    }
}

/// Typed wrapper for one `kjk_on_damage` invocation.
pub struct DamageCall<'a> {
    input: *const u8,
    input_len: u32,
    ctx: DamageCtx,
    out_ptr: *mut DamageMod,
    out: DamageMod,
    trailer_buf: &'a mut [u8],
}

impl<'a> DamageCall<'a> {
    #[inline(always)]
    pub fn ctx(&self) -> &DamageCtx {
        &self.ctx
    }

    #[inline(always)]
    pub fn lasting(&self) -> &'a [LastingView] {
        unsafe { damage_lasting(self.input, self.input_len, &self.ctx) }
    }

    #[inline(always)]
    pub fn comp(&self, entity: u32, comp_index: u16) -> Option<&'a [u8]> {
        unsafe { damage_comp(self.input, self.input_len, &self.ctx, entity, comp_index) }
    }

    #[inline(always)]
    pub fn out_mut(&mut self) -> &mut DamageMod {
        &mut self.out
    }

    #[inline(always)]
    pub fn finish(self) -> i32 {
        unsafe { self.out_ptr.write_unaligned(self.out) };
        0
    }

    /// Commits `DamageMod` and returns a [`TrailerWriter`] for target component writes & notices.
    #[inline(always)]
    pub fn finish_with_trailer(self) -> TrailerWriter<'a> {
        unsafe { self.out_ptr.write_unaligned(self.out) };
        TrailerWriter::new(self.trailer_buf)
    }
}

/// Begins a typed `kjk_on_damage` call.
///
/// # Safety
/// `input`, `input_len`, `output`, `output_len` must be the host-provided hook arguments.
#[inline]
pub unsafe fn damage_call<'a>(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> Option<DamageCall<'a>> {
    let in_min = core::mem::size_of::<DamageCtx>();
    let out_min = core::mem::size_of::<DamageMod>();
    if (input_len as usize) < in_min || (output_len as usize) < out_min {
        return None;
    }
    let ctx = unsafe { input.cast::<DamageCtx>().read_unaligned() };
    let out_ptr = output.cast::<DamageMod>();
    let out = unsafe { out_ptr.read_unaligned() };
    let trailer_buf = unsafe {
        core::slice::from_raw_parts_mut(output.add(out_min), (output_len as usize) - out_min)
    };
    Some(DamageCall {
        input,
        input_len,
        ctx,
        out_ptr,
        out,
        trailer_buf,
    })
}

/// Typed wrapper for one `kjk_on_action` invocation.
pub struct ActionCall<'a> {
    input: *const u8,
    input_len: u32,
    ctx: ActionCtx,
    out_ptr: *mut EffectCmds,
    out: EffectCmds,
    trailer_buf: &'a mut [u8],
}

impl<'a> ActionCall<'a> {
    #[inline(always)]
    pub fn ctx(&self) -> &ActionCtx {
        &self.ctx
    }

    /// The bytes of the action, without the seat ([`Self::seat`]).
    #[inline]
    pub fn payload(&self) -> &'a [u8] {
        self.parts().0
    }

    /// The seat of a vehicle in which the player pressed the key. The engine tells it only for
    /// a key with a `channel` in `mod.toml`.
    #[inline]
    pub fn seat(&self) -> Option<vehicle::ActionSeat> {
        self.parts().1.and_then(vehicle::ActionSeat::decode)
    }

    /// The bytes of the action, and those of the seat.
    #[inline]
    fn parts(&self) -> (&'a [u8], Option<&'a [u8]>) {
        let base = core::mem::size_of::<ActionCtx>();
        let len =
            usize::from(self.ctx.payload_len).min((self.input_len as usize).saturating_sub(base));
        if len == 0 {
            return (&[], None);
        }
        let all = unsafe { core::slice::from_raw_parts(self.input.add(base), len) };
        let own = len.checked_sub(vehicle::ActionSeat::BYTES);
        match own.filter(|_| self.ctx.reserved & ActionCtx::CALLER_IN_CRAFT != 0) {
            Some(own) => (&all[..own], Some(&all[own..])),
            None => (all, None),
        }
    }

    #[inline]
    pub fn comp(&self, entity: u32, comp_index: u16) -> Option<&'a [u8]> {
        let off =
            core::mem::size_of::<ActionCtx>() + wasm::align4(usize::from(self.ctx.payload_len));
        unsafe { find_comp(self.input, off, self.input_len as usize, entity, comp_index) }
    }

    #[inline(always)]
    pub fn out_mut(&mut self) -> &mut EffectCmds {
        &mut self.out
    }

    #[inline(always)]
    pub fn finish(self) -> i32 {
        unsafe { self.out_ptr.write_unaligned(self.out) };
        0
    }

    /// Commits `EffectCmds` and returns a [`TrailerWriter`] for component writes & notices.
    #[inline(always)]
    pub fn finish_with_trailer(self) -> TrailerWriter<'a> {
        unsafe { self.out_ptr.write_unaligned(self.out) };
        TrailerWriter::new(self.trailer_buf)
    }
}

/// Begins a typed `kjk_on_action` call.
///
/// # Safety
/// `input`, `input_len`, `output`, `output_len` must be the host-provided hook arguments.
#[inline]
pub unsafe fn action_call<'a>(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> Option<ActionCall<'a>> {
    let in_min = core::mem::size_of::<ActionCtx>();
    let out_min = core::mem::size_of::<EffectCmds>();
    if (input_len as usize) < in_min || (output_len as usize) < out_min {
        return None;
    }
    let ctx = unsafe { input.cast::<ActionCtx>().read_unaligned() };
    let out_ptr = output.cast::<EffectCmds>();
    let out = unsafe { out_ptr.read_unaligned() };
    let trailer_buf = unsafe {
        core::slice::from_raw_parts_mut(output.add(out_min), (output_len as usize) - out_min)
    };
    Some(ActionCall {
        input,
        input_len,
        ctx,
        out_ptr,
        out,
        trailer_buf,
    })
}

/// Typed wrapper for one `kjk_move_tick` invocation (Sim ABI v5).
/// Honors self-describing `MotionCtx::comp_offset`, `MotionOut::writes_offset`,
/// and automatically stamps `MotionOut::notices_offset` when notices are emitted.
pub struct MotionCall<'a> {
    input: *const u8,
    input_len: u32,
    ctx: MotionCtx,
    out_ptr: *mut MotionOut,
    out: MotionOut,
    writes_off: usize,
    trailer: TrailerWriter<'a>,
    notices_started: Option<usize>,
}

impl<'a> MotionCall<'a> {
    #[inline(always)]
    pub fn ctx(&self) -> &MotionCtx {
        &self.ctx
    }

    #[inline(always)]
    pub fn comp(&self, comp_index: u16) -> Option<&'a [u8]> {
        unsafe { motion_comp(self.input, self.input_len, self.ctx.entity, comp_index) }
    }

    #[inline(always)]
    pub fn out_mut(&mut self) -> &mut MotionOut {
        &mut self.out
    }

    /// Appends an `all_peers` component write (must be called before `emit_notice`).
    #[inline]
    pub fn write_comp(&mut self, comp_index: u16, bytes: &[u8]) -> bool {
        if self.notices_started.is_some() {
            return false;
        }
        self.trailer.set_comp(comp_index, bytes)
    }

    /// Appends an `all_peers` component removal (must be called before `emit_notice`).
    #[inline]
    pub fn remove_comp(&mut self, comp_index: u16) -> bool {
        if self.notices_started.is_some() {
            return false;
        }
        self.trailer.remove_comp(comp_index)
    }

    /// Emits a discrete notice (authority-only; automatically dropped by host on prediction).
    /// Stamps `MotionOut::notices_offset` automatically.
    #[inline]
    pub fn emit_notice(&mut self, seat: u8, tag: u16, payload: &[u8]) -> bool {
        if payload.len() > wasm::MAX_MOD_NOTICE_PAYLOAD {
            return false;
        }
        let aligned = wasm::align4(payload.len());
        let rel_start = match self.notices_started {
            Some(off) => off,
            None => {
                let off = self.trailer.pos;
                if off + 8 > self.trailer.buf.len() {
                    return false;
                }
                self.trailer.buf[off..off + 4]
                    .copy_from_slice(&wasm::NOTICE_TRAILER_MAGIC.to_le_bytes());
                self.trailer.buf[off + 4..off + 8].copy_from_slice(&0u32.to_le_bytes());
                self.trailer.pos = off + 8;
                self.notices_started = Some(off);
                self.out.notices_offset = (self.writes_off + off) as u16;
                off
            }
        };
        let count = u32::from_le_bytes([
            self.trailer.buf[rel_start + 4],
            self.trailer.buf[rel_start + 5],
            self.trailer.buf[rel_start + 6],
            self.trailer.buf[rel_start + 7],
        ]);
        if count as usize >= wasm::MAX_MOD_NOTICES_PER_MOD_TICK {
            return false;
        }
        let p = self.trailer.pos;
        if p + 8 + aligned > self.trailer.buf.len() {
            return false;
        }
        self.trailer.buf[p] = seat;
        self.trailer.buf[p + 1] = 0;
        self.trailer.buf[p + 2..p + 4].copy_from_slice(&tag.to_le_bytes());
        self.trailer.buf[p + 4..p + 6].copy_from_slice(&(payload.len() as u16).to_le_bytes());
        self.trailer.buf[p + 6..p + 8].copy_from_slice(&0u16.to_le_bytes());
        let data = p + 8;
        self.trailer.buf[data..data + payload.len()].copy_from_slice(payload);
        for b in &mut self.trailer.buf[data + payload.len()..data + aligned] {
            *b = 0;
        }
        self.trailer.pos = data + aligned;
        self.trailer.buf[rel_start + 4..rel_start + 8].copy_from_slice(&(count + 1).to_le_bytes());
        true
    }

    /// Writes `MotionOut` back to the output buffer and returns `0`.
    #[inline(always)]
    pub fn finish(self) -> i32 {
        unsafe { self.out_ptr.write_unaligned(self.out) };
        0
    }
}

/// Begins a typed `kjk_move_tick` call (Sim ABI v5).
///
/// # Safety
/// `input`, `input_len`, `output`, `output_len` must be the host-provided hook arguments.
#[inline]
pub unsafe fn motion_call<'a>(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> Option<MotionCall<'a>> {
    let in_min = core::mem::size_of::<MotionCtx>();
    let out_min = core::mem::size_of::<MotionOut>();
    if (input_len as usize) < in_min || (output_len as usize) < out_min {
        return None;
    }
    let ctx = unsafe { input.cast::<MotionCtx>().read_unaligned() };
    let out_ptr = output.cast::<MotionOut>();
    let mut out = MotionOut::default();
    let cap = output_len as usize;
    let writes_off =
        if usize::from(out.writes_offset) >= out_min && usize::from(out.writes_offset) <= cap {
            usize::from(out.writes_offset)
        } else {
            out.writes_offset = out_min as u16;
            out_min
        };
    let trailer_buf =
        unsafe { core::slice::from_raw_parts_mut(output.add(writes_off), cap - writes_off) };
    Some(MotionCall {
        input,
        input_len,
        ctx,
        out_ptr,
        out,
        writes_off,
        trailer: TrailerWriter::new(trailer_buf),
        notices_started: None,
    })
}

/// Typed wrapper for one `kjk_component_tick` batch invocation.
pub struct ComponentTickCall<'a> {
    step: wasm::ComponentStep,
    output: &'a mut [u8],
}

impl<'a> ComponentTickCall<'a> {
    #[inline(always)]
    pub fn step(&self) -> &wasm::ComponentStep {
        &self.step
    }

    /// Visits every row in the batch with `(entity_id, row_bytes, len_mut, remove_flag_mut, delta_mut)`.
    #[inline]
    pub fn for_each_row(
        &mut self,
        mut visit: impl FnMut(u32, &mut [u8], &mut u16, &mut bool, &mut StatDelta),
    ) {
        let count = usize::from(self.step.count);
        let stride = usize::from(self.step.stride);
        let hdr_size = core::mem::size_of::<wasm::ComponentRowHeader>();
        let slot = hdr_size + stride;
        let deltas_off = wasm::component_deltas_offset(count, stride);
        let delta_size = core::mem::size_of::<StatDelta>();
        if deltas_off + count * delta_size > self.output.len() {
            return;
        }
        let (rows_region, deltas_region) = self.output.split_at_mut(deltas_off);
        for i in 0..count {
            let row_slot = &mut rows_region[i * slot..(i + 1) * slot];
            // SAFETY: `row_slot.len() >= hdr_size`.
            let mut hdr = unsafe {
                row_slot
                    .as_ptr()
                    .cast::<wasm::ComponentRowHeader>()
                    .read_unaligned()
            };
            let mut remove = (hdr.flags & wasm::COMP_FLAG_REMOVE) != 0;
            let mut delta = unsafe {
                deltas_region
                    .as_ptr()
                    .add(i * delta_size)
                    .cast::<StatDelta>()
                    .read_unaligned()
            };
            visit(
                hdr.entity,
                &mut row_slot[hdr_size..],
                &mut hdr.len,
                &mut remove,
                &mut delta,
            );
            if remove {
                hdr.flags |= wasm::COMP_FLAG_REMOVE;
            } else {
                hdr.flags &= !wasm::COMP_FLAG_REMOVE;
            }
            unsafe {
                row_slot
                    .as_mut_ptr()
                    .cast::<wasm::ComponentRowHeader>()
                    .write_unaligned(hdr);
                deltas_region
                    .as_mut_ptr()
                    .add(i * delta_size)
                    .cast::<StatDelta>()
                    .write_unaligned(delta);
            }
        }
    }

    /// Returns a [`wasm::NoticeWriter`] over the reserved notice trailer region
    /// immediately following the `StatDelta` array.
    #[inline]
    pub fn notices(self) -> wasm::NoticeWriter<'a> {
        let count = usize::from(self.step.count);
        let stride = usize::from(self.step.stride);
        let end = wasm::component_deltas_offset(count, stride)
            + count * core::mem::size_of::<StatDelta>();
        let tail = if end <= self.output.len() {
            &mut self.output[end..]
        } else {
            &mut self.output[0..0]
        };
        wasm::NoticeWriter::new(tail)
    }
}

/// Begins a typed `kjk_component_tick` batch call.
///
/// # Safety
/// `input`, `input_len`, `output`, `output_len` must be the host-provided hook arguments.
#[inline]
pub unsafe fn component_tick_call<'a>(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> Option<ComponentTickCall<'a>> {
    if (input_len as usize) < core::mem::size_of::<wasm::ComponentStep>() {
        return None;
    }
    let step = unsafe { input.cast::<wasm::ComponentStep>().read_unaligned() };
    let out_slice = unsafe { core::slice::from_raw_parts_mut(output, output_len as usize) };
    Some(ComponentTickCall {
        step,
        output: out_slice,
    })
}
