//! PR 5.8: the animation and combat mode switch fixes of PARITY-FIXES.md.
//!
//! - R9: a character that walks or runs keeps its walk or run when a blow or
//!   a shot meets it. The Classic mode draws no hit, parry or dodge clip over
//!   it, and the sim gives it no guard or hurt clip either.
//! - R11: a character with a melee weapon or a rifle drawn walks and runs
//!   with its weapon's own walk and run clips (`walkss`, `runss` and so on).
//!   A model without those clips falls back to the plain walk and run. In
//!   KOTOR a character with a rifle or a heavy weapon walks and runs with the
//!   rifle clips whether the weapon is drawn or not.
//! - R17: a character is injured while its hit points are below 20% of its
//!   maximum. An injured character walks and runs with the injured clips,
//!   in stealth and with any weapon drawn too. An appearance can turn the
//!   injured clips off. The party leader walks and runs plainly while the
//!   camera looks through its eyes.
//! - R21: leaving the Classic mode forgets the clips the Classic mode chose.
//!   A switch between the two combat modes ends a roll under way, and a
//!   character can roll again after it leaves the Classic mode.
//!
//! The game's own blending of these clips is probed by
//! `kjk_game::gait_probes`, which needs `--features rig`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use session::odyssey_anim::{
    AnimationRigMode, OdysseyActorState, OdysseyAnimRuntime, OdysseyClipCatalog, select_base_clip,
};
use sim::action::Action;
use sim::combat::sheet::Sheet;
use sim::ground_nav::{CombatExchange, CombatExchangeKind, WeaponGripStyle};
use sim::hooks::{
    CombatStepCtx, CombatTickHook, HookKey, Hooks, ModHooks, SimCmdPlayCombatExchange,
    SimCmdSetNavGoal, SimModeSpec, SimV7Host, ValidatedSimCmd, exchange_flags, nav_flags, sim_cmd,
};
use sim::motion::{Anim, MotionState, motion_flags};
use sim::script::effects::blows;
use sim::{
    Command, LocomotionMode, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput, WorldConfig,
    step,
};

const DT_MS: u32 = 16;
/// How fast a character runs in the Classic mode (metres a second).
const RUN_MPS: f32 = 4.0;
/// How fast a character walks in the Classic mode (metres a second).
const WALK_MPS: f32 = 1.2;

// ============================================================================
// The clips the Classic mode picks
// ============================================================================

/// The clip `select_base_clip` picks for `state` from `catalog`, or
/// "no clip".
fn base_clip(state: &OdysseyActorState, catalog: &OdysseyClipCatalog) -> String {
    select_base_clip(state, catalog).map_or_else(|| "no clip".to_string(), |clip| clip.clip)
}

/// A character that moves at `speed_mps`, running at the run's speed and
/// walking below it, with `hp_ratio` of its maximum hit points.
fn mover(speed_mps: f32, hp_ratio: f32) -> OdysseyActorState {
    OdysseyActorState {
        speed_mps,
        running: speed_mps >= RUN_MPS,
        hp_ratio,
        ..OdysseyActorState::default()
    }
}

/// A humanoid with 19% of its hit points runs, walks and stands with the
/// injured clips (`runinj`, `walkinj`, `pauseinj`). With 21% it runs with
/// the plain run. The injured run comes first in stealth and with a rifle
/// drawn. An appearance that turns the injured clips off runs plainly. The
/// party leader runs plainly while the camera looks through its eyes, as
/// KOTOR's leader does in its free-look camera, but it still stands with the
/// injured stand.
#[test]
fn humanoid_injured_clips_start_below_a_fifth_of_the_hit_points() {
    approved_tests::init_stage_plugins();
    let catalog = OdysseyClipCatalog::humanoid_supermodel(true);
    let rifle = |state: OdysseyActorState| OdysseyActorState {
        grip: WeaponGripStyle::Rifle,
        weapon_drawn: true,
        ..state
    };
    let cases = [
        ("running at 19%", mover(RUN_MPS, 0.19), "runinj"),
        ("running at 21%", mover(RUN_MPS, 0.21), "run"),
        ("walking at 19%", mover(WALK_MPS, 0.19), "walkinj"),
        ("standing at 19%", mover(0.0, 0.19), "pauseinj"),
        (
            "running at 19% with the injured clips off",
            OdysseyActorState {
                injured_anim_off: true,
                ..mover(RUN_MPS, 0.19)
            },
            "run",
        ),
        (
            "running at 19% in stealth",
            OdysseyActorState {
                stealth: true,
                ..mover(RUN_MPS, 0.19)
            },
            "runinj",
        ),
        (
            "running at 19% with a rifle drawn",
            rifle(mover(RUN_MPS, 0.19)),
            "runinj",
        ),
        (
            "running at 21% with a rifle drawn",
            rifle(mover(RUN_MPS, 0.21)),
            "runrf",
        ),
        (
            "running at 19% in the first-person camera",
            OdysseyActorState {
                free_look: true,
                ..mover(RUN_MPS, 0.19)
            },
            "run",
        ),
        (
            "standing at 19% in the first-person camera",
            OdysseyActorState {
                free_look: true,
                ..mover(0.0, 0.19)
            },
            "pauseinj",
        ),
    ];
    for (what, state, clip) in cases {
        assert_eq!(base_clip(&state, &catalog), clip, "a humanoid {what}");
    }
}

