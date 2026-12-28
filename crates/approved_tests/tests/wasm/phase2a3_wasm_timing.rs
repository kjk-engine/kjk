//! The step time of a world with mod hooks, native and as WASM guests
//! (`docs/wasm-host-findings.md`). It needs no game data, so the workflow
//! `wasm-determinism` runs it on Linux, Windows and macOS.
//!
//! All three scenes use the proving ground with 40 and with 160 characters
//! (`sim_probes::timing::crowd`). Every character starts with one lasting effect
//! that changes nothing.
//! - In the status scene the creatures are neutral. A status hook runs
//!   once for each character in each step. It adds the step's milliseconds
//!   to the effect's third number. The WASM guest is
//!   `crates/wasm_host/guests/tally`, and the native hook is a closure that
//!   does the same.
//! - In the fight scene with Sith Bleed's damage hook, the creatures are
//!   hostile Jedi who attack the four players with lightsabers. The damage
//!   hook is Sith Bleed's module from `samples/mods/sith-bleed/wasm` and
//!   its native copy. The lasting effect has Sith Bleed's power row, so
//!   every lightsaber hit deals 10% more damage.
//! - In the fight scene with a lightsaber move hook, the same hostile Jedi
//!   attack the four players with lightsabers. The move hook is the test
//!   guest `crates/wasm_host/guests/doubler` (`kjk_eval_move`) and its
//!   native copy. Unlike the other four hook sites, the lightsaber move
//!   hook also runs during prediction ticks, so this scene measures its
//!   cost inside the 50-tick client rewind as well.
//!
//! The tests assert that the hook ran at least once, and that the native
//! hook and the guest end with the same hash. For the lightsaber move hook,
//! the test also asserts that the hook ran during both authority steps and
//! rewind prediction steps. In the status and move-hook scenes the tests
//! assert that the native hook ends with another hash than the unhooked
//! run. In the Sith Bleed fight scene the four players are immortal and all
//! four can reach 1 vitality point in both runs over 10 seconds, so the
//! final hash is not required to differ from the unhooked run. They never
//! fail on a time. Without `KJK_WASM_TIMING` each scene runs one short run
//! as that check. With `KJK_WASM_TIMING` set to a file, each runs the full
//! measurement, prints its table and appends the table to the file. The
//! workflow sets the file to the job's summary. The hook's calls are
//! counted in a run of their own, so that the timed native hook does no
//! more than the guest does.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sim::determinism::pilot;
use sim::hooks::{
    DamageCtx, DamageHook, DamageMod, HookKey, HookList, Hooks, LastingView, MoveActor, MoveMod,
    SaberMove, StatDelta, StatusEffect,
};
use sim::{SimWorld, TickRate};
use sim_probes::timing::{Case, Input, Scene, WARM_UP_SECONDS, crowd, header, rows, time};
use wasm_host::{
    Guest, GuestHandle, Host, WasmDamageHook, WasmSaberMove, WasmStatusEffect, validate,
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

/// A hook list with only `hook`, at `KEY`.
fn listed<H: ?Sized>(hook: Box<H>) -> HookList<H> {
    let mut list = HookList::new();
    list.insert(KEY, hook).expect("an empty list takes a hook");
    list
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
/// `native` counts its calls in its argument when it has one.
struct Hooked<'a> {
    title: &'a str,
    fight: bool,
    row: u16,
    /// Whether the hooked run must end with another hash than the unhooked
    /// run. True for the status scene, where every slot's third number grows
    /// each step, and for the lightsaber move scene, where swing timing
    /// changes. False for Sith Bleed's damage hook in the fight scene, where
    /// the four immortal players can all reach 1 vitality point in both runs
    /// over 10 seconds.
    changes_end: bool,
    /// Whether this kind of hook also runs during a rewind's prediction
    /// steps. True for the lightsaber move hook, and false for the status
    /// and damage hooks.
    runs_in_rewind: bool,
    native: &'a dyn Fn(Option<Arc<AtomicU64>>) -> Hooks,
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
        let input = |tick: u64| pilot(PILOT, tick, 4);
        let world = || SimWorld::from_snapshot(&start, level.clone()).expect("the crowd's world");
        let scene = Scene {
            level: &level,
            start: &start,
            world: &world,
            rate,
            input: Input::ByTick(&input),
            ticks,
            rewind: REWIND,
        };
        let none = Hooks::default;
        let native = || (hooked.native)(None);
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
        let calls = Arc::new(AtomicU64::new(0));
        let counted = || (hooked.native)(Some(calls.clone()));
        let counting = [Case {
            name: "native hook, counted",
            hooks: &counted,
        }];
        let check = time(&scene, &counting, 1);
        let steps = u64::from(rate.hz()) * WARM_UP_SECONDS + ticks;
        let total = calls.load(Ordering::Relaxed);
        let (authority, rewind) = if hooked.runs_in_rewind {
            // Count authority calls in a second un-timed pass with no rewind
            // so the timed runs carry no atomic counter overhead.
            let authority_calls = Arc::new(AtomicU64::new(0));
            let counted_authority = || (hooked.native)(Some(authority_calls.clone()));
            let no_rewind = Scene { rewind: 0, ..scene };
            let counting_authority = [Case {
                name: "native hook, authority only",
                hooks: &counted_authority,
            }];
            let authority_check = time(&no_rewind, &counting_authority, 1);
            assert_eq!(
                timed[1].end, authority_check[0].end,
                "skipping the rewind changes nothing in the authority steps"
            );
            let authority = authority_calls.load(Ordering::Relaxed);
            let rewind = total
                .checked_sub(authority)
                .expect("a run with a rewind makes at least as many calls as one without");
            (authority, rewind)
        } else {
            // A rewind's steps are predictions, and a prediction runs neither
            // status nor damage hooks (`world::harm::hurt` returns at once),
            // so only the authority's steps, the warm-up's included, are
            // counted.
            (total, 0)
        };
        let summary = if hooked.runs_in_rewind {
            format!(
                "With {count} characters, the hook ran {authority} times across {steps} authority steps ({:.2} per step) and {rewind} times across {REWIND} rewind steps ({:.2} per step)",
                authority as f64 / steps as f64,
                rewind as f64 / REWIND as f64
            )
        } else {
            format!(
                "{count} characters: {:.2} hook calls in a step of the authority",
                authority as f64 / steps as f64
            )
        };
        assert!(authority > 0, "{summary}: the hook ran on the authority");
        if hooked.runs_in_rewind {
            assert!(rewind > 0, "{summary}: the hook ran during the rewind");
        }
        if hooked.changes_end {
            assert_ne!(
                timed[0].end, timed[1].end,
                "{summary}: the native hook changes the world"
            );
        }
        assert_eq!(
            timed[1].end, timed[2].end,
            "{summary}: the native hook and the guest end alike"
        );
        assert_eq!(
            timed[1].end, check[0].end,
            "{summary}: counting the calls changes nothing"
        );
        let handle = hooked.handle;
        assert_eq!(
            handle.faults(),
            0,
            "the guest faulted: {:?}",
            handle.last_fault()
        );
        table.push_str(&rows(count as usize, &timed));
        calls_per_step.push(summary);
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
/// the WASM guest `tally`, the hook runs at least once and the two end with
/// the same hash. With `KJK_WASM_TIMING` set, the step and
/// rewind times are printed and appended to the file it names.
/// (proposed 2026-12-05, awaiting approval)
#[test]
fn status_hook_step_time() {
    approved_tests::init_stage_plugins();
    let Some(handle) = guest("tally") else {
        return;
    };
    let native = |calls: Option<Arc<AtomicU64>>| {
        let tally = move |slot: &mut LastingView, dt_ms: u32, _: &mut StatDelta| {
            if let Some(calls) = &calls {
                calls.fetch_add(1, Ordering::Relaxed);
            }
            slot.third = slot.third.wrapping_add(dt_ms);
        };
        Hooks {
            status: listed(Box::new(tally) as Box<dyn StatusEffect>),
            ..Hooks::default()
        }
    };
    let wasm = || {
        let hook = WasmStatusEffect::new(&handle).expect("the guest exports `kjk_tick`");
        Hooks {
            status: listed(Box::new(hook) as Box<dyn StatusEffect>),
            ..Hooks::default()
        }
    };
    measure(&Hooked {
        title: "Status hook on every character",
        fight: false,
        row: 0,
        changes_end: true,
        runs_in_rewind: false,
        native: &native,
        wasm: &wasm,
        handle: &handle,
    });
}

/// The fight scene with Sith Bleed's damage hook: native and as the mod's
/// WASM module, the hook runs at least once and the two end with the same
/// hash. With `KJK_WASM_TIMING` set, the step and rewind
/// times are printed and appended to the file it names.
/// (proposed 2026-12-05, awaiting approval)
#[test]
fn sith_bleed_fight_step_time() {
    approved_tests::init_stage_plugins();
    let Some(bytes) = approved_tests::sith_bleed_module(env!("CARGO_TARGET_TMPDIR")) else {
        return;
    };
    let handle = loaded(
        "sith-bleed",
        &bytes,
        &[f64::from(BLEED_BONUS), f64::from(BLEED_ROW)],
    );
    let native = |calls: Option<Arc<AtomicU64>>| {
        let bleed = approved_tests::sith_bleed_native(BLEED_BONUS, BLEED_ROW);
        let hook: Box<dyn DamageHook> = match calls {
            None => Box::new(bleed),
            Some(calls) => Box::new(
                move |ev: &DamageCtx, effects: &[LastingView], acc: &mut DamageMod| {
                    calls.fetch_add(1, Ordering::Relaxed);
                    bleed.on_damage(ev, effects, acc);
                },
            ),
        };
        Hooks {
            damage: listed(hook),
            ..Hooks::default()
        }
    };
    let wasm = || {
        let hook = WasmDamageHook::new(&handle).expect("the module exports `kjk_on_damage`");
        Hooks {
            damage: listed(Box::new(hook) as Box<dyn DamageHook>),
            ..Hooks::default()
        }
    };
    measure(&Hooked {
        title: "Sith Bleed's damage hook in a lightsaber fight",
        fight: true,
        row: BLEED_ROW,
        changes_end: false,
        runs_in_rewind: false,
        native: &native,
        wasm: &wasm,
        handle: &handle,
    });
}

/// The fight scene with a lightsaber move hook: native and as the WASM
/// guest `doubler` (`kjk_eval_move`). Unlike the other four hook sites, the
/// lightsaber move hook runs during prediction ticks as well, so this test
/// asserts that the hook runs in both authority steps and the 50-tick
/// client rewind, changes the end hash relative to an unhooked run, and
/// ends with the same hash natively and in WASM. With `KJK_WASM_TIMING`
/// set, the step and rewind times are printed and appended to the file it
/// names. (proposed 2026-12-06, awaiting approval)
#[test]
fn saber_move_hook_rewind_time() {
    approved_tests::init_stage_plugins();
    let Some(handle) = guest("doubler") else {
        return;
    };
    let eval = |actor: &MoveActor, factors: &mut MoveMod| {
        factors.damage_permille *= 2;
        factors.swing_time_permille =
            900 + 10 * u32::from(actor.style) + u32::from(actor.stance_set);
        factors.block_cost_permille += u32::from(actor.saber_move);
    };
    let native = |calls: Option<Arc<AtomicU64>>| {
        let hook: Box<dyn SaberMove> = match calls {
            None => Box::new(eval),
            Some(calls) => Box::new(move |actor: &MoveActor, factors: &mut MoveMod| {
                calls.fetch_add(1, Ordering::Relaxed);
                eval(actor, factors);
            }),
        };
        let mut hooks = Hooks::default();
        hooks
            .saber_move
            .insert(KEY, hook)
            .expect("an empty list takes a hook");
        hooks
    };
    let wasm = || {
        let hook = WasmSaberMove::new(&handle).expect("the guest exports `kjk_eval_move`");
        let mut hooks = Hooks::default();
        hooks
            .saber_move
            .insert(KEY, Box::new(hook) as Box<dyn SaberMove>)
            .expect("an empty list takes a hook");
        hooks
    };
    measure(&Hooked {
        title: "Lightsaber move hook in a lightsaber fight and rewind",
        fight: true,
        row: 0,
        changes_end: true,
        runs_in_rewind: true,
        native: &native,
        wasm: &wasm,
        handle: &handle,
    });
}
