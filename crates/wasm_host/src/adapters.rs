//! The hook traits implemented by calls into a guest.
//!
//! Each adapter keeps a `GuestHandle` and names one hook function. Its trait
//! method makes one guest call through `GuestHandle::run`. The status hook
//! makes one call per step for up to `MOST_STATUS_ENTRIES` entries. A fault
//! leaves the hook's output as it was before the call, so the sim goes on
//! as if the hook had not run. After a call that succeeded, the adapter
//! holds the output within the hook's bounds (`DamageMod::bounded`,
//! `TacticBids::bounded`, `MoveMod::bounded`) before the sim sees it.
//!
//! The hook traits take `&self`, so a handle keeps its guest behind a
//! `Mutex`. The sim calls the hooks from one thread, so the lock is never
//! contended. Several adapters of one module use one handle.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mod_abi::wasm::{
    COMP_FLAG_REMOVE, ComponentRowHeader, ComponentStep, IO_BYTES, MOST_STATUS_ENTRIES,
    NOTICE_SEAT_BROADCAST, NOTICE_TRAILER_MAGIC, NOTICE_TRAILER_RESERVE, StatusStep, align4,
    component_deltas_offset, most_component_rows, output_offset, parse_notice_trailer,
};
use mod_abi::{
    ActionCtx, AiView, COMP_WRITE_REMOVE, COMP_WRITE_SET, CastCtx, CombatStepCtx, CompHeader,
    CompWriteHeader, DamageCtx, DamageMod, EffectCmds, LastingView, MAX_MOD_ACTION_PAYLOAD,
    ModeChangeCtx, MotionCtx, MotionOut, MoveActor, MoveMod, StatDelta, StatusEntry, TacticBids,
};
use sim_core::hooks::{
    AiTactic, CombatTickHook, CompRowRef, CompWrite, ComponentRowMut, ComponentTick, DamageHook,
    ModAction, ModeChangeHook, MotionHook, PendingModNotice, PowerEffect, SaberMove, SimV7Host,
    StatusEffect,
};

use crate::fault::ModFault;
use crate::flat::{Output, Put, Take};
use crate::guest::Guest;
use crate::validate::{HOOK_EXPORTS, hook};

/// The most running effects of the target that the damage hook receives.
/// The input and the output of the call then fit the I/O buffer.
const MOST_DAMAGE_EFFECTS: usize =
    (IO_BYTES - size_of::<DamageCtx>() - size_of::<DamageMod>()) / size_of::<LastingView>();

/// A loaded guest that several adapters use, and the faults of its calls.
#[derive(Clone)]
pub struct GuestHandle(Arc<Shared>);

struct Shared {
    guest: Mutex<Guest>,
    faults: AtomicU64,
    last_fault: Mutex<Option<ModFault>>,
    notices: Mutex<Vec<PendingModNotice>>,
}

impl GuestHandle {
    pub fn new(guest: Guest) -> GuestHandle {
        GuestHandle(Arc::new(Shared {
            guest: Mutex::new(guest),
            faults: AtomicU64::new(0),
            last_fault: Mutex::new(None),
            notices: Mutex::new(Vec::new()),
        }))
    }

    fn record_notices(&self, parsed: Vec<PendingModNotice>) {
        if parsed.is_empty() {
            return;
        }
        let mut queue = self
            .0
            .notices
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        queue.extend(parsed);
    }

    pub fn drain_notices(&self, out: &mut Vec<PendingModNotice>) {
        let mut queue = self
            .0
            .notices
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        out.append(&mut *queue);
    }

    /// Runs `f` with the guest, for a caller that needs `Guest` itself.
    pub fn with<R>(&self, f: impl FnOnce(&mut Guest) -> R) -> R {
        let mut guest = self
            .0
            .guest
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        f(&mut guest)
    }

    /// How many calls of this guest have faulted.
    pub fn faults(&self) -> u64 {
        self.0.faults.load(Ordering::Relaxed)
    }