/// An injured creature walks with `cwalkinj` and runs with its plain run
/// `crun`, as KOTOR's creatures do. A healthy creature walks with `cwalk`.
#[test]
fn creature_injured_walk_and_run() {
    approved_tests::init_stage_plugins();
    let catalog =
        OdysseyClipCatalog::from_names(["cpause1", "cwalk", "cwalkinj", "crun", "creadyr"]);
    let creature = |state: OdysseyActorState| OdysseyActorState {
        is_creature: true,
        grip: WeaponGripStyle::Creature,
        ..state
    };
    let cases = [
        ("walking at 19%", mover(WALK_MPS, 0.19), "cwalkinj"),
        ("running at 19%", mover(RUN_MPS, 0.19), "crun"),
        ("walking at 21%", mover(WALK_MPS, 0.21), "cwalk"),
    ];
    for (what, state, clip) in cases {
        assert_eq!(
            base_clip(&creature(state), &catalog),
            clip,
            "a creature {what}"
        );
    }
}

/// A character in a fight walks and runs with the clips of the weapon in
/// its hands, as KOTOR's `CSWCAnimBase::MapAnimation` picks them. A model
/// without the weapon's own clips walks and runs plainly. In KOTOR a
/// character whose weapon is away still walks and runs with the rifle clips
/// when it holds a rifle or a heavy weapon, and walks and runs plainly with
/// any other weapon. In KOTOR 2 a character whose weapon is away walks and
/// runs plainly whatever it holds.
#[test]
fn weapon_walks_and_runs() {
    approved_tests::init_stage_plugins();
    let full = OdysseyClipCatalog::from_names([
        "pause1", "walk", "run", "walkss", "runss", "walkds", "runds", "walkst", "runst", "walkrf",
        "runrf",
    ]);
    let plain = OdysseyClipCatalog::humanoid_supermodel(true);
    let cases = [
        (WeaponGripStyle::SingleSaber, "walkss", "runss"),
        (WeaponGripStyle::SingleMelee, "walkss", "runss"),
        (WeaponGripStyle::DualSaber, "walkds", "runds"),
        (WeaponGripStyle::DualMelee, "walkds", "runds"),
        (WeaponGripStyle::DoubleSaber, "walkst", "runst"),
        (WeaponGripStyle::DoubleBladed, "walkst", "runst"),
        (WeaponGripStyle::Rifle, "walkrf", "runrf"),
        (WeaponGripStyle::HeavyWeapon, "walkrf", "runrf"),
        (WeaponGripStyle::SinglePistol, "walk", "run"),
        (WeaponGripStyle::DualPistol, "walk", "run"),
        (WeaponGripStyle::StunBaton, "walk", "run"),
        (WeaponGripStyle::Unarmed, "walk", "run"),
    ];
    for (grip, walk, run) in cases {
        for (speed, own, bare) in [(WALK_MPS, walk, "walk"), (RUN_MPS, run, "run")] {
            let fighting = OdysseyActorState {
                grip,
                in_combat: true,
                ..mover(speed, 1.0)
            };
            let away = OdysseyActorState {
                grip,
                ..mover(speed, 1.0)
            };
            let fallback = if plain.has(own) { own } else { bare };
            assert_eq!(base_clip(&fighting, &full), own, "{grip:?} at {speed} m/s");
            assert_eq!(
                base_clip(&fighting, &plain),
                fallback,
                "{grip:?} at {speed} m/s without the weapon's clips"
            );
            let rifle = matches!(grip, WeaponGripStyle::Rifle | WeaponGripStyle::HeavyWeapon);
            assert_eq!(
                base_clip(&away, &full),
                if rifle { own } else { bare },
                "{grip:?} at {speed} m/s, weapon away in KOTOR"
            );
            let away_tsl = OdysseyActorState {
                is_k1: false,
                ..away
            };
            assert_eq!(
                base_clip(&away_tsl, &full),
                bare,
                "{grip:?} at {speed} m/s, weapon away in KOTOR 2"
            );
        }
    }
}

