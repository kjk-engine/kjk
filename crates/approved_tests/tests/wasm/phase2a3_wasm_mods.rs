//! WASM mods in mod profiles, run in Wasmtime (`docs/WASM.md`,
//! `docs/MODS.md`). These tests need no game data. They are built only with
//! the cargo feature `wasm` of `approved_tests`, and the workflow
//! `wasm-determinism` runs them on Linux, Windows and macOS.
//!
//! Sith Bleed's lightsaber damage hook is Rust source in
//! `samples/mods/sith-bleed/wasm`. The test builds it with
//! `approved_tests::build_wasm`, which skips with a message where the
//! target `wasm32-unknown-unknown` is not installed. The probe group
//! `sith bleed` loads the same module through a real profile on a KOTOR 2
//! install.
//!
//! The other four hooks run end to end with the test guest `doubler` of
//! `crates/wasm_host/guests`, which offers all five hooks. A mod folder on
//! disk names it in its `[wasm]` section. The profile's loader
//! (`session::mod_hooks`) reads the folder and compiles the module, a level
//! carries the result, and a world built in that level runs the module's
//! hooks where the sim runs hooks. Each hook's result is compared with the
//! result of a native Rust copy of the guest's code.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use script_ncs::vm::ObjectId;
use sim::combat::effects::{Lasting, Modifies};
use sim::combat::saber::{Move, Style};
use sim::hooks::{
    AiSeen, AiTactic, AiView, CastCtx, CmdKind, DamageCtx, DamageHook, DamageMod, DeliveryKind,
    EffectCmd, EffectCmds, HookKey, HookList, Hooks, ModHooks, MoveActor, MoveMod, MoveSite,
    PowerEffect, SaberMove, SourceKind, StatDelta, StatusEffect, StatusEntry, TacticBid,
    TacticBids, best_bid, run_power,
};
use sim::script::{Cast, State};
use sim::{Level, SimWorld, Snapshot, StepReason, TickInput, step};
use wasm_host::{Guest, GuestHandle, Host, WasmDamageHook, validate};

/// The power's row of Sith Bleed on a clean KOTOR 2 install.
const ROW: u16 = 282;

/// The sample mod's module, built once per run, or `None` where it cannot be
/// built.
fn sith_bleed_bytes() -> Option<Vec<u8>> {
    approved_tests::sith_bleed_module(env!("CARGO_TARGET_TMPDIR"))
}

/// The module loaded with the init numbers `numbers`.
fn loaded(host: &Host, bytes: &[u8], numbers: &[f64]) -> GuestHandle {
    let validated = validate("sith-bleed", bytes).expect("the sample's module is valid");
    assert_eq!(validated.hooks(), ["kjk_on_damage", "kjk_component_tick"]);
    GuestHandle::new(Guest::load_with(host, &validated, numbers).expect("the module loads"))
}

/// The native copy of the hook, as `sith_bleed_probes` registers it.
fn native(bonus: u32, row: u16) -> impl DamageHook {
    approved_tests::sith_bleed_native(bonus, row)
}