    /// The fault of the last call that faulted.
    pub fn last_fault(&self) -> Option<ModFault> {
        self.0
            .last_fault
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    /// Calls the hook at `hook` in `HOOK_EXPORTS` with `input`, and sets
    /// `out` to what the guest wrote when the call succeeds and the output
    /// is valid. The input and the output are written straight into the
    /// guest's I/O buffer and read straight from it. On a fault `out` keeps
    /// its value and the fault is reported (`report`).
    fn run<O: Output>(&self, hook: usize, input: &impl Put, out: &mut O) {
        let result = self.with(|guest| {
            guest.call_at(
                hook,
                input.size(),
                out.size(),
                |input_bytes, output_bytes| {
                    input.put(input_bytes);
                    out.put(output_bytes);
                },
                |output_bytes| {
                    let written = O::take(output_bytes);
                    if written.valid() {
                        Ok(written)
                    } else {
                        Err(format!(
                            "`{}` wrote a list longer than its limit",
                            HOOK_EXPORTS[hook]
                        ))
                    }
                },
            )
        });
        match result {
            Ok(written) => *out = written.settled(),
            Err(fault) => self.report(fault),
        }
    }

    /// Calls the status hook once with `entries` and `out`, which have the
    /// same length of at most `MOST_STATUS_ENTRIES`. When the call succeeds,
    /// each entry's slot and each delta become what the guest wrote. The
    /// host never reads an entry's `bearer` or `reserved` back, nor any
    /// padding byte. On a fault both slices keep their values.
    fn run_status(&self, step: StatusStep, entries: &mut [StatusEntry], out: &mut [StatDelta]) {
        const ENTRY: usize = size_of::<StatusEntry>();
        const DELTA: usize = size_of::<StatDelta>();
        let count = entries.len();
        let deltas_at = count * ENTRY;
        let both = RefCell::new((entries, out));
        let result = self.with(|guest| {
            guest.call_at(
                hook::STATUS,
                step.size(),
                count * (ENTRY + DELTA),
                |input, output| {
                    let (entries, out) = &*both.borrow();
                    step.put(input);
                    let (entry_bytes, delta_bytes) = output.split_at_mut(deltas_at);
                    entries.put(entry_bytes);
                    out.put(delta_bytes);
                },
                |output| {
                    let (entries, out) = &mut *both.borrow_mut();
                    let (entry_bytes, delta_bytes) = output.split_at(deltas_at);
                    for (at, entry) in entries.iter_mut().enumerate() {
                        entry.slot = LastingView::take(&entry_bytes[at * ENTRY..]);
                    }
                    for (at, delta) in out.iter_mut().enumerate() {
                        *delta = StatDelta::take(&delta_bytes[at * DELTA..]);
                    }
                    Ok(())
                },
            )
        });
        if let Err(fault) = result {
            self.report(fault);
        }
    }

    /// Calls `kjk_component_tick` for one batch of rows (at most
    /// `most_component_rows(stride)`). Updates each row's bytes and `remove`
    /// flag and fills `deltas` on success; leaves both unchanged on fault.
    fn run_component_tick(
        &self,
        step: ComponentStep,
        rows: &mut [ComponentRowMut],
        deltas: &mut [StatDelta],
    ) {
        const HDR: usize = size_of::<ComponentRowHeader>();
        const DELTA: usize = size_of::<StatDelta>();
        let stride = usize::from(step.stride);
        let count = rows.len();
        let deltas_at = component_deltas_offset(count, stride);
        let base_out_len = deltas_at + count * DELTA;
        let both = RefCell::new((rows, deltas));
        let result = self.with(|guest| {
            let v4 = guest.abi_version() >= 4;
            let out_avail = IO_BYTES.saturating_sub(output_offset(step.size()));
            let output_len = if v4 {
                out_avail
                    .min(base_out_len + NOTICE_TRAILER_RESERVE)
                    .max(base_out_len)
            } else {
                base_out_len
            };
            guest.call_at(
                hook::COMPONENT_TICK,
                step.size(),
                output_len,
                |input, output| {
                    let (rows, deltas) = &*both.borrow();
                    step.put(input);
                    let (row_bytes, rest) = output.split_at_mut(deltas_at);
                    let delta_bytes = &mut rest[..count * DELTA];
                    let row_slot = HDR + stride;
                    for (at, row) in rows.iter().enumerate() {
                        let base = at * row_slot;
                        let len = row.bytes.len().min(stride);
                        let hdr = ComponentRowHeader {
                            entity: row.entity,
                            len: len as u16,
                            flags: 0,
                        };
                        hdr.put(&mut row_bytes[base..base + HDR]);
                        row_bytes[base + HDR..base + HDR + len].copy_from_slice(&row.bytes[..len]);
                    }
                    deltas.put(delta_bytes);
                },
                |output| {
                    let (rows, deltas) = &mut *both.borrow_mut();
                    let (row_bytes, rest) = output.split_at(deltas_at);
                    let delta_bytes = &rest[..count * DELTA];
                    let row_slot = HDR + stride;
                    for (at, row) in rows.iter_mut().enumerate() {
                        let base = at * row_slot;
                        let hdr = ComponentRowHeader::take(&row_bytes[base..base + HDR]);
                        if hdr.flags & COMP_FLAG_REMOVE != 0 {
                            row.remove = true;
                        } else {
                            let new_len = usize::from(hdr.len).min(stride);
                            row.bytes.clear();
                            row.bytes
                                .extend_from_slice(&row_bytes[base + HDR..base + HDR + new_len]);
                        }
                    }
                    for (at, delta) in deltas.iter_mut().enumerate() {
                        *delta = StatDelta::take(&delta_bytes[at * DELTA..]);
                    }
                    let mut parsed_notices = Vec::new();
                    if v4 && output.len() > base_out_len {
                        parse_notice_trailer(&output[base_out_len..], |seat, tag, payload| {
                            parsed_notices.push(PendingModNotice {
                                seat: (seat != NOTICE_SEAT_BROADCAST).then_some(seat),
                                tag,
                                payload: payload.to_vec(),
                            });
                        });
                    }
                    Ok(parsed_notices)
                },
            )
        });
        match result {
            Ok(parsed_notices) => self.record_notices(parsed_notices),
            Err(fault) => self.report(fault),
        }
    }

    /// Counts `fault` and keeps it as the last fault. The 1st, 10th, 100th,
    /// 1,000th fault of the guest, and so on at every power of 10, is
    /// printed to standard error with the mod's ID and the count. A mod
    /// that faults on every call therefore prints a few lines and not one
    /// line per call, and a new kind of fault that starts later is still
    /// seen.
    fn report(&self, fault: ModFault) {
        let count = self.0.faults.fetch_add(1, Ordering::Relaxed) + 1;
        if is_power_of_ten(count) {
            eprintln!(
                "{fault}. This is fault {count} of this mod. The next one printed is fault {}.",
                count * 10
            );
        }
        *self
            .0
            .last_fault
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(fault);
    }
}

/// Whether `count` is 1, 10, 100, 1,000 and so on.
fn is_power_of_ten(mut count: u64) -> bool {
    while count >= 10 && count.is_multiple_of(10) {
        count /= 10;
    }
    count == 1
}

/// An adapter: a struct that keeps a handle, and its constructor, which
/// refuses a guest that does not export the adapter's hook function.
macro_rules! adapter {
    ($(#[$doc:meta])* $name:ident, $hook:expr) => {
        $(#[$doc])*
        pub struct $name(GuestHandle);

        impl $name {
            /// The hook of `handle`'s guest. Refused when the guest does
            /// not export the hook function.
            pub fn new(handle: &GuestHandle) -> Result<$name, ModFault> {
                let export = HOOK_EXPORTS[$hook];
                handle.with(|guest| {
                    if guest.has_hook(export) {
                        Ok($name(handle.clone()))
                    } else {
                        Err(ModFault::invalid(
                            guest.mod_id(),
                            format!("it does not export the hook function `{export}`"),
                        ))
                    }
                })
            }
        }
    };
}

adapter!(
    /// A `DamageHook` that calls `kjk_on_damage`. The target's effects past
    /// the first `MOST_DAMAGE_EFFECTS` are left out of the input.
    WasmDamageHook,
    hook::DAMAGE
);
adapter!(
    /// A `StatusEffect` that calls `kjk_tick` once per step for every
    /// `MOST_STATUS_ENTRIES` entries, in order.
    WasmStatusEffect,
    hook::STATUS
);
adapter!(
    /// A `PowerEffect` that calls `kjk_apply`.
    WasmPowerEffect,
    hook::POWER
);
adapter!(
    /// An `AiTactic` that calls `kjk_score`.
    WasmAiTactic,
    hook::TACTIC
);
adapter!(
    /// A `SaberMove` that calls `kjk_eval_move`.
    WasmSaberMove,
    hook::SABER_MOVE
);
/// A `ModAction` that calls `kjk_on_action`, also supporting ABI v7 `"kjk_sim"`
/// queries and `SimCmd`s when invoked through `on_action_v7`.
pub struct WasmModAction {
    handle: GuestHandle,
    mod_index: u32,
}

impl WasmModAction {
    pub fn new(handle: &GuestHandle) -> Result<WasmModAction, ModFault> {
        Self::with_mod_index(handle, 0)
    }

    pub fn with_mod_index(handle: &GuestHandle, mod_index: u32) -> Result<WasmModAction, ModFault> {
        let export = HOOK_EXPORTS[hook::ACTION];
        handle.with(|guest| {
            if guest.has_hook(export) {
                Ok(WasmModAction {
                    handle: handle.clone(),
                    mod_index,
                })
            } else {
                Err(ModFault::invalid(
                    guest.mod_id(),
                    format!("it does not export the hook function `{export}`"),
                ))
            }
        })
    }
}

/// A `CombatTickHook` that calls `kjk_combat_tick(ctx_ptr, dt_ms)` under
/// `COMBAT_TICK_FUEL` (ABI v7).
pub struct WasmCombatTick {
    handle: GuestHandle,
    mod_index: u32,
}

impl WasmCombatTick {
    pub fn new(handle: &GuestHandle, mod_index: u32) -> Result<WasmCombatTick, ModFault> {
        let export = HOOK_EXPORTS[hook::COMBAT_TICK];
        handle.with(|guest| {
            if guest.has_hook(export) {
                Ok(WasmCombatTick {
                    handle: handle.clone(),
                    mod_index,
                })
            } else {
                Err(ModFault::invalid(
                    guest.mod_id(),
                    format!("it does not export the hook function `{export}`"),
                ))
            }
        })
    }
}

/// A `ModeChangeHook` that calls `kjk_on_mode_change(ctx_ptr, is_active)` (ABI v7).
pub struct WasmModeChange {
    handle: GuestHandle,
    mod_index: u32,
}

impl WasmModeChange {
    pub fn new(handle: &GuestHandle, mod_index: u32) -> Result<WasmModeChange, ModFault> {
        let export = HOOK_EXPORTS[hook::ON_MODE_CHANGE];
        handle.with(|guest| {
            if guest.has_hook(export) {
                Ok(WasmModeChange {
                    handle: handle.clone(),
                    mod_index,
                })
            } else {
                Err(ModFault::invalid(
                    guest.mod_id(),
                    format!("it does not export the hook function `{export}`"),
                ))
            }
        })
    }
}
adapter!(
    /// A `ComponentTick` that calls `kjk_component_tick` in batches fitting
    /// inside `IO_BYTES`.
    WasmComponentTick,
    hook::COMPONENT_TICK
);
adapter!(
    /// A `MotionHook` that calls `kjk_move_tick` in `Stage::MoveActors`.
    WasmMotionHook,
    hook::MOVE_TICK
);

/// Parses optional component writes (`0..=16`) and an optional ABI v4+
/// `NOTICE_TRAILER_MAGIC` block starting at `trailer`. Valid component write
/// counts are `0..=16`, so `NOTICE_TRAILER_MAGIC` at byte 0 unambiguously
/// marks a direct notice trailer with no preceding component writes.
fn parse_comp_writes_and_notices(
    trailer: &[u8],
    allow_writes: bool,
    allow_notices: bool,
) -> (Vec<CompWrite>, Vec<PendingModNotice>) {
    const WHDR: usize = size_of::<CompWriteHeader>();
    let mut parsed_writes = Vec::new();
    let mut pos = 0usize;
    let direct_notices =
        allow_notices && trailer.len() >= 4 && u32::take(&trailer[..4]) == NOTICE_TRAILER_MAGIC;
    if allow_writes && !direct_notices && trailer.len() >= 4 {
        let count = u32::take(&trailer[..4]) as usize;
        pos = 4;
        for _ in 0..count.min(16) {
            if pos + WHDR > trailer.len() {
                break;
            }
            let hdr = CompWriteHeader::take(&trailer[pos..pos + WHDR]);
            pos += WHDR;
            let len = usize::from(hdr.len);
            if pos + len > trailer.len() {
                break;
            }
            match hdr.op {
                COMP_WRITE_SET => {
                    parsed_writes.push(CompWrite::Set {
                        comp_index: hdr.comp_index,
                        bytes: trailer[pos..pos + len].to_vec(),
                    });
                }
                COMP_WRITE_REMOVE => {
                    parsed_writes.push(CompWrite::Remove {
                        comp_index: hdr.comp_index,
                    });
                }
                _ => {}
            }
            pos += align4(len);
        }
    }
    let mut parsed_notices = Vec::new();
    if allow_notices && pos < trailer.len() {
        parse_notice_trailer(&trailer[pos..], |seat, tag, payload| {
            parsed_notices.push(PendingModNotice {
                seat: (seat != NOTICE_SEAT_BROADCAST).then_some(seat),
                tag,
                payload: payload.to_vec(),
            });
        });
    }
    (parsed_writes, parsed_notices)
}

/// Packs read-only component rows into `out` as `CompHeader` + 4-byte-aligned
/// payload bytes, stopping before exceeding `budget` bytes. Returns how many
/// rows fit and the total bytes written.
fn pack_comp_rows(rows: &[CompRowRef<'_>], budget: usize) -> (usize, usize) {
    const HDR: usize = size_of::<CompHeader>();
    let mut used = 0usize;
    let mut count = 0usize;
    for row in rows {
        let need = HDR + align4(row.bytes.len());
        if used + need > budget {
            break;
        }
        used += need;
        count += 1;
    }
    (count, used)
}

fn write_comp_rows(rows: &[CompRowRef<'_>], count: usize, out: &mut [u8]) {
    const HDR: usize = size_of::<CompHeader>();
    let mut pos = 0usize;
    for row in &rows[..count] {
        let hdr = CompHeader {
            entity: row.entity,
            comp_index: row.comp_index,
            len: row.bytes.len() as u16,
        };
        hdr.put(&mut out[pos..pos + HDR]);
        pos += HDR;
        out[pos..pos + row.bytes.len()].copy_from_slice(row.bytes);
        pos += align4(row.bytes.len());
    }
}

impl DamageHook for WasmDamageHook {
    fn on_damage(&self, ev: &DamageCtx, target_effects: &[LastingView], acc: &mut DamageMod) {
        let mut writes = Vec::new();
        self.on_damage_with_components(ev, target_effects, &[], acc, &mut writes);
    }

    fn on_damage_with_components(
        &self,
        ev: &DamageCtx,
        target_effects: &[LastingView],
        comp_rows: &[CompRowRef<'_>],
        acc: &mut DamageMod,
        writes: &mut Vec<CompWrite>,
    ) {
        const CTX: usize = size_of::<DamageCtx>();
        const EFF: usize = size_of::<LastingView>();
        const MOD: usize = size_of::<DamageMod>();
        // Reserve output space for DamageMod, optional component writes, and ABI v4 notices.
        let want_trailer = 512usize + NOTICE_TRAILER_RESERVE;
        let max_effects = target_effects.len().min(MOST_DAMAGE_EFFECTS);
        let eff_bytes = max_effects * EFF;
        let comp_budget = IO_BYTES
            .saturating_sub(CTX + eff_bytes + MOD + 8)
            .min(if comp_rows.is_empty() { 0 } else { 1536 });
        let (comp_count, comp_bytes) = pack_comp_rows(comp_rows, comp_budget);
        let input_len = CTX + eff_bytes + comp_bytes;
        let out_avail = IO_BYTES.saturating_sub(output_offset(input_len));
        let output_len = out_avail.min(MOD + want_trailer).max(MOD);
        let ctx = DamageCtx {
            lasting_count: max_effects as u8,
            comp_count: comp_count as u8,
            ..*ev
        };
        let effects = &target_effects[..max_effects];
        let result = self.0.with(|guest| {
            let v4 = guest.abi_version() >= 4;
            guest.call_at(
                hook::DAMAGE,
                input_len,
                output_len,
                |input, output| {
                    ctx.put(&mut input[..CTX]);
                    effects.put(&mut input[CTX..CTX + eff_bytes]);
                    if comp_count > 0 {
                        write_comp_rows(comp_rows, comp_count, &mut input[CTX + eff_bytes..]);
                    }
                    acc.put(&mut output[..MOD]);
                },
                |output| {
                    let written = DamageMod::take(&output[..MOD]);
                    let (parsed_writes, parsed_notices) = if output.len() > MOD {
                        parse_comp_writes_and_notices(&output[MOD..], true, v4)
                    } else {
                        (Vec::new(), Vec::new())
                    };
                    Ok((written, parsed_writes, parsed_notices))
                },
            )
        });
        match result {
            Ok((written, parsed_writes, parsed_notices)) => {
                *acc = written.settled();
                writes.extend(parsed_writes);
                self.0.record_notices(parsed_notices);
            }
            Err(fault) => self.0.report(fault),
        }
    }

    fn drain_notices(&self, out: &mut Vec<PendingModNotice>) {
        self.0.drain_notices(out);
    }
}

impl StatusEffect for WasmStatusEffect {
    fn tick(&self, entry: &mut StatusEntry, now_ms: u64, dt_ms: u32, out: &mut StatDelta) {
        self.tick_all(
            now_ms,
            dt_ms,
            std::slice::from_mut(entry),
            std::slice::from_mut(out),
        );
    }

    fn tick_all(
        &self,
        now_ms: u64,
        dt_ms: u32,
        entries: &mut [StatusEntry],
        out: &mut [StatDelta],
    ) {
        let count = entries.len().min(out.len());
        let chunks = entries[..count]
            .chunks_mut(MOST_STATUS_ENTRIES)
            .zip(out[..count].chunks_mut(MOST_STATUS_ENTRIES));
        for (entries, out) in chunks {
            let step = StatusStep {
                now_ms,
                dt_ms,
                count: entries.len() as u32,
            };
            self.0.run_status(step, entries, out);
        }
    }
}

impl PowerEffect for WasmPowerEffect {
    fn apply(&self, ctx: &CastCtx, out: &mut EffectCmds) {
        self.0.run(hook::POWER, ctx, out);
    }
}

impl AiTactic for WasmAiTactic {
    fn score(&self, view: &AiView, out: &mut TacticBids) {
        self.0.run(hook::TACTIC, view, out);
    }
}

impl SaberMove for WasmSaberMove {
    fn eval_move(&self, actor: &MoveActor, out: &mut MoveMod) {
        self.0.run(hook::SABER_MOVE, actor, out);
    }

    fn eval_move_with_components(
        &self,
        actor: &MoveActor,
        comp_rows: &[CompRowRef<'_>],
        out: &mut MoveMod,
    ) {
        if comp_rows.is_empty() {
            self.eval_move(actor, out);
            return;
        }
        const ACT: usize = size_of::<MoveActor>();
        const MOD: usize = size_of::<MoveMod>();
        let budget = IO_BYTES.saturating_sub(ACT + MOD + 16);
        let (comp_count, comp_bytes) = pack_comp_rows(comp_rows, budget);
        let input_len = ACT + comp_bytes;
        let result = self.0.with(|guest| {
            guest.call_at(
                hook::SABER_MOVE,
                input_len,
                MOD,
                |input, output| {
                    actor.put(&mut input[..ACT]);
                    write_comp_rows(comp_rows, comp_count, &mut input[ACT..]);
                    out.put(output);
                },
                |output| Ok(MoveMod::take(output)),
            )
        });
        match result {
            Ok(written) => *out = written.settled(),
            Err(fault) => self.0.report(fault),
        }
    }
}

fn invoke_mod_action(
    handle: &GuestHandle,
    mod_index: u32,
    ctx: &ActionCtx,
    payload: &[u8],
    comp_rows: &[CompRowRef<'_>],
    out: &mut EffectCmds,
    comp_writes: &mut Vec<CompWrite>,
    host: Option<&mut dyn SimV7Host>,
) -> bool {
    const CTX: usize = size_of::<ActionCtx>();
    let slice = &payload[..payload.len().min(MAX_MOD_ACTION_PAYLOAD)];
    let ctx = ActionCtx {
        payload_len: slice.len() as u16,
        ..*ctx
    };
    let payload_padded = align4(slice.len());
    let base_in_len = CTX + payload_padded;
    let base_out_len = out.size();
    let result = handle.with(|guest| {
        let v4 = guest.abi_version() >= 4;
        let v5 = guest.abi_version() >= 5;
        let v7 = guest.abi_version() >= 7;
        let (comp_count, comp_bytes) = if !v5 || comp_rows.is_empty() {
            (0, 0)
        } else {
            let comp_budget = IO_BYTES
                .saturating_sub(base_in_len + base_out_len + 512 + NOTICE_TRAILER_RESERVE + 16)
                .min(1024);
            pack_comp_rows(comp_rows, comp_budget)
        };
        let in_len = if comp_count > 0 {
            base_in_len + comp_bytes
        } else {
            CTX + slice.len()
        };
        let out_avail = IO_BYTES.saturating_sub(output_offset(in_len));
        let trailer_cap = if v5 {
            512 + NOTICE_TRAILER_RESERVE
        } else if v4 {
            NOTICE_TRAILER_RESERVE
        } else {
            0
        };
        let output_len = out_avail.min(base_out_len + trailer_cap).max(base_out_len);
        let write_fn = |input: &mut [u8], output: &mut [u8]| {
            ctx.put(&mut input[..CTX]);
            input[CTX..CTX + slice.len()].copy_from_slice(slice);
            if comp_count > 0 {
                write_comp_rows(comp_rows, comp_count, &mut input[base_in_len..]);
            }
            out.put(&mut output[..base_out_len]);
        };
        let read_fn = |output: &[u8]| {
            let written = EffectCmds::take(&output[..base_out_len]);
            if !written.valid() {
                return Err(format!(
                    "`{}` wrote a list longer than its limit",
                    HOOK_EXPORTS[hook::ACTION]
                ));
            }
            let (parsed_writes, parsed_notices) = if output.len() > base_out_len {
                parse_comp_writes_and_notices(&output[base_out_len..], v5, v4)
            } else {
                (Vec::new(), Vec::new())
            };
            Ok((written, parsed_writes, parsed_notices))
        };
        if v7 && let Some(v7_host) = host {
            guest.call_at_v7(
                hook::ACTION,
                mod_index,
                v7_host,
                in_len,
                output_len,
                write_fn,
                read_fn,
            )
        } else {
            guest.call_at(hook::ACTION, in_len, output_len, write_fn, read_fn)
        }
    });
    match result {
        Ok((written, parsed_writes, parsed_notices)) => {
            *out = written.settled();
            comp_writes.extend(parsed_writes);
            handle.record_notices(parsed_notices);
            true
        }
        Err(fault) => {
            handle.report(fault);
            false
        }
    }
}

impl WasmModAction {
    fn invoke_action(
        &self,
        ctx: &ActionCtx,
        payload: &[u8],
        comp_rows: &[CompRowRef<'_>],
        out: &mut EffectCmds,
        comp_writes: &mut Vec<CompWrite>,
        host: Option<&mut dyn SimV7Host>,
    ) {
        let _ = invoke_mod_action(
            &self.handle,
            self.mod_index,
            ctx,
            payload,
            comp_rows,
            out,
            comp_writes,
            host,
        );
    }
}

impl ModAction for WasmModAction {
    fn on_action(&self, ctx: &ActionCtx, payload: &[u8], out: &mut EffectCmds) {
        let mut writes = Vec::new();
        self.invoke_action(ctx, payload, &[], out, &mut writes, None);
    }

    fn on_action_with_components(
        &self,
        ctx: &ActionCtx,
        payload: &[u8],
        comp_rows: &[CompRowRef<'_>],
        out: &mut EffectCmds,
        comp_writes: &mut Vec<CompWrite>,
    ) {
        self.invoke_action(ctx, payload, comp_rows, out, comp_writes, None);
    }

    fn on_action_v7(
        &self,
        ctx: &ActionCtx,
        payload: &[u8],
        comp_rows: &[CompRowRef<'_>],
        out: &mut EffectCmds,
        comp_writes: &mut Vec<CompWrite>,
        host: &mut dyn SimV7Host,
    ) {
        self.invoke_action(ctx, payload, comp_rows, out, comp_writes, Some(host));
    }

    fn drain_notices(&self, out: &mut Vec<PendingModNotice>) {
        self.handle.drain_notices(out);
    }
}

impl CombatTickHook for WasmCombatTick {
    fn combat_tick(&self, ctx: &CombatStepCtx, host: &mut dyn SimV7Host) {
        let result = self
            .handle
            .with(|guest| guest.call_combat_tick(self.mod_index, ctx, host));
        if let Err(fault) = result {
            self.handle.report(fault);
        }
    }
}

impl ModeChangeHook for WasmModeChange {
    fn on_mode_change(&self, ctx: &ModeChangeCtx, is_active: bool, host: &mut dyn SimV7Host) {
        let result = self
            .handle
            .with(|guest| guest.call_mode_change(self.mod_index, ctx, is_active, host));
        if let Err(fault) = result {
            self.handle.report(fault);
        }
    }
}

/// Bridges a mode-scoped [`combat_api::CombatWorld`] into the [`SimV7Host`]
/// interface used by WASM Sim ABI v7 guests.
struct CombatWorldSimV7Bridge<'a> {
    world: &'a mut dyn combat_api::CombatWorld,
    mod_index: u32,
}

impl SimV7Host for CombatWorldSimV7Bridge<'_> {
    fn is_paused(&self) -> bool {
        self.world.is_paused()
    }

    fn list_active_combatants(&self, out: &mut Vec<mod_abi::sim_v7::CombatantEntry>) {
        out.clear();
        out.extend_from_slice(self.world.combatants());
    }

    fn read_actor_summary(&self, entity_id: u32) -> Option<mod_abi::sim_v7::SimActorSummary> {
        self.world.actor_summary(entity_id)
    }

    fn read_combat_sheet(&self, entity_id: u32) -> Option<mod_abi::sim_v7::CombatSheetView> {
        self.world.combat_sheet(entity_id)
    }

    fn has_feat(&self, entity_id: u32, feat_row: u16) -> Option<bool> {
        self.world.has_feat(entity_id, feat_row)
    }

    fn has_power(&self, entity_id: u32, spell_row: u16) -> Option<bool> {
        self.world.has_power(entity_id, spell_row)
    }

    fn query_inventory_consumables(
        &self,
        entity_id: u32,
        kind_filter: u8,
        out: &mut Vec<mod_abi::sim_v7::ConsumableEntry>,
    ) {
        self.world.consumables(entity_id, kind_filter, out);
    }

    fn check_relation(&self, a: u32, b: u32) -> Option<i32> {
        self.world.relation(a, b)
    }

    fn has_los(&self, a: u32, b: u32) -> Option<bool> {
        self.world.has_los(a, b)
    }

    fn has_seen(&self, observer: u32, other: u32) -> Option<bool> {
        self.world.has_seen(observer, other)
    }

    fn distance_m(&self, a: u32, b: u32) -> Option<f32> {
        self.world.distance_m(a, b)
    }

    fn query_round_anim(
        &self,
        attacker: u32,
        target: u32,
        feat_row: u16,
        answer: u8,
        variant_seed: u8,
    ) -> Option<mod_abi::sim_v7::RoundAnimResult> {
        self.world
            .round_anim(attacker, target, feat_row, answer, variant_seed)
    }

    fn read_script_queue_head(&self, entity_id: u32) -> Option<mod_abi::sim_v7::ScriptQueueHead> {
        self.world.script_queue_head(entity_id)
    }

    fn read_component(
        &self,
        mod_index: u32,
        entity_id: u32,
        comp_index: u16,
    ) -> Result<Option<Vec<u8>>, i32> {
        if mod_index != self.mod_index {
            return Err(mod_abi::wasm::SIM_ERR_PERMISSION);
        }
        self.world
            .read_component_bytes(entity_id, comp_index)
            .map(|opt| opt.map(<[u8]>::to_vec))
    }

    fn write_component(
        &mut self,
        mod_index: u32,
        entity_id: u32,
        comp_index: u16,
        bytes: Option<&[u8]>,
    ) -> Result<(), i32> {
        if mod_index != self.mod_index {
            return Err(mod_abi::wasm::SIM_ERR_PERMISSION);
        }
        match bytes {
            Some(bytes) => self
                .world
                .write_component_bytes(entity_id, comp_index, bytes),
            None => self.world.remove_component(entity_id, comp_index),
        }
    }

    fn rng_next_u32(&mut self, _mod_index: u32) -> u32 {
        self.world.rng_next_u32()
    }

    fn read_mod_setting(
        &self,
        _mod_index: u32,
        key: &str,
    ) -> Option<sim_core::hooks::SimSettingValue> {
        self.world.setting(key).cloned()
    }

    fn may_command(&self, actor: u32) -> bool {
        self.world.may_command(actor)
    }

    fn emit_sim_cmd(
        &mut self,
        _mod_index: u32,
        cmd: sim_core::hooks::ValidatedSimCmd,
    ) -> Result<(), i32> {
        self.world.emit(cmd)
    }
}

/// Input tag for fixed 14-byte `use_consumable` payloads sent to `kjk_on_action`.
const WASM_USE_CONSUMABLE_TAG: u16 = 14;
/// Flag bit marking a consumable used from the inventory screen.
const WASM_USE_CONSUMABLE_FREE: u8 = 1 << 0;

/// A [`combat_api::CombatMode`] adapter wrapping a WASM Sim ABI v7 module.
///
/// Each call translates the simulation's [`combat_api::CombatWorld`] into the
/// guest's `"kjk_sim"` ABI v7 imports so WASM modes run through the same mode
/// dispatch path as native modes.
pub struct WasmCombatMode {
    handle: Option<GuestHandle>,
    mod_index: u32,
    description: combat_api::ModeDescription,
    has_combat_tick: bool,
    has_mode_change: bool,
    has_action: bool,
}

impl WasmCombatMode {
    /// Creates an adapter for `handle` at `mod_index` with the given metadata
    /// and declared ABI v7 mode hook exports.
    pub fn new(
        handle: GuestHandle,
        mod_index: u32,
        description: combat_api::ModeDescription,
        has_combat_tick: bool,
        has_mode_change: bool,
    ) -> Self {
        let has_action = handle.with(|guest| guest.has_hook(HOOK_EXPORTS[hook::ACTION]));
        Self {
            handle: Some(handle),
            mod_index,
            description,
            has_combat_tick,
            has_mode_change,
            has_action,
        }
    }

    /// Sets whether this mode forwards combat item use to `kjk_on_action`.
    pub fn with_action(mut self, has_action: bool) -> Self {
        self.has_action = has_action;
        self
    }

    /// Creates a disabled placeholder mode when guest instantiation fails.
    pub fn disabled(description: combat_api::ModeDescription) -> Self {
        Self {
            handle: None,
            mod_index: 0,
            description,
            has_combat_tick: false,
            has_mode_change: false,
            has_action: false,
        }
    }
}

impl combat_api::CombatMode for WasmCombatMode {
    fn description(&self) -> combat_api::ModeDescription {
        self.description.clone()
    }

    fn tick(&mut self, ctx: &CombatStepCtx, world: &mut dyn combat_api::CombatWorld) {
        if !self.has_combat_tick {
            return;
        }
        let Some(handle) = &self.handle else {
            return;
        };
        let mut bridge = CombatWorldSimV7Bridge {
            world,
            mod_index: self.mod_index,
        };
        let result = handle.with(|guest| guest.call_combat_tick(self.mod_index, ctx, &mut bridge));
        if let Err(fault) = result {
            handle.report(fault);
        }
    }

    fn on_use_item(
        &mut self,
        ctx: &ActionCtx,
        item: combat_api::UseItemRequest,
        world: &mut dyn combat_api::CombatWorld,
    ) -> bool {
        if !self.has_action {
            return false;
        }
        let Some(handle) = &self.handle else {
            return false;
        };
        let mut payload = [0u8; 14];
        payload[0] = item.kind;
        payload[1] = WASM_USE_CONSUMABLE_FREE;
        payload[2..6].copy_from_slice(&item.target.to_le_bytes());
        payload[6..10].copy_from_slice(&item.item_id.to_le_bytes());
        payload[10..14].copy_from_slice(&item.actor.to_le_bytes());
        let action_ctx = ActionCtx {
            tag: WASM_USE_CONSUMABLE_TAG,
            payload_len: payload.len() as u16,
            ..*ctx
        };
        let mut owned_rows: Vec<(u32, u16, Vec<u8>)> = Vec::new();
        for comp in &self.description.components {
            for &eid in &[ctx.actor, ctx.target] {
                if eid == mod_abi::NO_ID || (eid == ctx.target && ctx.target == ctx.actor) {
                    continue;
                }
                if let Ok(Some(bytes)) = world.read_component_bytes(eid, comp.local_index) {
                    owned_rows.push((eid, comp.local_index, bytes.to_vec()));
                }
            }
        }
        let comp_rows: Vec<CompRowRef<'_>> = owned_rows
            .iter()
            .map(|(entity, comp_index, bytes)| CompRowRef {
                entity: *entity,
                comp_index: *comp_index,
                bytes: bytes.as_slice(),
            })
            .collect();
        let mut out = EffectCmds::default();
        let mut comp_writes = Vec::new();
        let handled = {
            let mut bridge = CombatWorldSimV7Bridge {
                world,
                mod_index: self.mod_index,
            };
            invoke_mod_action(
                handle,
                self.mod_index,
                &action_ctx,
                &payload,
                &comp_rows,
                &mut out,
                &mut comp_writes,
                Some(&mut bridge),
            )
        };
        for write in &comp_writes {
            match write {
                CompWrite::Set { comp_index, bytes } => {
                    let _ = world.write_component_bytes(ctx.actor, *comp_index, bytes);
                }
                CompWrite::Remove { comp_index } => {
                    let _ = world.remove_component(ctx.actor, *comp_index);
                }
            }
        }
        handled
    }

    fn on_mode_change(
        &mut self,
        ctx: &ModeChangeCtx,
        is_active: bool,
        world: &mut dyn combat_api::CombatWorld,
    ) {
        if !self.has_mode_change {
            return;
        }
        let Some(handle) = &self.handle else {
            return;
        };
        let mut bridge = CombatWorldSimV7Bridge {
            world,
            mod_index: self.mod_index,
        };
        let result = handle
            .with(|guest| guest.call_mode_change(self.mod_index, ctx, is_active, &mut bridge));
        if let Err(fault) = result {
            handle.report(fault);
        }
    }
}

impl MotionHook for WasmMotionHook {
    fn on_motion(
        &self,
        ctx: &MotionCtx,
        predict: bool,
        comp_rows: &[CompRowRef<'_>],
        out: &mut MotionOut,
        comp_writes: &mut Vec<CompWrite>,
    ) {
        const CTX: usize = size_of::<MotionCtx>();
        const OUT: usize = size_of::<MotionOut>();
        let comp_budget = if comp_rows.is_empty() {
            0
        } else {
            IO_BYTES
                .saturating_sub(CTX + OUT + 512 + NOTICE_TRAILER_RESERVE + 16)
                .min(1024)
        };
        let (comp_count, comp_bytes) = pack_comp_rows(comp_rows, comp_budget);
        let ctx = MotionCtx {
            struct_size: CTX as u16,
            comp_offset: CTX as u16,
            comp_count: comp_count as u8,
            ..*ctx
        };
        let input_len = CTX + comp_bytes;
        let out_avail = IO_BYTES.saturating_sub(output_offset(input_len));
        let output_len = out_avail.clamp(OUT, OUT + 512 + NOTICE_TRAILER_RESERVE);
        // Every motion hook runs in isolation starting from a fresh default
        // output so one mod never observes or mutates another mod's output.
        let seed_out = MotionOut::default();
        let result = self.0.with(|guest| {
            if guest.abi_version() < 5 {
                return Err(ModFault::invalid(
                    guest.mod_id(),
                    format!(
                        "`{}` requires ABI version 5, got {}",
                        HOOK_EXPORTS[hook::MOVE_TICK],
                        guest.abi_version()
                    ),
                ));
            }
            guest.call_at(
                hook::MOVE_TICK,
                input_len,
                output_len,
                |input, output| {
                    ctx.put(&mut input[..CTX]);
                    if comp_count > 0 {
                        write_comp_rows(comp_rows, comp_count, &mut input[CTX..]);
                    }
                    seed_out.put(&mut output[..OUT]);
                },
                |output| {
                    let written = MotionOut::take(output);
                    let raw_writes_off = usize::from(written.writes_offset);
                    let writes_off = if raw_writes_off >= OUT
                        && raw_writes_off.is_multiple_of(4)
                        && raw_writes_off <= output.len()
                    {
                        raw_writes_off
                    } else {
                        OUT
                    };
                    let raw_notices_off = usize::from(written.notices_offset);
                    let (parsed_writes, parsed_notices) = if raw_notices_off >= writes_off
                        && raw_notices_off.is_multiple_of(4)
                        && raw_notices_off <= output.len()
                    {
                        let (w, _) = parse_comp_writes_and_notices(
                            &output[writes_off..raw_notices_off],
                            true,
                            false,
                        );
                        let (_, n) = parse_comp_writes_and_notices(
                            &output[raw_notices_off..],
                            false,
                            !predict,
                        );
                        (w, n)
                    } else if output.len() > writes_off {
                        // Drop notices during client prediction so they never pile up.
                        parse_comp_writes_and_notices(&output[writes_off..], true, !predict)
                    } else {
                        (Vec::new(), Vec::new())
                    };
                    Ok((written, parsed_writes, parsed_notices))
                },
            )
        });
        match result {
            Ok((written, parsed_writes, parsed_notices)) => {
                *out = written.settled();
                comp_writes.extend(parsed_writes);
                if !predict {
                    self.0.record_notices(parsed_notices);
                }
            }
            Err(fault) => {
                *out = MotionOut::default();
                self.0.report(fault);
            }
        }
    }

    fn drain_notices(&self, out: &mut Vec<PendingModNotice>) {
        self.0.drain_notices(out);
    }
}

impl ComponentTick for WasmComponentTick {
    fn tick_component(
        &self,
        now_ms: u64,
        dt_ms: u32,
        comp_index: u16,
        stride: u16,
        rows: &mut [ComponentRowMut],
        deltas: &mut [StatDelta],
    ) {
        let count = rows.len().min(deltas.len());
        let batch = most_component_rows(usize::from(stride)).max(1);
        for (row_chunk, delta_chunk) in rows[..count]
            .chunks_mut(batch)
            .zip(deltas[..count].chunks_mut(batch))
        {
            let step = ComponentStep {
                now_ms,
                dt_ms,
                comp_index,
                count: row_chunk.len() as u16,
                stride,
                reserved: 0,
                pad: 0,
            };
            self.0.run_component_tick(step, row_chunk, delta_chunk);
        }
    }

    fn drain_notices(&self, out: &mut Vec<PendingModNotice>) {
        self.0.drain_notices(out);
    }
}
