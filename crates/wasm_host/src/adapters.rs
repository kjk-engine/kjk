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
use std::time::Instant;

use mod_abi::campaign::{Name, PRICE_FUEL, PriceCtx, SYSTEM_DONE, SYSTEM_MORE, SystemCtx};
use mod_abi::interop::{EVENT_FUEL, put_event, put_upgrade};
use mod_abi::wasm::{
    COMP_FLAG_REMOVE, ComponentRowHeader, ComponentStep, EventCtx, IO_BYTES, MOST_STATUS_ENTRIES,
    NOTICE_SEAT_BROADCAST, NOTICE_TRAILER_MAGIC, NOTICE_TRAILER_RESERVE, SaveUpgradeCtx,
    StatusStep, align4, component_deltas_offset, most_component_rows, output_offset,
    parse_notice_trailer,
};
use mod_abi::{
    ActionCtx, AiView, COMP_WRITE_REMOVE, COMP_WRITE_SET, CastCtx, CombatStepCtx, CompHeader,
    CompWriteHeader, DamageCtx, DamageMod, EffectCmds, LastingView, MAX_MOD_ACTION_PAYLOAD,
    ModeChangeCtx, MotionCtx, MotionOut, MoveActor, MoveMod, NO_ID, StatDelta, StatusEntry,
    TacticBids,
};
use sim_core::cold_cx::{ColdCx, DeferredModEvent, SaveUpgradeHook};
use sim_core::costs::Meter;
use sim_core::events::{Actors, EventHook, Subscribed};
use sim_core::hooks::{
    AiTactic, CombatTickHook, CompRowRef, CompWrite, ComponentRowMut, ComponentTick, DamageHook,
    ModAction, ModeChangeHook, MotionHook, PendingModNotice, PowerEffect, SaberMove, SimV7Host,
    StatusEffect,
};

use sim_core::prices::{PriceAsk, PriceHook, PriceRow};
use sim_core::systems::{Called, Cursor, SystemHook, Work};

use crate::fault::ModFault;
use crate::flat::{Output, Put, Take};
use crate::guest::{CALL_FUEL, Guest};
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
    meter: Arc<Meter>,
    faults: AtomicU64,
    last_fault: Mutex<Option<ModFault>>,
    notices: Mutex<Vec<PendingModNotice>>,
}

impl GuestHandle {
    pub fn new(guest: Guest) -> GuestHandle {
        GuestHandle::metered(guest, Arc::default())
    }