/// A hit's inputs: how it was struck, its damage, the power rows of the
/// target's running effects, and the factor earlier hooks left.
type Hit = (DeliveryKind, i32, &'static [u16], u32);

const HITS: [Hit; 8] = [
    (DeliveryKind::Lightsaber, 1234, &[ROW], 1000),
    (DeliveryKind::Lightsaber, 1234, &[], 1000),
    (DeliveryKind::Lightsaber, 900, &[5, ROW, 9], 2000),
    (DeliveryKind::Lightsaber, 0, &[ROW - 1, ROW + 1], 1000),
    (DeliveryKind::Lightsaber, i32::MAX, &[ROW; 126], 4000),
    (DeliveryKind::Blaster, 1234, &[ROW], 1000),
    (DeliveryKind::Melee, 500, &[ROW], 1000),
    (DeliveryKind::None, 400, &[ROW], 1000),
];

/// The init numbers the module is loaded with: the rule `saber_bonus` and
/// the row, as the host passes them, and the bonus and the row the native
/// hook gets for the same numbers. A number the host did not find is NaN.
const NUMBERS: [([f64; 2], (u32, u16)); 3] = [
    ([10.0, 282.0], (10, ROW)),
    ([25.0, 5.0], (25, 5)),
    ([f64::NAN, f64::NAN], (0, u16::MAX)),
];

/// The outputs of the module's damage hook for every hit of `HITS` with
/// each of `NUMBERS`, as text, after checking each against the native hook.
fn outputs(host: &Host, bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut bleed_row = [0u8; 8];
    sim::hooks::write_u64_le(&mut bleed_row, 0, 47_000);
    let mut expired_row = [0u8; 8];
    sim::hooks::write_u64_le(&mut expired_row, 0, 32_000);
    for (numbers, (bonus, row)) in NUMBERS {
        let handle = loaded(host, bytes, &numbers);
        let wasm = WasmDamageHook::new(&handle).expect("the module exports the damage hook");
        let native = native(bonus, row);
        for (delivery, damage, spells, before) in HITS {
            let source = if delivery == DeliveryKind::None {
                SourceKind::Script
            } else {
                SourceKind::Weapon
            };
            let spell = if source == SourceKind::Script {
                spells.first().copied().unwrap_or(0)
            } else {
                0
            };
            let comp_bytes: Option<&[u8]> = if spells.contains(&row) {
                Some(&bleed_row)
            } else if !spells.is_empty() {
                Some(&expired_row)
            } else {
                None
            };
            let comp_rows: Vec<sim::hooks::CompRowRef<'_>> = comp_bytes
                .into_iter()
                .map(|bytes| sim::hooks::CompRowRef {
                    entity: 4,
                    comp_index: 0,
                    bytes,
                })
                .collect();
            let ctx = DamageCtx {
                now_ms: 40_000,
                attacker: 3,
                target: 4,
                damage,
                spell,
                source,
                delivery,
                damage_type: 1,
                lasting_count: 0,
                comp_count: comp_rows.len() as u8,
                reserved: 0,
                pad: 0,
            };
            let start = DamageMod {
                scale_permille: before,
                ..DamageMod::default()
            };
            let (mut from_wasm, mut from_native) = (start, start);
            let (mut wasm_writes, mut native_writes) = (Vec::new(), Vec::new());
            wasm.on_damage_with_components(&ctx, &[], &comp_rows, &mut from_wasm, &mut wasm_writes);
            native.on_damage_with_components(
                &ctx,
                &[],
                &comp_rows,
                &mut from_native,
                &mut native_writes,
            );
            // The host bounds a module's answer as the sim bounds every
            // hook's answer (`DamageMod::bounded`).
            from_native = from_native.bounded();
            assert_eq!(
                from_wasm, from_native,
                "numbers {numbers:?}, hit {delivery:?} {damage} {spells:?} {before}"
            );
            assert_eq!(
                wasm_writes, native_writes,
                "writes mismatch: numbers {numbers:?}, hit {delivery:?} {damage} {spells:?}"
            );
            let fuel = handle.with(|guest| guest.fuel_used());
            writeln!(
                out,
                "{numbers:?} {delivery:?} {damage} {} {before} -> {from_wasm:?} writes {} fuel {fuel}",
                spells.len(),
                wasm_writes.len()
            )
            .expect("a string takes any text");
        }
        assert_eq!(
            handle.faults(),
            0,
            "the module faulted: {:?}",
            handle.last_fault()
        );
    }
    out
}

/// Sith Bleed's module makes the same outputs as the native copy of its
/// hook for a fixed table of hits and init numbers. The outputs, the fuel
/// of each call and the module's bytes have pinned digests on every
/// system. The workflow `wasm-determinism` runs this on Linux, Windows and
/// macOS and compares the digests that it writes to `KJK_WASM_MOD_DIGESTS`.
/// (proposed 2026-12-05, awaiting approval)
#[test]
fn sith_bleed_module_matches_the_native_hook() {
    approved_tests::init_stage_plugins();
    const OUTPUTS: &str = "36d247d06fa9d9811759cc2b2cb8550a163997696bc75d670531da867500bd43";
    const BINARY: &str = "a507861ca71ebd6b3a1aef10cf89fa9f3d0f0336faefacefcfa19d7ec082c677";
    let Some(bytes) = sith_bleed_bytes() else {
        return;
    };
    let host = Host::with_cache(None).expect("the WASM engine");
    let outputs = outputs(&host, &bytes);
    let binary = blake3::hash(&bytes).to_hex().to_string();
    let digests = format!(
        "outputs {}\nbinary {binary}\n{outputs}",
        blake3::hash(outputs.as_bytes()).to_hex()
    );
    print!("{digests}");
    if let Ok(path) = std::env::var("KJK_WASM_MOD_DIGESTS") {
        std::fs::write(&path, &digests).expect("the digest file is written");
    }
    assert_eq!(
        blake3::hash(outputs.as_bytes()).to_hex().as_str(),
        OUTPUTS,
        "the outputs:\n{outputs}"
    );
    assert_eq!(
        binary,
        BINARY,
        "the module's bytes, {} of them",
        bytes.len()
    );
}

/// The bytes of the test guest `doubler`, built once per run, or `None`
/// where it cannot be built.
fn doubler_bytes() -> Option<Vec<u8>> {
    approved_tests::test_guest(env!("CARGO_TARGET_TMPDIR"), "doubler")
}

/// The manifest of the mod folder that names `doubler` as its module, with
/// all five hooks at priority 0.
const DOUBLER_MANIFEST: &str = "[mod]\nid = \"doubler\"\nname = \"Doubler\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.1\"\n\n[capabilities]\nwasm = true\n\n[wasm]\nmodule = \"doubler.wasm\"\n\n[wasm.hooks]\nkjk_on_damage = 0\nkjk_tick = 0\nkjk_apply = 0\nkjk_score = 0\nkjk_eval_move = 0\n";

/// The doubler's mod folder in the scratch folder `folder`, loaded as a
/// profile's loader loads it (`session::mod_hooks`): the manifest read, the
/// module file read inside the folder, the module checked against its
/// `[wasm.hooks]`, and compiled. The level is the arena with those mods.
fn doubler_level(folder: &Path, bytes: &[u8]) -> Level {
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder).expect("the mod's folder");
    std::fs::write(folder.join("mod.toml"), DOUBLER_MANIFEST).expect("the manifest");
    std::fs::write(folder.join("doubler.wasm"), bytes).expect("the module");
    let manifest = record::ModManifest::from_toml(DOUBLER_MANIFEST).expect("the manifest reads");
    let solved = record::SolvedMod {
        manifest,
        root: folder.to_path_buf(),
        profile_index: Some(0),
    };
    let mods = session::mod_hooks::wasm_mods(&[solved]).expect("the module reads");
    let loaded =
        session::mod_hooks::hooks_of(&rules::RuleBook::defaults(), &mods, &|_, _| None, [7; 32])
            .expect("the module loads");
    assert_eq!(loaded.wasm_count(), 1);
    approved_tests::arena().with_mods(Some(Arc::new(loaded) as Arc<dyn ModHooks>))
}

