//! The step time of a world with mod hooks, native and as WASM guests
//! (`docs/wasm-host-findings.md`). It needs no game data, so the workflow
//! `wasm-determinism` runs it on Linux, Windows and macOS.
//!
//! Both scenes are the proving ground with 40 and with 160 characters
//! (`sim::timing::crowd`). Every character starts with one lasting effect
//! that changes nothing.
//! - In the status scene the creatures are neutral. A status hook runs
//!   once for each character in each step. It adds the step's milliseconds
//!   to the effect's third number. The WASM guest is
//!   `crates/wasm_host/guests/tally`, and the native hook is a closure that
//!   does the same.
//! - In the fight scene the creatures are hostile Jedi who attack the four
//!   players with lightsabers. The damage hook is Sith Bleed's: its module
//!   from `samples/mods/sith-bleed/wasm`, and its native copy. The lasting
//!   effect has Sith Bleed's power row, so every lightsaber hit deals 10%
//!   more damage.
//!
//! The tests assert only that the native hook and the guest end with the
//! same hash, and that the hash differs from the scene's with no hooks. They
//! never fail on a time. Without `KJK_WASM_TIMING` each scene runs one short
//! run as that check. With `KJK_WASM_TIMING` set to a file, each runs the
//! full measurement, prints its table and appends the table to the file.
//! The workflow sets the file to the job's summary.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use sim::determinism::pilot;
use sim::hooks::{
    DamageCtx, DamageHook, DamageMod, DeliveryKind, HookKey, Hooks, LastingView, SourceKind,
    StatDelta,
};
use sim::timing::{Case, Scene, crowd, header, rows, time};
use sim::{SimWorld, Snapshot, TickRate};
use wasm_host::{
    Guest, GuestHandle, Host, STEP_ALLOWANCE, WasmDamageHook, WasmStatusEffect, validate,
};

/// The character counts measured: the 4 players and the creatures.
const COUNTS: [u32; 2] = [40, 160];

/// The ticks a rewind steps again.
const REWIND: u64 = 50;

/// How long each run is (seconds of sim time) and how many runs there are:
/// the full measurement, and the short check without `KJK_WASM_TIMING`.
const FULL: (u64, usize) = (10, 7);
const SHORT: (u64, usize) = (3, 1);

/// The pilot's seed, as `kjk sim rates` uses it.
const PILOT: u64 = 7;

/// Sith Bleed's power row on a clean KOTOR 2 install, and its lightsaber
/// bonus in percent: the init numbers its module is loaded with.
const BLEED_ROW: u16 = 282;
const BLEED_BONUS: u32 = 10;

/// The first hook key of a mod loaded first.
const KEY: HookKey = HookKey {
    priority: 0,
    mod_index: 0,
    entry: 0,
};

/// Hooks with `status` as the one status hook, or `damage` as the one
/// damage hook.
fn one_hook(
    status: Option<Box<dyn sim::hooks::StatusEffect>>,
    damage: Option<Box<dyn DamageHook>>,
) -> Hooks {
    let mut hooks = Hooks::default();
    if let Some(hook) = status {
        hooks
            .status
            .insert(KEY, hook)
            .expect("an empty list takes a hook");
    }
    if let Some(hook) = damage {
        hooks
            .damage
            .insert(KEY, hook)
            .expect("an empty list takes a hook");
    }
    hooks
}

/// A validated, loaded module.
fn loaded(name: &str, bytes: &[u8], numbers: &[f64]) -> GuestHandle {
    let host = Host::with_cache(None).expect("the WASM engine");
    let validated = validate(name, bytes).expect("the module is valid");
    GuestHandle::new(Guest::load_with(&host, &validated, numbers).expect("the module loads"))
}

/// The test guest `name`, loaded, or `None` where it cannot be built.
fn guest(name: &str) -> Option<GuestHandle> {
    let bytes = approved_tests::test_guest(env!("CARGO_TARGET_TMPDIR"), name)?;
    Some(loaded(name, &bytes, &[]))
}

/// The three cases of a scene: no hooks, the native hook, and the guest.
/// `native` counts its calls in its argument.
struct Hooked<'a> {
    title: &'a str,
    fight: bool,
    row: u16,
    native: &'a dyn Fn(Arc<AtomicU64>) -> Hooks,
    wasm: &'a dyn Fn() -> Hooks,
    handle: &'a GuestHandle,
}