    /// A handle whose calls `meter` counts. Several guests of one mod use one meter.
    pub fn metered(guest: Guest, meter: Arc<Meter>) -> GuestHandle {
        GuestHandle(Arc::new(Shared {
            guest: Mutex::new(guest),
            meter,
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
        let calls = guest.calls();
        let began = Instant::now();
        let out = f(&mut guest);
        let calls = guest.calls() - calls;
        if calls > 0 {
            let nanos = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
            self.0.meter.add(calls, guest.fuel_used(), nanos);
            if let Some((function, peak)) = guest.last_call() {
                self.0.meter.used(function, peak);
            }
        }
        out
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
    pub(crate) fn report(&self, fault: ModFault) {
        self.0.meter.fault();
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
        const CTX: usize = size_of::<ActionCtx>();
        let seat = match ctx.reserved & ActionCtx::CALLER_IN_CRAFT {
            0 => 0,
            _ => mod_abi::vehicle::ActionSeat::BYTES,
        };
        let slice = &payload[..payload.len().min(MAX_MOD_ACTION_PAYLOAD + seat)];
        let ctx = ActionCtx {
            payload_len: slice.len() as u16,
            ..*ctx
        };
        let payload_padded = align4(slice.len());
        let base_in_len = CTX + payload_padded;
        let base_out_len = out.size();
        let mod_index = self.mod_index;
        let result = self.handle.with(|guest| {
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
                self.handle.record_notices(parsed_notices);
            }
            Err(fault) => self.handle.report(fault),
        }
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

/// `kjk_on_event` for one entry of `[events.subscribe]`.
pub struct WasmEvents {
    handle: GuestHandle,
    mod_index: u32,
    subscribed: Arc<Subscribed>,
    nth: usize,
}

impl WasmEvents {
    /// The hook for the topic number `nth` of `subscribed`.
    pub fn new(
        handle: GuestHandle,
        mod_index: u32,
        subscribed: Arc<Subscribed>,
        nth: usize,
    ) -> Self {
        Self {
            handle,
            mod_index,
            subscribed,
            nth,
        }
    }
}

impl EventHook for WasmEvents {
    fn on_event(
        &self,
        event: &DeferredModEvent,
        wave: u16,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        let moment = cx.moment();
        let [first, second] = event.actors.map(|actor| actor.map_or(NO_ID, |id| id.0));
        let ctx = EventCtx {
            now_ms: moment.now_ms,
            tick: event.tick,
            emitter_mod_index: event.emitter_mod_index,
            sequence: event.sequence,
            topic_len: event.topic.len() as u16,
            payload_len: event.payload.len() as u16,
            wave,
            ..EventCtx::default()
        }
        .with_cell_actors(event.cell.0, [first, second]);
        let in_len = size_of::<EventCtx>() + event.topic.len() + event.payload.len();
        let result = self.handle.with(|guest| {
            let cold = (self.mod_index, &mut *cx);
            guest.call_cold(hook::ON_EVENT, cold, EVENT_FUEL, in_len, |input| {
                put_event(&ctx, event.topic.as_bytes(), &event.payload, input);
            })
        });
        result.map_err(|fault| {
            let why = fault.to_string();
            self.handle.report(fault);
            why
        })
    }

    fn wants(&self, mod_index: u32, event: &DeferredModEvent, who: &dyn Actors) -> bool {
        self.subscribed.is_with(self.nth, mod_index, event, who)
    }
}

/// `kjk_on_save_upgrade`.
pub struct WasmSaveUpgrade {
    handle: GuestHandle,
    mod_index: u32,
}

impl WasmSaveUpgrade {
    pub fn new(handle: GuestHandle, mod_index: u32) -> Self {
        Self { handle, mod_index }
    }
}

impl SaveUpgradeHook for WasmSaveUpgrade {
    fn on_save_upgrade(
        &self,
        from_schema: u32,
        to_schema: u32,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        let ctx = SaveUpgradeCtx {
            from_schema,
            to_schema,
            ..SaveUpgradeCtx::default()
        };
        let result = self.handle.with(|guest| {
            let cold = (self.mod_index, &mut *cx);
            let in_len = size_of::<SaveUpgradeCtx>();
            guest.call_cold(hook::SAVE_UPGRADE, cold, CALL_FUEL, in_len, |input| {
                put_upgrade(&ctx, input);
            })
        });
        result.map_err(|fault| {
            let why = fault.to_string();
            self.handle.report(fault);
            why
        })
    }
}

/// `kjk_system_tick` and `kjk_on_time_advance`.
pub struct WasmSystem {
    handle: GuestHandle,
    mod_index: u32,
}

impl WasmSystem {
    pub fn new(handle: GuestHandle, mod_index: u32) -> Self {
        Self { handle, mod_index }
    }
}

impl SystemHook for WasmSystem {
    fn run(&self, work: Work, cursor: Cursor, fuel: u64, cx: &mut ColdCx<'_>) -> Called {
        let moment = cx.moment();
        let (hook, skipped_s) = match work {
            Work::Period => (hook::SYSTEM_TICK, 0),
            Work::Skip { seconds } => (hook::TIME_ADVANCE, seconds),
        };
        let ctx = SystemCtx {
            now_ms: moment.now_ms,
            campaign_ms: moment.campaign_ms,
            tick: moment.tick,
            skipped_s,
            cursor,
            ..SystemCtx::default()
        };
        let (more, fuel) = self.handle.with(|guest| {
            let cold = (self.mod_index, &mut *cx);
            let more = guest.call_cold_with(
                hook,
                cold,
                fuel,
                (SystemCtx::BYTES, size_of::<Cursor>()),
                |input| ctx.put(input),
                |status, output| match status {
                    SYSTEM_DONE => Some(None),
                    SYSTEM_MORE => Some(output.try_into().ok()),
                    _ => None,
                },
            );
            (more, guest.fuel_used())
        });
        let more = more.map_err(|fault| {
            let why = fault.to_string();
            self.handle.report(fault);
            why
        });
        Called { fuel, more }
    }
}

/// `kjk_price_quote`.
pub struct WasmPrices {
    handle: GuestHandle,
    mod_index: u32,
}

impl WasmPrices {
    pub fn new(handle: GuestHandle, mod_index: u32) -> Self {
        Self { handle, mod_index }
    }
}

impl PriceHook for WasmPrices {
    fn quote(
        &self,
        ask: PriceAsk,
        rows: &mut [PriceRow],
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        const ROW: usize = mod_abi::campaign::PriceRow::BYTES;
        let moment = cx.moment();
        let ctx = PriceCtx {
            now_ms: moment.now_ms,
            campaign_ms: moment.campaign_ms,
            store: ask.store.0,
            trader: ask.trader.0,
            is_buying: u32::from(ask.is_buying),
            rows: rows.len() as u32,
            ..PriceCtx::default()
        };
        let in_len = PriceCtx::BYTES + rows.len() * ROW;
        let result = self.handle.with(|guest| {
            let cold = (self.mod_index, &mut *cx);
            guest.call_cold_with(
                hook::PRICE_QUOTE,
                cold,
                PRICE_FUEL,
                (in_len, rows.len() * 4),
                |input| {
                    let (head, of_rows) = input.split_at_mut(PriceCtx::BYTES);
                    ctx.put(head);
                    for (row, out) in rows.iter().zip(of_rows.as_chunks_mut::<ROW>().0) {
                        let row = mod_abi::campaign::PriceRow {
                            template: Name::new(&row.template).unwrap_or(Name::EMPTY),
                            cost: row.cost,
                            price: row.price,
                            count: row.count,
                            reserved: 0,
                        };
                        row.put(out);
                    }
                },
                |status, output| (status == 0).then(|| output.to_vec()),
            )
        });
        match result {
            Ok(prices) => {
                for (row, price) in rows.iter_mut().zip(prices.as_chunks::<4>().0) {
                    row.price = u32::from_le_bytes(*price);
                }
                Ok(())
            }
            Err(fault) => {
                let why = fault.to_string();
                self.handle.report(fault);
                Err(why)
            }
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