// ============================================================================
// A defender that moves (R9)
// ============================================================================

/// A Sith's blow meets a defender with a short sword. The Classic mode draws
/// the exchange's reaction clip on the defender while it stands still. While
/// it walks or runs, it keeps its walk or run, as KOTOR shows a reaction
/// only on a character whose current clip loops.
#[test]
fn moving_defender_keeps_its_walk_or_run_clip() {
    approved_tests::init_stage_plugins();
    let catalog = OdysseyClipCatalog::humanoid_supermodel(true);
    let (attacker, defender) = (SimId(1), SimId(2));
    let exchange = CombatExchange {
        exchange_id: 4,
        attacker,
        defender: Some(defender),
        kind: CombatExchangeKind::MeleeStrike,
        attacker_grip: WeaponGripStyle::SingleMelee,
        defender_grip: WeaponGripStyle::SingleMelee,
        swing_row: 1,
        answer_row: 1,
        start_tick: 60,
        start_ms: 960,
        hit_ms: 250,
        duration_ms: 1500,
        flags: exchange_flags::ANSWER_HURT,
        bolt_style: 0,
        bolt_color: 0,
    };
    let mut runtime = OdysseyAnimRuntime::new(false, true);
    let cases = [
        ("running", RUN_MPS, Some("run")),
        ("walking", WALK_MPS, Some("walk")),
        ("standing", 0.0, None),
    ];
    for (what, speed, gait) in cases {
        let state = OdysseyActorState {
            entity_id: defender,
            grip: WeaponGripStyle::SingleMelee,
            in_combat: true,
            ..mover(speed, 1.0)
        };
        let clip = runtime
            .resolve_actor_clip(
                &state,
                std::slice::from_ref(&exchange),
                &catalog,
                &BTreeMap::new(),
                1200,
            )
            .expect("a clip");
        match gait {
            Some(gait) => {
                assert_eq!(clip.clip, gait, "a {what} defender keeps its gait");
                assert_eq!(clip.exchange_id, None, "a {what} defender");
            }
            None => assert_eq!(
                clip.exchange_id,
                Some(4),
                "a {what} defender plays the exchange's clip {}",
                clip.clip
            ),
        }
    }
}

/// The sim gives a defender that runs no hurt clip when an exchange meets
/// it. A defender that stands still gets the exchange's hurt clip.
#[test]
fn moving_defender_gets_no_reaction_in_the_sim() {
    approved_tests::init_stage_plugins();
    let (mut world, nav, ids) = arena_world(3, true);
    let (attacker, runner, stander) = (ids[0], ids[1], ids[2]);
    let mut snap = world.snapshot();
    let from = snap.get(runner).expect("the runner").position;
    nav.push(ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal {
        kind: sim_cmd::SET_NAV_GOAL,
        flags: nav_flags::RUN,
        actor: runner.0,
        target: 0,
        point_m: [from[0], from[1] + 15.0, from[2]],
        range_m: 0.3,
    }));
    let mut tick = 2;
    while legs(&snap, runner) != Anim::BOTH_RUN1 {
        assert!(tick < 40, "the runner never ran");
        snap = step_at(&mut world, tick, &TickInput::default());
        tick += 1;
    }
    for defender in [runner, stander] {
        nav.push(ValidatedSimCmd::PlayCombatExchange(
            SimCmdPlayCombatExchange {
                kind: sim_cmd::PLAY_COMBAT_EXCHANGE,
                flags: exchange_flags::ANSWER_HURT,
                attacker: attacker.0,
                target: defender.0,
                swing_row: 1,
                answer_row: 1,
                hit_ms: 250,
                duration_ms: 900,
                bolt_style: 0,
                bolt_color: 0,
                pad: 0,
            },
        ));
    }
    snap = step_at(&mut world, tick, &TickInput::default());
    let acting = |id: SimId| {
        snap.get(id)
            .and_then(|entity| entity.fighter.as_ref())
            .and_then(|fighter| fighter.acting)
            .map(|acting| acting.animation)
    };
    assert_eq!(legs(&snap, runner), Anim::BOTH_RUN1, "the runner runs on");
    assert_eq!(acting(runner), None, "the runner shows no reaction");
    assert_eq!(
        acting(stander),
        Some(blows::HURT + 1),
        "the defender that stands still is hurt"
    );
}