/// Steps `hooked`'s scene at each of `COUNTS` with its three cases, checks
/// the end hashes, and prints the table, which it appends to the file
/// `KJK_WASM_TIMING` names.
fn measure(hooked: &Hooked) {
    let file = std::env::var("KJK_WASM_TIMING").ok();
    let (seconds, runs) = if file.is_some() { FULL } else { SHORT };
    let rate = TickRate::default();
    let ticks = u64::from(rate.hz()) * seconds;
    let mut table = format!(
        "### {} ({}, {} Hz, {ticks} ticks a run, median of {runs} runs)\n\n{}",
        hooked.title,
        std::env::consts::OS,
        rate.hz(),
        header(REWIND)
    );
    let mut calls_per_step = Vec::new();
    for count in COUNTS {
        let (level, start) = crowd(count, hooked.fight, hooked.row);
        let input = |last: &Snapshot| pilot(PILOT, last.tick + 1, 4);
        let world = || SimWorld::from_snapshot(&start, level.clone()).expect("the crowd's world");
        let scene = Scene {
            level: &level,
            start: &start,
            world: &world,
            rate,
            input: &input,
            ticks,
            rewind: REWIND,
        };
        let calls = Arc::new(AtomicU64::new(0));
        let none = Hooks::default;
        let native = || (hooked.native)(calls.clone());
        let cases = [
            Case {
                name: "no hooks",
                hooks: &none,
            },
            Case {
                name: "native hook",
                hooks: &native,
            },
            Case {
                name: "WASM hook",
                hooks: hooked.wasm,
            },
        ];
        let timed = time(&scene, &cases, runs);
        // A rewind's steps are predictions, and a prediction runs neither
        // kind of hook (`world::harm::hurt` returns at once), so only the
        // authority's steps are counted.
        let steps = runs as u64 * ticks;
        let calls = format!(
            "{count} characters: {:.2} hook calls in a step of the authority",
            calls.load(Ordering::Relaxed) as f64 / steps as f64
        );
        assert_eq!(
            timed[1].end, timed[2].end,
            "{calls}: the native hook and the guest end alike"
        );
        assert_ne!(
            timed[0].end, timed[1].end,
            "{calls}: the hooks changed the scene"
        );
        let handle = hooked.handle;
        assert_eq!(
            handle.faults(),
            0,
            "the guest faulted: {:?}",
            handle.last_fault()
        );
        table.push_str(&rows(count as usize, &timed));
        calls_per_step.push(calls);
    }
    let table = format!("{table}\n{}.\n\n", calls_per_step.join(". "));
    print!("{table}");
    if let Some(file) = file {
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)
            .and_then(|mut out| out.write_all(table.as_bytes()))
            .expect("the timing file is written");
    }
}

/// The status scene with a status hook on every character: native and as
/// the WASM guest `tally`, the two end with the same hash, which differs
/// from the scene's with no hooks. With `KJK_WASM_TIMING` set, the step and
/// rewind times are printed and appended to the file it names.
/// (proposed 2026-12-05, awaiting approval)
#[test]
fn status_hook_step_time() {
    let Some(handle) = guest("tally") else {
        return;
    };
    let native = |calls: Arc<AtomicU64>| {
        let tally = move |slot: &mut LastingView, dt_ms: u32, _: &mut StatDelta| {
            calls.fetch_add(1, Ordering::Relaxed);
            slot.third = slot.third.wrapping_add(dt_ms);
        };
        one_hook(Some(Box::new(tally)), None)
    };
    let wasm = || {
        let hook = WasmStatusEffect::new(&handle).expect("the guest exports `kjk_tick`");
        one_hook(Some(Box::new(hook)), None)
    };
    measure(&Hooked {
        title: "Status hook on every character",
        fight: false,
        row: 0,
        native: &native,
        wasm: &wasm,
        handle: &handle,
    });
}

/// The fight scene with Sith Bleed's damage hook: native and as the mod's
/// WASM module, the two end with the same hash, which differs from the
/// scene's with no hooks. With `KJK_WASM_TIMING` set, the step and rewind
/// times are printed and appended to the file it names.
/// (proposed 2026-12-05, awaiting approval)
#[test]
fn sith_bleed_fight_step_time() {
    let Some(bytes) = approved_tests::sith_bleed_module(env!("CARGO_TARGET_TMPDIR")) else {
        return;
    };
    let handle = loaded(
        "sith-bleed",
        &bytes,
        &[f64::from(BLEED_BONUS), f64::from(BLEED_ROW)],
    );
    let native = |calls: Arc<AtomicU64>| {
        let bleed = approved_tests::sith_bleed_native(BLEED_BONUS, BLEED_ROW);
        let counted = move |ev: &DamageCtx, effects: &[LastingView], acc: &mut DamageMod| {
            calls.fetch_add(1, Ordering::Relaxed);
            bleed.on_damage(ev, effects, acc);
        };
        one_hook(None, Some(Box::new(counted)))
    };
    let wasm = || {
        let hook = WasmDamageHook::new(&handle).expect("the module exports `kjk_on_damage`");
        one_hook(None, Some(Box::new(hook)))
    };
    measure(&Hooked {
        title: "Sith Bleed's damage hook in a lightsaber fight",
        fight: true,
        row: BLEED_ROW,
        native: &native,
        wasm: &wasm,
        handle: &handle,
    });
}

/// A step in which a mod's calls take longer than `STEP_ALLOWANCE` is
/// counted once, and a step with one call is not. The looping guest's calls
/// each run until their fuel runs out. A slow step calls it until its calls
/// have taken twice the allowance on the test's own clock. The count changes no
/// output: every call of the looping guest leaves its output as it was.
/// (proposed 2026-12-05, awaiting approval)
#[test]
fn slow_steps_are_counted() {
    let Some(handle) = guest("spin") else {
        return;
    };
    let hook = WasmDamageHook::new(&handle).expect("the looping guest's damage hook");
    let ctx = DamageCtx {
        now_ms: 40_000,
        attacker: 3,
        target: 4,
        damage: 100,
        source: SourceKind::Weapon,
        delivery: DeliveryKind::Lightsaber,
        damage_type: 1,
    };
    let call = || {
        let mut acc = DamageMod::default();
        let started = Instant::now();
        hook.on_damage(&ctx, &[], &mut acc);
        assert_eq!(acc, DamageMod::default(), "the output is left as it was");
        started.elapsed()
    };
    for (slow, over) in [(true, 1), (false, 1), (true, 2)] {
        let mut took = call();
        while slow && took <= 2 * STEP_ALLOWANCE {
            took += call();
        }
        handle.end_step();
        assert_eq!(handle.steps_over(), over, "after a slow step: {slow}");
    }
}