/// The key every hook of the doubler's mod has: priority 0 from
/// `[wasm.hooks]`, load index 0, entry 0.
const KEY: HookKey = HookKey {
    priority: 0,
    mod_index: 0,
    entry: 0,
};

/// A native copy of the doubler's status hook (`kjk_tick`).
struct NativeTick;

impl StatusEffect for NativeTick {
    fn tick_all(
        &self,
        now_ms: u64,
        dt_ms: u32,
        entries: &mut [StatusEntry],
        out: &mut [StatDelta],
    ) {
        for (entry, delta) in entries.iter_mut().zip(out) {
            let slot = &mut entry.slot;
            slot.amount = slot.amount.saturating_mul(2);
            delta.vitality -= 2 * dt_ms as i32;
            delta.force_points += (slot.third as i32).wrapping_add(entry.bearer as i32);
            slot.third = (now_ms % 100_000) as u32;
        }
    }
}

/// A native copy of the doubler's power hook (`kjk_apply`).
fn native_apply(ctx: &CastCtx, cmds: &mut EffectCmds) {
    for who in ctx.caught() {
        cmds.push(EffectCmd {
            amount: 2 * i32::from(ctx.row),
            damage_type: 1,
            ..EffectCmd::new(CmdKind::Damage, *who)
        });
    }
}