// ============================================================================
// Switching between the two combat modes (R21)
// ============================================================================

/// The Classic mode remembers the clip it chose for each character. Staying
/// in the Classic mode keeps those clips. Leaving it forgets them, because
/// no clip it chose is drawn any more.
#[test]
fn leaving_the_classic_rig_forgets_its_clips() {
    approved_tests::init_stage_plugins();
    let catalog = OdysseyClipCatalog::humanoid_supermodel(true);
    let id = SimId(1);
    let mut runtime = OdysseyAnimRuntime::new(true, false);
    runtime.set_mode(AnimationRigMode::OdysseyNative, 0.0);
    let state = OdysseyActorState {
        entity_id: id,
        ..mover(RUN_MPS, 1.0)
    };
    runtime.resolve_actor_clip(&state, &[], &catalog, &BTreeMap::new(), 0);
    let chosen = |runtime: &OdysseyAnimRuntime| runtime.selected_clip(id).map(|c| c.clip.clone());
    assert_eq!(chosen(&runtime).as_deref(), Some("run"));
    runtime.set_mode(AnimationRigMode::OdysseyNative, 16.0);
    assert_eq!(chosen(&runtime).as_deref(), Some("run"), "Classic stays on");
    runtime.set_mode(AnimationRigMode::JaHybrid, 32.0);
    assert_eq!(chosen(&runtime), None, "Classic is off");
}

/// A player runs for a second and crouches, which starts a forward roll.
/// Switching to the Classic mode in the middle of the roll ends it: the
/// legs and the torso leave the roll, and the rolling flag clears. After
/// switching back, the player runs and crouches again and rolls again.
#[test]
fn mode_switch_ends_a_roll_and_the_roll_works_after() {
    approved_tests::init_stage_plugins();
    let (mut world, _nav, ids) = arena_world(1, false);
    let pc = ids[0];
    assert_eq!(
        world.active_sim_modes().locomotion_mode(),
        LocomotionMode::JaDefault
    );
    let (mut tick, snap) = roll(&mut world, 1, pc);
    let rolled = player(&snap, pc);
    assert_ne!(rolled.flags & motion_flags::ROLLING, 0, "the roll is on");

    let snap = step_at(&mut world, tick, &switch(true));
    tick += 1;
    assert_eq!(
        world.active_sim_modes().locomotion_mode(),
        LocomotionMode::GroundNav
    );
    let switched = player(&snap, pc);
    assert_eq!(
        switched.flags & motion_flags::ROLLING,
        0,
        "the roll is over"
    );
    for (part, anim) in [("legs", switched.legs.anim), ("torso", switched.torso.anim)] {
        assert!(!is_roll(anim), "the {part} still roll: {anim:?}");
    }

    for _ in 0..30 {
        step_at(&mut world, tick, &TickInput::default());
        tick += 1;
    }
    step_at(&mut world, tick, &switch(false));
    assert_eq!(
        world.active_sim_modes().locomotion_mode(),
        LocomotionMode::JaDefault
    );
    roll(&mut world, tick + 1, pc);
}

// ============================================================================
// Helpers
// ============================================================================

fn step_at(world: &mut SimWorld, tick: u64, input: &TickInput) -> Snapshot {
    step(world, tick, input, DT_MS, StepReason::Authority)
}

/// The input that turns the Classic mode (mod 0) on or off.
fn switch(active: bool) -> TickInput {
    let mut input = TickInput::default();
    input.act(
        Seat(0),
        Action::SetModMode {
            mod_index: 0,
            active,
        },
    );
    input
}

/// The input in which seat 0 moves forward, and crouches when `crouch` is
/// set.
fn forward(crouch: bool) -> TickInput {
    let mut input = TickInput::default();
    input.insert(
        Seat(0),
        Command {
            forward: 127,
            up: if crouch { -127 } else { 0 },
            ..Command::default()
        },
    );
    input
}

