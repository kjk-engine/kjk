//! The hook traits implemented by calls into a guest.
//!
//! Each adapter keeps a `GuestHandle` and names one hook function. Its trait
//! method makes one `Guest::call` through `GuestHandle::run`. A fault leaves
//! the hook's output as it was before the call, so the sim goes on as if the
//! hook had not run.
//!
//! The hook traits take `&self`, so a handle keeps its guest behind a
//! `Mutex`. The sim calls the hooks from one thread, so the lock is never
//! contended. Several adapters of one module use one handle.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mod_abi::wasm::{
    EXPORT_DAMAGE, EXPORT_POWER, EXPORT_SABER_MOVE, EXPORT_STATUS, EXPORT_TACTIC, IO_BYTES,
    output_offset,
};
use mod_abi::{
    AiView, CastCtx, DamageCtx, DamageMod, EffectCmds, LastingView, MoveActor, MoveMod, StatDelta,
    TacticBids,
};
use sim_core::hooks::{AiTactic, DamageHook, PowerEffect, SaberMove, StatusEffect};

use crate::fault::ModFault;
use crate::flat::{Output, Put};
use crate::guest::Guest;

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

    /// Calls `export` with `input`, and sets `out` to what the guest wrote
    /// when the call succeeds and the output is valid. On a fault `out`
    /// keeps its value. The first fault of a guest is printed to standard
    /// error with the mod's ID. Later faults are counted.
    fn run<O: Output>(&self, export: &str, input: &impl Put, out: &mut O) {
        let mut io = [0u8; IO_BYTES];
        let in_len = input.size();
        let out_at = output_offset(in_len);
        let out_len = out.size();
        let (input_bytes, output_bytes) = io.split_at_mut(out_at);
        let output_bytes = &mut output_bytes[..out_len];
        input.put(&mut input_bytes[..in_len]);
        out.put(output_bytes);
        let result = self.with(|guest| {
            guest
                .call(export, &input_bytes[..in_len], output_bytes)
                .and_then(|_| {
                    let written = O::take(output_bytes);
                    if written.valid() {
                        Ok(written)
                    } else {
                        Err(ModFault::bad_output(
                            guest.mod_id(),
                            format!("`{export}` wrote a list longer than its limit"),
                        ))
                    }
                })
        });
        match result {
            Ok(written) => *out = written,
            Err(fault) => self.report(fault),
        }
    }

    fn report(&self, fault: ModFault) {
        if self.0.faults.fetch_add(1, Ordering::Relaxed) == 0 {
            eprintln!("{fault}. Later faults of this mod are counted and not printed.");
        }
        *self
            .0
            .last_fault
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(fault);
    }
}

/// An adapter: a struct that keeps a handle, and its constructor, which
/// refuses a guest that does not export the adapter's hook function.
macro_rules! adapter {
    ($(#[$doc:meta])* $name:ident, $export:expr) => {
        $(#[$doc])*
        pub struct $name(GuestHandle);

        impl $name {
            /// The hook of `handle`'s guest. Refused when the guest does
            /// not export the hook function.
            pub fn new(handle: &GuestHandle) -> Result<$name, ModFault> {
                handle.with(|guest| {
                    if guest.has_hook($export) {
                        Ok($name(handle.clone()))
                    } else {
                        Err(ModFault::invalid(
                            guest.mod_id(),
                            format!("it does not export the hook function `{}`", $export),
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
    EXPORT_DAMAGE
);
adapter!(
    /// A `StatusEffect` that calls `kjk_tick`.
    WasmStatusEffect,
    EXPORT_STATUS
);
adapter!(
    /// A `PowerEffect` that calls `kjk_apply`.
    WasmPowerEffect,
    EXPORT_POWER
);
adapter!(
    /// An `AiTactic` that calls `kjk_score`.
    WasmAiTactic,
    EXPORT_TACTIC
);
adapter!(
    /// A `SaberMove` that calls `kjk_eval_move`.
    WasmSaberMove,
    EXPORT_SABER_MOVE
);

impl DamageHook for WasmDamageHook {
    fn on_damage(&self, ev: &DamageCtx, target_effects: &[LastingView], acc: &mut DamageMod) {
        let effects = &target_effects[..target_effects.len().min(MOST_DAMAGE_EFFECTS)];
        self.0.run(EXPORT_DAMAGE, &(ev, effects), acc);
    }
}

impl StatusEffect for WasmStatusEffect {
    fn tick(&self, slot: &mut LastingView, dt_ms: u32, out: &mut StatDelta) {
        let mut both = (*slot, *out);
        self.0.run(EXPORT_STATUS, &dt_ms, &mut both);
        (*slot, *out) = both;
    }
}

impl PowerEffect for WasmPowerEffect {
    fn apply(&self, ctx: &CastCtx, out: &mut EffectCmds) {
        self.0.run(EXPORT_POWER, ctx, out);
    }
}

impl AiTactic for WasmAiTactic {
    fn score(&self, view: &AiView, out: &mut TacticBids) {
        self.0.run(EXPORT_TACTIC, view, out);
    }
}

impl SaberMove for WasmSaberMove {
    fn eval_move(&self, actor: &MoveActor, out: &mut MoveMod) {
        self.0.run(EXPORT_SABER_MOVE, actor, out);
    }
}