/// A native copy of the doubler's enemy tactic hook (`kjk_score`).
fn native_score(view: &AiView, bids: &mut TacticBids) {
    for seen in view.seen().iter().filter(|seen| seen.foe == 1) {
        if let Some(row) = seen.spells().first() {
            bids.push(TacticBid {
                score_permille: 2 * u32::from(seen.vitality_permille) + seen.spells_left_ms[0],
                row: *row,
                tag: seen.id as u16 | seen.statuses << 8,
            });
        }
    }
}

/// A native copy of the doubler's lightsaber move hook (`kjk_eval_move`).
fn native_move(actor: &MoveActor, factors: &mut MoveMod) {
    factors.damage_permille *= 2;
    factors.swing_time_permille = 900 + 10 * u32::from(actor.style) + u32::from(actor.stance_set);
    factors.block_cost_permille += u32::from(actor.saber_move);
}

/// The hook list with only `hook`, at the doubler's key.
fn listed<T: ?Sized>(hook: Box<T>) -> HookList<T> {
    let mut list = HookList::new();
    assert!(list.insert(KEY, hook).is_ok());
    list
}

/// `snapshot` with a running lasting effect of row 282 put on the first
/// four characters that fight: an Ability bonus of 2, an Ability bonus of
/// 3 and a Defence bonus of 1, one for each character in turn.
fn with_effects(mut snapshot: Snapshot) -> Snapshot {
    let now = snapshot.time_ms;
    let kinds = [
        (Modifies::Ability, 2),
        (Modifies::Ability, 3),
        (Modifies::Defence, 1),
    ];
    let fighters = snapshot
        .entities
        .iter_mut()
        .filter_map(|entity| entity.fighter.as_mut().map(|fighter| (entity.id, fighter)))
        .take(4);
    for (at, (id, fighter)) in fighters.enumerate() {
        let (modifies, amount) = kinds[at % kinds.len()];
        fighter.effects.lasting[0] = Some(Lasting {
            modifies,
            amount,
            of: 1,
            until: now + 60_000,
            spell: 282,
            by: id.0,
            id: 900 + at as u32,
            at: now,
            third: 0,
            subtype: Default::default(),
        });
    }
    snapshot
}

/// Steps `world` from `start` for `ticks` ticks with no input, and returns
/// the last snapshot.
fn stepped(world: &mut SimWorld, start: &Snapshot, ticks: u64) -> Snapshot {
    let rate = sim::TickRate::default();
    let mut last = start.clone();
    for tick in start.tick + 1..=start.tick + ticks {
        last = step(
            world,
            tick,
            &TickInput::default(),
            rate.msec(tick),
            StepReason::Authority,
        );
    }
    last
}