/// Seat 0 runs forward for a second from `tick`, then crouches as it runs
/// until its legs roll forward. The tick after the roll starts, and the
/// snapshot of the roll's first tick.
fn roll(world: &mut SimWorld, mut tick: u64, pc: SimId) -> (u64, Snapshot) {
    for _ in 0..62 {
        step_at(world, tick, &forward(false));
        tick += 1;
    }
    for _ in 0..30 {
        let snap = step_at(world, tick, &forward(true));
        tick += 1;
        if legs(&snap, pc) == Anim::BOTH_ROLL_F {
            return (tick, snap);
        }
    }
    panic!("no forward roll by tick {tick}");
}

fn player(snap: &Snapshot, id: SimId) -> MotionState {
    snap.get(id)
        .and_then(|entity| entity.player)
        .expect("a body")
}

fn legs(snap: &Snapshot, id: SimId) -> Anim {
    player(snap, id).legs.anim
}

fn is_roll(anim: Anim) -> bool {
    matches!(
        anim,
        Anim::BOTH_ROLL_F
            | Anim::BOTH_ROLL_B
            | Anim::BOTH_ROLL_L
            | Anim::BOTH_ROLL_R
            | Anim::BOTH_ROLL_STAB
    )
}

/// A mod with one switchable combat mode that walks characters over the
/// ground as KOTOR does. It hands the sim its queued commands on each
/// combat tick.
struct NavMod {
    specs: Vec<SimModeSpec>,
    queued: Mutex<Vec<ValidatedSimCmd>>,
}

impl NavMod {
    fn push(&self, cmd: ValidatedSimCmd) {
        self.queued.lock().unwrap().push(cmd);
    }
}

struct Emitter(Arc<NavMod>);

impl CombatTickHook for Emitter {
    fn combat_tick(&self, _ctx: &CombatStepCtx, host: &mut dyn SimV7Host) {
        for cmd in self.0.queued.lock().unwrap().drain(..) {
            let _ = host.emit_sim_cmd(0, cmd);
        }
    }
}

struct Hooked(Arc<NavMod>);

impl ModHooks for Hooked {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks {
            sim_modes: self.0.specs.clone(),
            ..Hooks::default()
        };
        let key = HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        };
        hooks
            .combat_tick
            .insert(key, Box::new(Emitter(Arc::clone(&self.0))))
            .unwrap();
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0x58; 32]
    }

    fn sim_modes(&self) -> &[SimModeSpec] {
        &self.0.specs
    }
}

/// An arena world with `seats` seats and the switchable mode of `NavMod`,
/// turned on at tick 1 when `on` is set. The seats stand 2 m apart along
/// +X from (-15, -10), clear of the arena's steps and block. Also the mod
/// and each seat's body.
fn arena_world(seats: u8, on: bool) -> (SimWorld, Arc<NavMod>, Vec<SimId>) {
    let nav = Arc::new(NavMod {
        specs: vec![SimModeSpec {
            mod_index: 0,
            caps: sim::hooks::ModeCaps::COMBAT_ACTION | sim::hooks::ModeCaps::COMBAT_AI,
            ground_nav: true,
            switchable: true,
        }],
        queued: Mutex::new(Vec::new()),
    });
    let level = approved_tests::arena().with_mods(Some(Arc::new(Hooked(Arc::clone(&nav)))));
    let config = WorldConfig {
        seats,
        spawn: [-15.0, -10.0, 0.0],
        sheet: Sheet::dev_soldier(),
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).expect("an arena world");
    if on {
        step_at(&mut world, 1, &switch(true));
        assert_eq!(
            world.active_sim_modes().locomotion_mode(),
            LocomotionMode::GroundNav
        );
    }
    let snap = world.snapshot();
    let ids = (0..seats)
        .map(|seat| snap.body(Seat(seat)).expect("a body").id)
        .collect();
    (world, nav, ids)
}

/// The probes of how the game blends the Classic mode's clips
/// (`kjk_game::gait_probes`). Needs `--features rig`. No game install.
#[test]
fn classic_clip_blending() {
    approved_tests::init_stage_plugins();
    #[cfg(not(feature = "rig"))]
    println!("classic_clip_blending skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    {
        let checks = kjk_game::gait_probes::probes();
        for (name, result) in &checks {
            match result {
                Ok(detail) => println!("ok   {name}: {detail}"),
                Err(detail) => println!("FAIL {name}: {detail}"),
            }
        }
        let failed: Vec<&str> = (checks.iter())
            .filter(|(_, result)| result.is_err())
            .map(|(name, _)| *name)
            .collect();
        assert_eq!(checks.len(), 3, "gait probes went missing");
        assert!(failed.is_empty(), "gait probes failed: {failed:?}");
    }
}
