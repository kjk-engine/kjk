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

use mod_abi::wasm::{IO_BYTES, MOST_STATUS_ENTRIES, StatusStep};
use mod_abi::{
    ActionCtx, AiView, CastCtx, DamageCtx, DamageMod, EffectCmds, LastingView,
    MAX_MOD_ACTION_PAYLOAD, MoveActor, MoveMod, StatDelta, StatusEntry, TacticBids,
};
use sim_core::hooks::{AiTactic, DamageHook, ModAction, PowerEffect, SaberMove, StatusEffect};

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
}

impl GuestHandle {
    pub fn new(guest: Guest) -> GuestHandle {
        GuestHandle(Arc::new(Shared {
            guest: Mutex::new(guest),
            faults: AtomicU64::new(0),
            last_fault: Mutex::new(None),
        }))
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
adapter!(
    /// A `ModAction` that calls `kjk_on_action`.
    WasmModAction,
    hook::ACTION
);

impl DamageHook for WasmDamageHook {
    fn on_damage(&self, ev: &DamageCtx, target_effects: &[LastingView], acc: &mut DamageMod) {
        let effects = &target_effects[..target_effects.len().min(MOST_DAMAGE_EFFECTS)];
        self.0.run(hook::DAMAGE, &(ev, effects), acc);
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
}

impl ModAction for WasmModAction {
    fn on_action(&self, ctx: &ActionCtx, payload: &[u8], out: &mut EffectCmds) {
        let slice = &payload[..payload.len().min(MAX_MOD_ACTION_PAYLOAD)];
        let ctx = ActionCtx {
            payload_len: slice.len() as u16,
            ..*ctx
        };
        self.0.run(hook::ACTION, &(&ctx, slice), out);
    }
}