/// The status hook `kjk_tick` of a module that a mod profile loaded runs in
/// every step of a world built in the profile's level. Four characters with
/// a running lasting effect step for one second. The world ends exactly as a
/// world with a native copy of the hook ends, and not as a world with no
/// hooks. Every lasting effect's amount and third number changed, and the
/// characters lost vitality. A second world built in the same level gets
/// guests of its own and ends the same, also when the two step at the same
/// time on two threads. (proposed 2026-12-06, awaiting approval)
#[test]
fn profile_status_hook_runs_in_steps() {
    approved_tests::init_stage_plugins();
    let Some(bytes) = doubler_bytes() else {
        return;
    };
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("wasm-mods-doubler-tick");
    let level = doubler_level(&folder, &bytes);
    let setup = sim::determinism::Setup::pinned();
    let mut world = SimWorld::new(setup.world, level.clone()).expect("the arena");
    assert_eq!(world.hooks().status.keys().collect::<Vec<_>>(), [KEY]);
    let start = with_effects(world.snapshot());
    world.restore_from(&start, &level).expect("the same arena");
    let mut native = SimWorld::from_snapshot(&start, approved_tests::arena()).expect("the arena");
    native.set_hooks(Hooks {
        status: listed(Box::new(NativeTick) as Box<dyn StatusEffect>),
        ..Hooks::default()
    });
    let mut bare = SimWorld::from_snapshot(&start, approved_tests::arena()).expect("the arena");
    const TICKS: u64 = 125;
    let second = {
        let (start, level) = (start.clone(), level.clone());
        std::thread::spawn(move || {
            let mut world = SimWorld::from_snapshot(&start, level).expect("the arena");
            stepped(&mut world, &start, TICKS).hash()
        })
    };
    let wasm = stepped(&mut world, &start, TICKS);
    let native = stepped(&mut native, &start, TICKS);
    let bare = stepped(&mut bare, &start, TICKS);
    assert_eq!(wasm.hash(), native.hash(), "the module and the native copy");
    assert_ne!(wasm.hash(), bare.hash(), "the module and no hooks");
    assert_eq!(
        second.join().expect("the second world"),
        wasm.hash(),
        "a second world"
    );
    let effects = |snapshot: &Snapshot| -> Vec<(i16, u32, i32)> {
        snapshot
            .entities
            .iter()
            .filter_map(|entity| entity.fighter.as_ref())
            .filter_map(|fighter| {
                fighter.effects.lasting[0].map(|slot| (slot.amount, slot.third, fighter.hp))
            })
            .collect()
    };
    let (before, after) = (effects(&start), effects(&wasm));
    assert_eq!(before.len(), 4);
    assert_eq!(after.len(), 4);
    for ((amount, third, hp), (amount_after, third_after, hp_after)) in
        before.into_iter().zip(after)
    {
        assert!(
            amount_after != amount && third_after != third && hp_after < hp,
            "{amount} {third} {hp} -> {amount_after} {third_after} {hp_after}"
        );
    }
    let _ = std::fs::remove_dir_all(&folder);
}

/// The casts the power hooks see: row 282 by character 1 at character 2,
/// which caught characters 3 and 4, and row 9 by character 5 at character
/// 6, which caught character 6.
fn casts() -> Vec<Cast> {
    let cast = |row: u16, caster: u32, target: u32, caught: &[u32]| Cast {
        caster: ObjectId(caster),
        row,
        target: ObjectId(target),
        at: [0.0; 3],
        caught: caught.iter().map(|id| ObjectId(*id)).collect(),
        rolled: Vec::new(),
        area_effect: None,
        delivery: sim::script::CastDelivery::RealTime,
        from_item: false,
    };
    vec![cast(282, 1, 2, &[3, 4]), cast(9, 5, 6, &[6])]
}

/// What `run_power` makes of `hooks` on `casts()` at 4,000 ms: the effects
/// applied, each with its target, its caster, its end and its row.
fn applied(hooks: &HookList<dyn PowerEffect>) -> String {
    let mut state = State::default();
    run_power(hooks, &casts(), |_| true, &mut state, 4_000);
    format!(
        "{:?}",
        state
            .applied
            .iter()
            .map(|applied| (
                applied.target.0,
                applied.by.0,
                applied.effect.clone(),
                applied.until,
                applied.spell
            ))
            .collect::<Vec<_>>()
    )
}

/// A view of a chooser (character 1) that sees itself, an ally and three
/// foes. Two foes have running power rows, 282 and 9.
fn view() -> AiView {
    let seen = |id: u32, foe: u8, vitality_permille: u16, spells: &[(u16, u32)]| {
        let mut one = AiSeen {
            id,
            distance_m: id as f32,
            vitality_permille,
            foe,
            statuses: id as u16,
            ..AiSeen::default()
        };
        for (at, (row, left)) in spells.iter().enumerate() {
            one.spells[at] = *row;
            one.spells_left_ms[at] = *left;
        }
        one.spell_count = spells.len() as u16;
        one
    };
    let mut view = AiView {
        now_ms: 9_000,
        me: 1,
        target: 4,
        ..AiView::default()
    };
    let all = [
        seen(1, 0, 1000, &[]),
        seen(2, 0, 400, &[(282, 100)]),
        seen(3, 1, 300, &[(282, 250), (9, 10)]),
        seen(4, 1, 100, &[(9, 700)]),
        seen(5, 1, 900, &[]),
    ];
    view.seen[..all.len()].copy_from_slice(&all);
    view.seen_count = all.len() as u32;
    view
}

/// The power hook `kjk_apply`, the enemy tactic hook `kjk_score` and the
/// lightsaber move hook `kjk_eval_move` of a module that a mod profile
/// loaded are in the hook lists of a world built in the profile's level, at
/// the key its `[wasm.hooks]` gives. The sim's own code that runs each kind
/// of hook (`run_power`, `best_bid`, `MoveSite::eval`) makes the same of the
/// world's hooks as of a native copy of the guest's code. The power hook
/// deals damage to the characters each cast caught, the best bid is the
/// one for the foe with row 9 left for 700 ms, and every lightsaber move of
/// every style and stance set 0 to 3 gets the guest's factors.
/// (proposed 2026-12-06, awaiting approval)
#[test]
fn profile_power_tactic_and_move_hooks_run() {
    approved_tests::init_stage_plugins();
    let Some(bytes) = doubler_bytes() else {
        return;
    };
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("wasm-mods-doubler-others");
    let level = doubler_level(&folder, &bytes);
    let world = SimWorld::new(sim::determinism::Setup::pinned().world, level).expect("the arena");
    let hooks = world.hooks();
    for keys in [
        hooks.power.keys().collect::<Vec<_>>(),
        hooks.tactic.keys().collect(),
        hooks.saber_move.keys().collect(),
        hooks.damage.keys().collect(),
    ] {
        assert_eq!(keys, [KEY]);
    }

    let native = listed(Box::new(native_apply) as Box<dyn PowerEffect>);
    let from_module = applied(&hooks.power);
    assert_eq!(from_module, applied(&native));
    assert_eq!(from_module.matches("564").count(), 2, "{from_module}");

    let native = listed(Box::new(native_score) as Box<dyn AiTactic>);
    let any = |_: &TacticBid| true;
    let bid = best_bid(&hooks.tactic, &view(), &any);
    assert_eq!(bid, best_bid(&native, &view(), &any));
    assert_eq!(bid.map(|bid| (bid.row, bid.score_permille)), Some((9, 900)));

    let native = listed(Box::new(native_move) as Box<dyn SaberMove>);
    let no_unlocks = sim::combat::saber::styles::StyleUnlocks::new();
    let sites = [
        MoveSite {
            hooks: &hooks.saber_move,
            styles: &[],
            unlocks: &no_unlocks,
            input_ranges: &[],
            components: None,
        },
        MoveSite {
            hooks: &native,
            styles: &[],
            unlocks: &no_unlocks,
            input_ranges: &[],
            components: None,
        },
    ];
    let styles = [
        None,
        Some(Style::Fast),
        Some(Style::Medium),
        Some(Style::Strong),
        Some(Style::Dual),
        Some(Style::Staff),
    ];
    let mut moves = 0;
    for &saber_move in Move::ALL {
        for style in styles {
            for stance_set in 0..4 {
                let [module, native] =
                    sites.map(|site| site.eval(sim::SimId(3), style, stance_set, saber_move, 0));
                assert_eq!(module, native, "{saber_move:?} {style:?} {stance_set}");
                assert!(module.is_some_and(|factors| factors.damage_permille == 2000));
                moves += 1;
            }
        }
    }
    assert!(moves > 100, "{moves} moves");
    let _ = std::fs::remove_dir_all(&folder);
}
