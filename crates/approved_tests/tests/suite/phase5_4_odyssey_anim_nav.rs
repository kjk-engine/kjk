//! PR 5.4 — Odyssey-Native Animation Runtime Cross-Fade, Paired Combat
//! Choreography Replication & `ground_nav` Grounded KOTOR Locomotion.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use collision::UNIT;
use session::odyssey_anim::{
    AnimationRigMode, CROSS_FADE_DURATION_MS, CROSS_FADE_DURATION_S, OdysseyActorState,
    OdysseyAnimRuntime, OdysseyClipCatalog, OdysseyStatusLoop, QUAT_IDENTITY, RigModeCrossFade,
    blend_bone_poses, quat_from_rotation_z, ready_stance_candidates, sample_odyssey_clip,
    select_base_clip, select_paired_exchange_clips, status_loop_candidates, weapon_draw_candidates,
};
use sim::action::Action;
use sim::combat::sheet::{Sheet, Weapon, feats};
use sim::ground_nav::{
    CombatExchange, CombatExchangeKind, DEFAULT_KOTOR_RUN_MPS, DEFAULT_KOTOR_WALK_MPS,
    EXCHANGE_FLAG_DEFLECTED, WeaponGripStyle,
};
use sim::hooks::{
    CombatStepCtx, CombatTickHook, HookKey, Hooks, ModHooks, ModeChangeCtx, ModeChangeHook,
    SimCmdCancelNavGoal, SimCmdForceLeap, SimCmdPlayCombatExchange, SimCmdSetNavGoal,
    SimCmdStartCastPower, SimCmdUseConsumable, SimModeSpec, SimV7Host, ValidatedSimCmd, cast_flags,
    consumable_flags, exchange_flags, nav_flags, sim_cmd,
};
use sim::motion::{self, STAND_HEIGHT};
use sim::walk::WalkerExt as _;
use sim::{
    Command, Level, LocomotionMode, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput,
    WorldConfig, buttons, step,
};

const DT_MS: u32 = 16;

fn step_at(world: &mut SimWorld, tick: u64, input: &TickInput) -> Snapshot {
    step(world, tick, input, DT_MS, StepReason::Authority)
}

fn ground_nav_mode(mod_index: u16, switchable: bool) -> SimModeSpec {
    SimModeSpec {
        mod_index,
        caps: sim::hooks::ModeCaps::COMBAT_ACTION | sim::hooks::ModeCaps::COMBAT_AI,
        ground_nav: true,
        switchable,
    }
}

fn toggle_mode_input(seat: Seat, mod_index: u16, active: bool) -> TickInput {
    let mut input = TickInput::default();
    input.act(seat, Action::SetModMode { mod_index, active });
    input
}

fn yaw_to_short(yaw_deg: f32) -> i16 {
    (yaw_deg * (65536.0 / 360.0)).round() as i32 as i16
}

fn move_input(seat: Seat, forward: i8, right: i8, up: i8, buttons: u16) -> TickInput {
    let mut input = TickInput::default();
    input.insert(
        seat,
        Command {
            forward,
            right,
            up,
            buttons,
            ..Command::default()
        },
    );
    input
}

fn move_input_yaw(
    seat: Seat,
    yaw_deg: f32,
    forward: i8,
    right: i8,
    up: i8,
    buttons: u16,
) -> TickInput {
    let mut input = TickInput::default();
    input.insert(
        seat,
        Command {
            angles: [0, yaw_to_short(yaw_deg), 0],
            forward,
            right,
            up,
            buttons,
            ..Command::default()
        },
    );
    input
}

/// Minimal `ModHooks` implementation exposing a switchable `ground_nav` mode
/// and optionally emitting queued `ValidatedSimCmd`s on combat ticks.
struct GroundNavMod {
    specs: Vec<SimModeSpec>,
    queued: Mutex<Vec<ValidatedSimCmd>>,
    mode_changes: Mutex<Vec<(u16, bool)>>,
}

impl GroundNavMod {
    fn new(switchable: bool) -> Arc<Self> {
        Arc::new(Self {
            specs: vec![ground_nav_mode(0, switchable)],
            queued: Mutex::new(Vec::new()),
            mode_changes: Mutex::new(Vec::new()),
        })
    }

    fn push_cmd(&self, cmd: ValidatedSimCmd) {
        self.queued.lock().unwrap().push(cmd);
    }
}

struct ModeRecorder(Arc<GroundNavMod>);

impl ModeChangeHook for ModeRecorder {
    fn on_mode_change(&self, ctx: &ModeChangeCtx, is_active: bool, _host: &mut dyn SimV7Host) {
        self.0
            .mode_changes
            .lock()
            .unwrap()
            .push((ctx.mod_index, is_active));
    }
}

struct CmdEmitter(Arc<GroundNavMod>);

impl CombatTickHook for CmdEmitter {
    fn combat_tick(&self, _ctx: &CombatStepCtx, host: &mut dyn SimV7Host) {
        let cmds: Vec<ValidatedSimCmd> = self.0.queued.lock().unwrap().drain(..).collect();
        for cmd in cmds {
            let _ = host.emit_sim_cmd(0, cmd);
        }
    }
}

/// Wrapper that holds an `Arc<GroundNavMod>` so `hooks()` can attach live
/// `CombatTickHook` and `ModeChangeHook` callbacks.
struct ArcGroundNavMod(Arc<GroundNavMod>);

impl ModHooks for ArcGroundNavMod {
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
            .insert(key, Box::new(CmdEmitter(Arc::clone(&self.0))))
            .unwrap();
        hooks
            .mode_change
            .insert(key, Box::new(ModeRecorder(Arc::clone(&self.0))))
            .unwrap();
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0x54; 32]
    }

    fn sim_modes(&self) -> &[SimModeSpec] {
        &self.0.specs
    }
}

/// A world on `level` with `seats` seats playing `sheet`, its `ground_nav`
/// mode (mod index 0) turned on at tick 1, and each seat's body id.
fn ground_nav_world_on(
    level: Level,
    seats: u8,
    sheet: Sheet,
) -> (SimWorld, Arc<GroundNavMod>, Vec<SimId>) {
    let mod_impl = GroundNavMod::new(true);
    let level = level.with_mods(Some(Arc::new(ArcGroundNavMod(Arc::clone(&mod_impl)))));
    let config = WorldConfig {
        seats,
        sheet,
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).expect("ground_nav world");
    let snap = step_at(&mut world, 1, &toggle_mode_input(Seat(0), 0, true));
    assert_eq!(
        world.active_sim_modes().locomotion_mode(),
        LocomotionMode::GroundNav
    );
    let ids = (0..seats)
        .map(|s| snap.body(Seat(s)).expect("seat body").id)
        .collect();
    (world, mod_impl, ids)
}

fn arena_ground_nav_world(
    seats: u8,
    edit_sheet: impl FnOnce(&mut Sheet),
) -> (SimWorld, Arc<GroundNavMod>, Vec<SimId>) {
    let mut sheet = Sheet::dev_soldier();
    sheet.max_hp = 120;
    sheet.feats.insert(feats::FLURRY_RANKS[0]);
    sheet.powers.insert(15);
    sheet.items[0] = Some(sim::combat::items::Carried { row: 112, count: 3 }); // Medpac
    sheet.items[1] = Some(sim::combat::items::Carried { row: 132, count: 2 }); // Frag grenade
    edit_sheet(&mut sheet);
    let level = approved_tests::arena().with_friendly_fire(sim::combat::FriendlyFire::Full);
    ground_nav_world_on(level, seats, sheet)
}

/// Builds a walkable 5 m x 5 m NavMesh (`x, y in [-2.5, 2.5]`, `z = 0.0`) inside
/// the larger 8 m x 8 m arena box so walkmesh clamping is tested strictly on open edges.
fn synthetic_navmesh_world() -> (SimWorld, Arc<GroundNavMod>, SimId) {
    let mut tris = Vec::new();
    let step = 1.25_f32;
    for ix in -2..2 {
        for iy in -2..2 {
            let x0 = ix as f32 * step;
            let y0 = iy as f32 * step;
            let x1 = x0 + step;
            let y1 = y0 + step;
            tris.push([[x0, y0, 0.0], [x1, y0, 0.0], [x1, y1, 0.0]]);
            tris.push([[x0, y0, 0.0], [x1, y1, 0.0], [x0, y1, 0.0]]);
        }
    }
    let nav = collision::nav::NavMesh::build(&tris, 0.38);
    let (world, mod_impl, ids) = ground_nav_world_on(
        approved_tests::arena().with_nav(nav),
        1,
        Sheet::dev_soldier(),
    );
    (world, mod_impl, ids[0])
}

/// `world` restored from its own snapshot with each body of `spots`
/// standing at its spot (x and y, metres).
fn placed_at(world: &mut SimWorld, spots: &[(SimId, [f32; 2])]) -> SimWorld {
    let mut snap = world.snapshot();
    for &(id, [x_m, y_m]) in spots {
        let ent = snap.entities.iter_mut().find(|e| e.id == id).unwrap();
        ent.position[0] = x_m;
        ent.position[1] = y_m;
        if let Some(ps) = ent.player.as_mut() {
            ps.origin[0] = x_m / UNIT;
            ps.origin[1] = y_m / UNIT;
        }
    }
    SimWorld::from_snapshot(&snap, world.level().clone()).expect("from_snapshot")
}

/// `world` restored from its own snapshot with `a` standing at x = -4 m and
/// `b` at x = +4 m, 8 m apart with a clear line of sight across the arena.
fn placed_apart(world: &mut SimWorld, a: SimId, b: SimId) -> SimWorld {
    placed_at(world, &[(a, [-4.0, 0.0]), (b, [4.0, 0.0])])
}

fn force_leap(actor: SimId, target: SimId) -> ValidatedSimCmd {
    ValidatedSimCmd::ForceLeap(SimCmdForceLeap {
        kind: sim_cmd::FORCE_LEAP,
        flags: 0,
        actor: actor.0,
        target: target.0,
        range_m: 15.0,
    })
}

fn horiz_speed_mps(vel_mps: [f32; 3]) -> f32 {
    (vel_mps[0] * vel_mps[0] + vel_mps[1] * vel_mps[1]).sqrt()
}

/// The unsigned shortest angle (degrees) between two yaws.
fn yaw_gap(a_deg: f32, b_deg: f32) -> f32 {
    ((a_deg - b_deg + 540.0).rem_euclid(360.0) - 180.0).abs()
}

fn dist_xy_m(a_m: [f32; 3], b_m: [f32; 3]) -> f32 {
    let dx = a_m[0] - b_m[0];
    let dy = a_m[1] - b_m[1];
    (dx * dx + dy * dy).sqrt()
}

// ============================================================================
// 1. Grounded KOTOR Locomotion (`ground_nav` in `crates/sim`)
// ============================================================================

#[test]
fn ground_nav_walk_run_force_speed_and_stealth_speeds() {
    approved_tests::init_stage_plugins();
    let (mut world, _mod_impl, ids) = arena_ground_nav_world(1, |_| {});
    let pc = ids[0];

    // Run forward for 10 ticks (~160 ms) and measure steady ground speed.
    let mut snap = world.snapshot();
    for t in 2..=12 {
        snap = step_at(&mut world, t, &move_input(Seat(0), 127, 0, 0, 0));
    }
    let e = snap.get(pc).unwrap();
    let run_mps = horiz_speed_mps(e.velocity);
    assert!(
        (run_mps - DEFAULT_KOTOR_RUN_MPS).abs() < 0.25,
        "expected KOTOR run speed ~{DEFAULT_KOTOR_RUN_MPS} m/s, got {run_mps}"
    );

    // Walk toggle (`buttons::WALKING`) enforces KOTOR walk speed (~1.9 m/s).
    for t in 13..=24 {
        snap = step_at(
            &mut world,
            t,
            &move_input(Seat(0), 127, 0, 0, buttons::WALKING),
        );
    }
    let walk_mps = horiz_speed_mps(snap.get(pc).unwrap().velocity);
    assert!(
        (walk_mps - DEFAULT_KOTOR_WALK_MPS).abs() < 0.25,
        "expected KOTOR walk speed ~{DEFAULT_KOTOR_WALK_MPS} m/s, got {walk_mps}"
    );
    assert!(walk_mps < run_mps * 0.6);

    // Apply Force Speed (`force.speed_until`) via snapshot reload -> speed climbs up to 1.5x cap.
    let mut boosted_snap = snap.clone();
    let now_ms = boosted_snap.time_ms;
    if let Some(ent) = boosted_snap.entities.iter_mut().find(|e| e.id == pc) {
        let f = ent.fighter.as_mut().unwrap();
        f.force.speed_until = now_ms + 10_000;
    }
    let mut boosted_world =
        SimWorld::from_snapshot(&boosted_snap, world.level().clone()).expect("from_snapshot");
    let mut bsnap = boosted_world.snapshot();
    for t in 25..=34 {
        bsnap = step_at(&mut boosted_world, t, &move_input(Seat(0), 127, 0, 0, 0));
    }
    let speed_mps = horiz_speed_mps(bsnap.get(pc).unwrap().velocity);
    assert!(
        speed_mps > DEFAULT_KOTOR_RUN_MPS * 1.35 && speed_mps <= DEFAULT_KOTOR_RUN_MPS * 1.55,
        "expected Force Speed boosted run ~{} m/s, got {speed_mps}",
        DEFAULT_KOTOR_RUN_MPS * 1.5
    );

    // Stealth without STEALTH_RUN clamps speed down to KOTOR walk speed even when holding run.
    let mut stealth_snap = snap.clone();
    if let Some(ent) = stealth_snap.entities.iter_mut().find(|e| e.id == pc) {
        if let Some(s) = ent.sheet.as_mut() {
            s.flags |= sim::combat::sheet::flags::STEALTH_UNIT;
            s.skills[sim::combat::sheet::skills::STEALTH] = 4;
        }
        let f = ent.fighter.as_mut().unwrap();
        f.covert.stealth = true;
    }
    let mut stealth_world =
        SimWorld::from_snapshot(&stealth_snap, world.level().clone()).expect("stealth snapshot");
    let mut ssnap = stealth_world.snapshot();
    for t in 25..=34 {
        ssnap = step_at(&mut stealth_world, t, &move_input(Seat(0), 127, 0, 0, 0));
    }
    let stealth_mps = horiz_speed_mps(ssnap.get(pc).unwrap().velocity);
    assert!(
        (stealth_mps - DEFAULT_KOTOR_WALK_MPS).abs() < 0.25,
        "expected stealth walk speed ~{DEFAULT_KOTOR_WALK_MPS} m/s, got {stealth_mps}"
    );
}

#[test]
fn ground_nav_suppresses_ja_jump_crouch_roll_and_turns_smoothly() {
    approved_tests::init_stage_plugins();
    let (mut world, _mod_impl, ids) = arena_ground_nav_world(1, |_| {});
    let pc = ids[0];
    let start = *world.snapshot().get(pc).unwrap();
    let start_z = start.position[2];

    // Spam JA jump (`up = 127`), attack/block buttons, and forward run.
    let mut snap = world.snapshot();
    for t in 2..=25 {
        snap = step_at(
            &mut world,
            t,
            &move_input(Seat(0), 127, 0, 127, buttons::ATTACK | buttons::ALT_ATTACK),
        );
        let e = snap.get(pc).unwrap();
        let ps = e.player.unwrap();
        assert!(
            ps.ground.is_some(),
            "tick {t}: GroundNav must remain grounded despite jump input"
        );
        assert!(
            (e.position[2] - start_z).abs() < 0.5,
            "tick {t}: GroundNav Z drifted ({} vs {start_z})",
            e.position[2]
        );
        assert_eq!(ps.maxs_z, STAND_HEIGHT, "tick {t}: must stay standing");
    }

    // Spam JA crouch/roll (`up = -127` + strafe) -> must not crouch or roll.
    for t in 26..=45 {
        snap = step_at(&mut world, t, &move_input(Seat(0), 0, 127, -127, 0));
        let e = snap.get(pc).unwrap();
        let ps = e.player.unwrap();
        assert!(ps.ground.is_some());
        assert_eq!(
            ps.maxs_z, STAND_HEIGHT,
            "tick {t}: crouch/roll must be suppressed in GroundNav"
        );
        assert!((e.position[2] - start_z).abs() < 0.5);
    }

    // Verify smooth yaw turning when steering 90 deg right: yaw moves progressively
    // toward movement direction rather than snapping instantaneously on tick 1.
    let pre_yaw = snap.get(pc).unwrap().player.unwrap().view[1];
    let snap_after_1 = step_at(
        &mut world,
        46,
        &move_input_yaw(Seat(0), pre_yaw, 0, 127, 0, 0),
    );
    let yaw_1 = snap_after_1.get(pc).unwrap().player.unwrap().view[1];
    let delta_1 = yaw_gap(yaw_1, pre_yaw);
    assert!(
        delta_1 > 0.5 && delta_1 < 25.0,
        "expected smooth per-tick yaw turn (0.5..25 deg), got {delta_1} deg"
    );
}

#[test]
fn ground_nav_walkmesh_clamping_nav_goal_pathing_and_wasd_override() {
    approved_tests::init_stage_plugins();
    let (mut world, mod_impl, pc) = synthetic_navmesh_world();
    let nav = world.level().nav().expect("level has NavMesh").clone();
    let start_snap = world.snapshot();
    let start_pos = start_snap.get(pc).unwrap().position;

    // 1. Run straight toward +X (past the 2.5 m open walkmesh boundary inside the larger
    //    8 m arena) for 100 ticks -> must remain strictly clamped on the walkable NavMesh.
    let mut snap = start_snap;
    for t in 2..=100 {
        snap = step_at(&mut world, t, &move_input_yaw(Seat(0), 0.0, 127, 0, 0, 0));
        let e = snap.get(pc).unwrap();
        let ps = e.player.unwrap();
        assert!(ps.ground.is_some(), "tick {t}: fell off walkmesh");
        let soles_m = [
            e.position[0],
            e.position[1],
            e.position[2] + motion::SOLE_Z * UNIT,
        ];
        assert!(
            nav.height(soles_m, 1.5, 1.5).is_some(),
            "tick {t}: actor left walkable NavMesh at {soles_m:?}"
        );
        assert!(
            e.position[0] <= 2.55,
            "tick {t}: actor walked past open walkmesh edge x=2.5m to x={}",
            e.position[0]
        );
    }

    // 2. Drive back toward the starting point via `SimCmdSetNavGoal` (walkmesh pathing).
    let target_m = [start_pos[0], start_pos[1], 0.0];
    let pos_before_goal = snap.get(pc).unwrap().position;
    let initial_dist = dist_xy_m(pos_before_goal, start_pos);
    assert!(
        initial_dist > 1.5,
        "expected player to have moved >1.5 m from start, got {initial_dist}"
    );

    mod_impl.push_cmd(ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal {
        kind: sim_cmd::SET_NAV_GOAL,
        flags: nav_flags::RUN | nav_flags::FACE_TARGET,
        actor: pc.0,
        target: 0,
        point_m: target_m,
        range_m: 0.45,
    }));

    let mut arrived = false;
    let mut tick = 101;
    let empty = TickInput::default();
    for _ in 0..180 {
        snap = step_at(&mut world, tick, &empty);
        tick += 1;
        let d = dist_xy_m(snap.get(pc).unwrap().position, start_pos);
        if d <= 0.45 {
            arrived = true;
            break;
        }
    }
    assert!(
        arrived,
        "SetNavGoal failed to path back within arrival radius (final dist {} m)",
        dist_xy_m(snap.get(pc).unwrap().position, start_pos)
    );
    // After arrival, actor stops cleanly (zero velocity after 1 settle tick).
    snap = step_at(&mut world, tick, &empty);
    tick += 1;
    assert!(
        horiz_speed_mps(snap.get(pc).unwrap().velocity) < 0.05,
        "expected actor to stop cleanly after NavGoal arrival"
    );

    // 3. Test `SimCmdCancelNavGoal`: issue goal 2 m away inside walkmesh, step 5 ticks, cancel, verify stop.
    let far_m = [target_m[0] + 2.0, target_m[1], 0.0];
    mod_impl.push_cmd(ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal {
        kind: sim_cmd::SET_NAV_GOAL,
        flags: nav_flags::RUN,
        actor: pc.0,
        target: 0,
        point_m: far_m,
        range_m: 0.3,
    }));
    for _ in 0..6 {
        snap = step_at(&mut world, tick, &empty);
        tick += 1;
    }
    assert!(
        horiz_speed_mps(snap.get(pc).unwrap().velocity) > 0.5,
        "expected actor moving under SetNavGoal before cancel"
    );
    mod_impl.push_cmd(ValidatedSimCmd::CancelNavGoal(SimCmdCancelNavGoal {
        kind: sim_cmd::CANCEL_NAV_GOAL,
        flags: 0,
        actor: pc.0,
    }));
    for _ in 0..3 {
        snap = step_at(&mut world, tick, &empty);
        tick += 1;
    }
    assert!(
        horiz_speed_mps(snap.get(pc).unwrap().velocity) < 0.05,
        "expected CancelNavGoal to stop movement immediately"
    );

    // 4. Test IMMEDIATE WASD override: queue a goal to +X, let it run 4 ticks, then
    //    press manual WASD (`forward = -127`) for 1 tick -> goal must cancel immediately
    //    and stay canceled even after releasing WASD.
    let cur = snap.get(pc).unwrap().position;
    let east_goal = [cur[0] + 2.0, cur[1], 0.0];
    mod_impl.push_cmd(ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal {
        kind: sim_cmd::SET_NAV_GOAL,
        flags: nav_flags::RUN,
        actor: pc.0,
        target: 0,
        point_m: east_goal,
        range_m: 0.3,
    }));
    for _ in 0..5 {
        snap = step_at(&mut world, tick, &empty);
        tick += 1;
    }
    assert!(horiz_speed_mps(snap.get(pc).unwrap().velocity) > 0.5);

    // Single tick of manual WASD cancels the queued ModNavGoal immediately.
    snap = step_at(&mut world, tick, &move_input(Seat(0), -127, 0, 0, 0));
    tick += 1;
    // Release WASD -> actor must come to a complete stop (goal must NOT resume!).
    for _ in 0..4 {
        snap = step_at(&mut world, tick, &empty);
        tick += 1;
    }
    assert!(
        horiz_speed_mps(snap.get(pc).unwrap().velocity) < 0.05,
        "manual WASD input must permanently cancel queued ModNavGoal"
    );
}

#[test]
fn ground_nav_force_leap_ballistic_arc_landing_and_rejection() {
    approved_tests::init_stage_plugins();
    let (mut world, mod_impl, ids) = arena_ground_nav_world(2, |_| {});
    let (a, b) = (ids[0], ids[1]);

    // Position A and B 8 m apart with clear LOS inside the arena.
    let mut world = placed_apart(&mut world, a, b);
    let start_z_m = world.snapshot().get(a).unwrap().position[2];

    // 1. Out-of-range / self leap rejected cleanly.
    mod_impl.push_cmd(force_leap(a, a));
    let empty = TickInput::default();
    let snap = step_at(&mut world, 2, &empty);
    assert!(
        snap.combat_exchanges.is_empty() && snap.force_leaps.is_empty(),
        "self/too-close ForceLeap must be rejected"
    );

    // 2. Valid clear-LOS ForceLeap across ~8 m.
    mod_impl.push_cmd(force_leap(a, b));

    let mut saw_airborne = false;
    let mut peak_z = start_z_m;
    let mut saw_exchange = false;
    let mut landed = false;
    let mut last_snap = snap;
    for t in 3..=60 {
        last_snap = step_at(&mut world, t, &empty);
        let ea = last_snap.get(a).unwrap();
        let ps = ea.player.unwrap();
        if ps.ground.is_none() && ea.position[2] > start_z_m + 0.25 {
            saw_airborne = true;
            peak_z = peak_z.max(ea.position[2]);
        }
        if last_snap.combat_exchanges.iter().any(|ex| {
            ex.kind == CombatExchangeKind::ForceLeap && ex.attacker == a && ex.defender == Some(b)
        }) {
            saw_exchange = true;
        }
        if saw_airborne && ps.ground.is_some() {
            landed = true;
            break;
        }
    }

    assert!(saw_airborne, "ForceLeap must arc airborne over clear LOS");
    assert!(
        peak_z > start_z_m + 0.6,
        "ForceLeap arc apex too low (peak_z={peak_z} m, start_z={start_z_m} m)"
    );
    assert!(landed, "ForceLeap must land grounded on walkmesh");
    assert!(
        saw_exchange,
        "ForceLeap must emit replicated CombatExchangeKind::ForceLeap"
    );

    let dist_after = dist_xy_m(
        last_snap.get(a).unwrap().position,
        last_snap.get(b).unwrap().position,
    );
    assert!(
        dist_after <= 2.3,
        "ForceLeap must land within melee standoff range of target, got {dist_after} m"
    );
}

#[test]
fn ground_nav_live_mode_switch_preserves_pose_damps_velocity_and_clears_nav() {
    approved_tests::init_stage_plugins();
    let mod_impl = GroundNavMod::new(true);
    let level = approved_tests::arena()
        .with_friendly_fire(sim::combat::FriendlyFire::Full)
        .with_mods(Some(Arc::new(ArcGroundNavMod(Arc::clone(&mod_impl)))));
    let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("world");
    let pc = world.snapshot().body(Seat(0)).unwrap().id;

    // Start in JaDefault: accelerate to JA sprint + crouch + jump.
    assert_eq!(
        world.active_sim_modes().locomotion_mode(),
        LocomotionMode::JaDefault
    );
    let mut snap = world.snapshot();
    for t in 1..=18 {
        snap = step_at(&mut world, t, &move_input(Seat(0), 127, 0, -127, 0));
    }
    let pre_switch = *snap.get(pc).unwrap();
    let pre_pos = pre_switch.position;
    let pre_yaw = pre_switch.player.unwrap().view[1];

    // Live switch JaDefault -> GroundNav mid-motion.
    snap = step_at(&mut world, 19, &toggle_mode_input(Seat(0), 0, true));
    assert_eq!(
        world.active_sim_modes().locomotion_mode(),
        LocomotionMode::GroundNav
    );
    let post_gn = snap.get(pc).unwrap();
    let post_gn_ps = post_gn.player.unwrap();
    assert!(
        dist_xy_m(pre_pos, post_gn.position) < 0.35,
        "mode switch must preserve position without teleporting"
    );
    assert!(
        yaw_gap(post_gn_ps.view[1], pre_yaw) < 5.0,
        "mode switch must preserve facing yaw"
    );
    assert_eq!(
        post_gn_ps.maxs_z, STAND_HEIGHT,
        "entering GroundNav must clear JA crouch state"
    );
    assert!(
        horiz_speed_mps(post_gn.velocity) <= DEFAULT_KOTOR_RUN_MPS + 0.1,
        "entering GroundNav must clamp/damp JA velocity cleanly"
    );

    // Queue a NavGoal in GroundNav, start moving, then live switch GroundNav -> JaDefault.
    let far = [post_gn.position[0] + 5.0, post_gn.position[1], 0.0];
    mod_impl.push_cmd(ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal {
        kind: sim_cmd::SET_NAV_GOAL,
        flags: nav_flags::RUN,
        actor: pc.0,
        target: 0,
        point_m: far,
        range_m: 0.3,
    }));
    let empty = TickInput::default();
    for t in 20..=26 {
        snap = step_at(&mut world, t, &empty);
    }
    let pos_before_ja = snap.get(pc).unwrap().position;

    // Switch back to JaDefault mid-motion.
    snap = step_at(&mut world, 27, &toggle_mode_input(Seat(0), 0, false));
    assert_eq!(
        world.active_sim_modes().locomotion_mode(),
        LocomotionMode::JaDefault
    );
    // After switching back to JaDefault, queued ModNavGoal must be canceled so the
    // actor settles cleanly without stuck movement or physics flags.
    for t in 28..=45 {
        snap = step_at(&mut world, t, &empty);
    }
    let settled = snap.get(pc).unwrap();
    assert!(settled.player.unwrap().ground.is_some());
    assert!(
        horiz_speed_mps(settled.velocity) < 0.1,
        "pending ModNavGoal must be canceled on GroundNav -> JaDefault switch"
    );
    assert!(
        dist_xy_m(pos_before_ja, settled.position) < 2.0,
        "actor must not continue running to canceled NavGoal after switching back to JaDefault"
    );
    // Verify JA jump works again in JaDefault (zero stuck physics state).
    let pre_jump_z = settled.position[2];
    let mut jumped = false;
    for t in 46..=55 {
        snap = step_at(&mut world, t, &move_input(Seat(0), 0, 0, 127, 0));
        if snap.get(pc).unwrap().position[2] > pre_jump_z + 0.3 {
            jumped = true;
            break;
        }
    }
    assert!(
        jumped,
        "JA jump must resume cleanly after switching back to JaDefault"
    );
}

// ============================================================================
// 2. Paired Combat Choreography Replication & Snapshot Invariants
// ============================================================================

#[test]
fn combat_exchange_replication_roundtrip_expiry_and_first_party_hash_invariance() {
    approved_tests::init_stage_plugins();
    let (mut world, mod_impl, ids) = arena_ground_nav_world(2, |sheet| {
        sheet.weapons[0] = Some(Weapon::plain(8, 2, 8, (2, 2), 1 << 12, [0; 3]));
        sheet.weapons[1] = None;
    });
    let (a, b) = (ids[0], ids[1]);

    // Step 2: baseline snapshot with NO combat exchanges.
    let empty = TickInput::default();
    let baseline_snap = step_at(&mut world, 2, &empty);
    assert!(baseline_snap.combat_exchanges.is_empty());

    // Step 3: emit simultaneous SaberClash (a->b) and BlasterDeflect (b->a).
    mod_impl.push_cmd(ValidatedSimCmd::PlayCombatExchange(
        SimCmdPlayCombatExchange {
            kind: sim_cmd::PLAY_COMBAT_EXCHANGE,
            flags: exchange_flags::ANSWER_GUARD,
            attacker: a.0,
            target: b.0,
            swing_row: 1,
            answer_row: 1,
            hit_ms: 250,
            duration_ms: 900,
            bolt_style: 0,
            bolt_color: 0,
            pad: 0,
        },
    ));
    mod_impl.push_cmd(ValidatedSimCmd::PlayCombatExchange(
        SimCmdPlayCombatExchange {
            kind: sim_cmd::PLAY_COMBAT_EXCHANGE,
            flags: exchange_flags::RANGED_BOLT | exchange_flags::ANSWER_GUARD,
            attacker: b.0,
            target: a.0,
            swing_row: 2,
            answer_row: 2,
            hit_ms: 200,
            duration_ms: 800,
            bolt_style: 1,
            bolt_color: 2,
            pad: 0,
        },
    ));

    let snap = step_at(&mut world, 3, &empty);
    assert_eq!(snap.combat_exchanges.len(), 2);

    // Monotonic exchange IDs & expected semantic kinds.
    let id0 = snap.combat_exchanges[0].exchange_id;
    let id1 = snap.combat_exchanges[1].exchange_id;
    assert!(id0 < id1);
    assert_eq!(
        snap.combat_exchanges[0].kind,
        CombatExchangeKind::SaberClash
    );
    assert_eq!(
        snap.combat_exchanges[0].attacker_grip,
        WeaponGripStyle::SingleSaber
    );
    assert_eq!(
        snap.combat_exchanges[1].kind,
        CombatExchangeKind::BlasterDeflect
    );
    assert_ne!(snap.combat_exchanges[1].flags & EXCHANGE_FLAG_DEFLECTED, 0);

    // 1. `Snapshot::first_party_hash()` MUST be 100% invariant to `combat_exchanges`!
    let mut stripped = snap.clone();
    stripped.combat_exchanges.clear();
    assert_eq!(
        snap.first_party_hash(),
        stripped.first_party_hash(),
        "Snapshot::first_party_hash() must ignore mod combat_exchanges"
    );

    // 2. Full `Snapshot::encode` / `Snapshot::decode` round-trip bit-exact.
    let bytes = snap.encode();
    let decoded = Snapshot::decode(&bytes).expect("decode snapshot with combat_exchanges");
    assert_eq!(decoded.combat_exchanges, snap.combat_exchanges);
    assert_eq!(decoded.hash(), snap.hash());

    // 3. Co-op `Parts` split / `Snapshot::join` round-trip preserves `combat_exchanges`.
    let parts = snap.split();
    let joined = Snapshot::join(&parts).expect("join snapshot parts");
    assert_eq!(joined.combat_exchanges, snap.combat_exchanges);
    assert_eq!(joined.hash(), snap.hash());

    // 4. `SimWorld::from_snapshot` restores `ActiveCombatExchanges` deterministically.
    let mut restored = SimWorld::from_snapshot(&decoded, world.level().clone())
        .expect("restore world with exchanges");
    assert_eq!(restored.snapshot().combat_exchanges, snap.combat_exchanges);

    // 5. Step 4: ForceCast (a->b) and ItemUse (b->b) supersede prior per-attacker
    //    exchanges with strictly increasing exchange_ids.
    mod_impl.push_cmd(ValidatedSimCmd::StartCastPower(SimCmdStartCastPower {
        kind: sim_cmd::START_CAST_POWER,
        flags: cast_flags::CHEAT_FREE,
        caster: a.0,
        target: b.0,
        target_pos: [0.0; 3],
        spell_row: 15,
        pad: 0,
    }));
    mod_impl.push_cmd(ValidatedSimCmd::UseConsumable(SimCmdUseConsumable {
        kind: sim_cmd::USE_CONSUMABLE,
        flags: consumable_flags::FREE_ACTION,
        actor: b.0,
        target: b.0,
        item_id: 0,
        spell_row: 112, // Medpac
        pad: 0,
    }));
    let snap4 = step_at(&mut world, 4, &empty);
    assert_eq!(snap4.combat_exchanges.len(), 2);
    assert_eq!(
        snap4.combat_exchanges[0].kind,
        CombatExchangeKind::ForceCast
    );
    assert_eq!(snap4.combat_exchanges[1].kind, CombatExchangeKind::ItemUse);
    assert!(snap4.combat_exchanges[0].exchange_id > id1);
    assert!(snap4.combat_exchanges[1].exchange_id > snap4.combat_exchanges[0].exchange_id);

    // 6. Exchanges expire cleanly once `now_ms >= start_ms + duration_ms`.
    let mut later = snap4;
    for t in 5..=140 {
        later = step_at(&mut world, t, &empty);
    }
    assert!(
        later.combat_exchanges.is_empty(),
        "all combat exchanges must expire cleanly after duration_ms"
    );

    // 7. `SimCmdUseConsumable` with a grenade (`spell_row: 87`) emits a
    //    `GrenadeThrow` exchange and spawns a ballistic `Bolt` projectile,
    //    and a medpac (`spell_row: 64`) updates `pack.last` for audio.
    mod_impl.push_cmd(ValidatedSimCmd::UseConsumable(SimCmdUseConsumable {
        kind: sim_cmd::USE_CONSUMABLE,
        flags: consumable_flags::FREE_ACTION,
        actor: a.0,
        target: b.0,
        item_id: 0,
        spell_row: 87, // Frag Grenade
        pad: 0,
    }));
    mod_impl.push_cmd(ValidatedSimCmd::UseConsumable(SimCmdUseConsumable {
        kind: sim_cmd::USE_CONSUMABLE,
        flags: consumable_flags::FREE_ACTION,
        actor: b.0,
        target: b.0,
        item_id: 0,
        spell_row: 64, // Medpac
        pad: 0,
    }));
    let throw_snap = step_at(&mut world, 141, &empty);
    assert!(
        throw_snap
            .combat_exchanges
            .iter()
            .any(|e| e.attacker == a && e.kind == CombatExchangeKind::GrenadeThrow),
        "grenade must emit GrenadeThrow exchange"
    );
    assert!(
        throw_snap.entities.iter().any(|e| e.missile.is_some()),
        "UseConsumable grenade must spawn a ballistic Bolt projectile"
    );
    let b_med = throw_snap.get(b).and_then(|e| e.fighter).unwrap();
    assert_eq!(
        b_med.pack.last.0, 64,
        "Classic medpac must stamp pack.last so power_fx plays gui_inject"
    );

    // 8. Unlit lightsaber must never report `weapon_drawn = true` even if
    //    `sheath` is `Sheath::Drawn` (prevents empty-handed `g2r1` stance).
    let mut saber_ent = throw_snap.get(a).cloned().unwrap();
    let saber_sheet = sim::combat::sheet::Sheet::dev_jedi();
    if let Some(f) = saber_ent.fighter.as_mut() {
        f.sheath = sim::combat::Sheath::Drawn;
        f.saber.on = false;
        f.combat_until = 0;
        f.target = None;
    }
    let actor_state = OdysseyActorState::from_snapshot_entity(
        &saber_ent,
        &saber_sheet,
        false,
        true,
        throw_snap.time_ms,
    );
    assert!(
        !actor_state.weapon_drawn,
        "unlit lightsaber must not set weapon_drawn=true"
    );
}

// ============================================================================
// 3. Odyssey-Native Animation Mode, 0.15 s Cross-Fade & JA-Absent Standalone
// ============================================================================

#[test]
fn presentation_manifest_anim_driver_and_rig_mode_resolution() {
    approved_tests::init_stage_plugins();
    let valid = r#"
[mod]
id = "kotor-rtwp"
name = "KOTOR RTWP"
version = "0.1.0"
engine_api = "0.3"
game = "k1"

[capabilities]
sim_replace = true

[sim]
replaces = ["combat.action", "decide.combat_ai"]
locomotion_mode = "ground_nav"
switchable = true

[presentation]
anim_driver = "odyssey_native"
"#;
    let manifest = record::ModManifest::from_toml(valid).expect("valid [presentation] manifest");
    assert_eq!(
        manifest.presentation.as_ref().map(|p| p.anim_driver),
        Some(record::AnimDriver::OdysseyNative)
    );

    // Reject unknown anim_driver value.
    let invalid_driver = valid.replace("odyssey_native", "bogus_rig");
    assert!(
        record::ModManifest::from_toml(&invalid_driver).is_err(),
        "unknown anim_driver must be rejected"
    );

    // Reject [presentation] on engine_api = "0.2".
    let old_api = r#"
[mod]
id = "old-mod"
name = "Old"
version = "0.1.0"
engine_api = "0.2"
game = "k1"

[presentation]
anim_driver = "odyssey_native"
"#;
    assert!(
        record::ModManifest::from_toml(old_api).is_err(),
        "[presentation] must require engine_api = 0.3"
    );

    // Rig mode resolution matrix:
    // - JA present, JaDefault -> JaHybrid
    assert_eq!(
        AnimationRigMode::resolve(LocomotionMode::JaDefault, true, false),
        AnimationRigMode::JaHybrid
    );
    // - JA present, GroundNav -> OdysseyNative
    assert_eq!(
        AnimationRigMode::resolve(LocomotionMode::GroundNav, true, false),
        AnimationRigMode::OdysseyNative
    );
    // - JA present, JaDefault + manifest force_odyssey_driver -> OdysseyNative
    assert_eq!(
        AnimationRigMode::resolve(LocomotionMode::JaDefault, true, true),
        AnimationRigMode::OdysseyNative
    );
    // - JA absent -> ALWAYS OdysseyNative (standalone)
    assert_eq!(
        AnimationRigMode::resolve(LocomotionMode::JaDefault, false, false),
        AnimationRigMode::OdysseyNative
    );
    assert_eq!(
        AnimationRigMode::resolve(LocomotionMode::GroundNav, false, false),
        AnimationRigMode::OdysseyNative
    );
}

#[test]
fn rig_mode_cross_fade_150ms_progression_slerp_and_mid_fade_reversal() {
    approved_tests::init_stage_plugins();
    assert!((CROSS_FADE_DURATION_S - 0.15).abs() < 1e-6);
    assert!((CROSS_FADE_DURATION_MS - 150.0).abs() < 1e-6);

    let mut cf = RigModeCrossFade::new(AnimationRigMode::JaHybrid);
    assert_eq!(cf.mode(), AnimationRigMode::JaHybrid);
    assert!(!cf.is_fading(1000.0));
    assert_eq!(cf.blend_weight(1000.0), 1.0);

    // Capture outgoing pose and switch to OdysseyNative at t = 1000 ms.
    let from_pose = vec![
        ([0.0, 0.0, 0.0], QUAT_IDENTITY),
        ([1.0, 2.0, 3.0], quat_from_rotation_z(0.0)),
    ];
    let to_pose = vec![
        (
            [0.0, 0.0, 1.0],
            quat_from_rotation_z(std::f32::consts::FRAC_PI_2),
        ),
        ([3.0, 6.0, 9.0], quat_from_rotation_z(std::f32::consts::PI)),
    ];
    cf.capture_from_pose(Some(1), from_pose.clone());
    assert!(cf.set_target(AnimationRigMode::OdysseyNative, 1000.0));
    assert_eq!(cf.mode(), AnimationRigMode::OdysseyNative);
    assert_eq!(cf.previous(), Some(AnimationRigMode::JaHybrid));

    // Progression: 0.0 @ 1000 ms, 0.5 @ 1075 ms, 1.0 @ 1150 ms.
    assert!((cf.blend_weight(1000.0) - 0.0).abs() < 1e-5);
    assert!(cf.is_fading(1000.0));
    assert!((cf.blend_weight(1075.0) - 0.5).abs() < 1e-5);
    assert!(cf.is_fading(1075.0));
    assert!((cf.blend_weight(1150.0) - 1.0).abs() < 1e-5);
    assert!(!cf.is_fading(1150.0));

    // Verify midpoint bone blend (t = 0.5): exact midpoint translation & 45 deg / 90 deg rotation, zero NaNs.
    let mid = blend_bone_poses(&from_pose, &to_pose, cf.blend_weight(1075.0));
    assert_eq!(mid.len(), 2);
    assert!((mid[0].0[2] - 0.5).abs() < 1e-5);
    assert!((mid[1].0[0] - 2.0).abs() < 1e-5);
    let q_expected_0 = quat_from_rotation_z(std::f32::consts::FRAC_PI_4);
    let dot_0 = mid[0].1[0] * q_expected_0[0]
        + mid[0].1[1] * q_expected_0[1]
        + mid[0].1[2] * q_expected_0[2]
        + mid[0].1[3] * q_expected_0[3];
    assert!(dot_0.abs() > 0.9999, "slerp midpoint rotation mismatch");

    // Verify antipodal / NaN resilience in `blend_bone_poses`.
    let nan_pose = vec![([f32::NAN, 0.0, 0.0], [f32::NAN, 0.0, 0.0, 0.0])];
    let safe = blend_bone_poses(&nan_pose, &to_pose[..1], 0.5);
    assert!(safe[0].0.iter().all(|v| v.is_finite()));
    assert!(safe[0].1.iter().all(|v| v.is_finite()));

    // Verify mid-fade reversal at 50 ms (1/3 progress -> reverses cleanly starting at 2/3 weight).
    let mut rev = RigModeCrossFade::new(AnimationRigMode::JaHybrid);
    assert!(rev.set_target(AnimationRigMode::OdysseyNative, 2000.0));
    assert!((rev.blend_weight(2050.0) - (1.0 / 3.0)).abs() < 1e-4);
    assert!(rev.set_target(AnimationRigMode::JaHybrid, 2050.0));
    assert!(
        (rev.blend_weight(2050.0) - (2.0 / 3.0)).abs() < 1e-4,
        "mid-fade reversal must carry complementary weight without popping"
    );
    assert!((rev.blend_weight(2100.0) - 1.0).abs() < 1e-4);
}

#[test]
fn odyssey_weapon_grip_stances_locomotion_status_loops_and_k1_draw_quirk() {
    approved_tests::init_stage_plugins();
    let k1_cat = OdysseyClipCatalog::humanoid_supermodel(true);
    let k2_cat = OdysseyClipCatalog::humanoid_supermodel(false);
    let creature_cat = OdysseyClipCatalog::minimal_creature();

    // 1. All 13 WeaponGripStyle ready stances map cleanly to authentic g#r1 / creadyr clips.
    let expected_ready: [(WeaponGripStyle, &str); 13] = [
        (WeaponGripStyle::Unarmed, "g8r1"),
        (WeaponGripStyle::StunBaton, "g1r1"),
        (WeaponGripStyle::SingleMelee, "g2r1"),
        (WeaponGripStyle::DoubleBladed, "g3r1"),
        (WeaponGripStyle::DualMelee, "g4r1"),
        (WeaponGripStyle::SinglePistol, "g5r1"),
        (WeaponGripStyle::DualPistol, "g6r1"),
        (WeaponGripStyle::Rifle, "g7r1"),
        (WeaponGripStyle::HeavyWeapon, "g9r1"),
        (WeaponGripStyle::SingleSaber, "g2r1"),
        (WeaponGripStyle::DoubleSaber, "g3r1"),
        (WeaponGripStyle::DualSaber, "g4r1"),
        (WeaponGripStyle::Creature, "creadyr"),
    ];
    for (grip, expected) in expected_ready {
        let cat = if grip.is_creature() {
            &creature_cat
        } else {
            &k1_cat
        };
        let picked = cat
            .pick(
                ready_stance_candidates(grip, grip.is_creature())
                    .iter()
                    .copied(),
            )
            .expect("ready stance clip");
        assert_eq!(picked, expected, "ready stance mismatch for {grip:?}");
    }

    // Also verify `b#r1` fallback when a model only provides `b#r1` clips.
    let b_only = OdysseyClipCatalog::from_names(["b2r1", "b7r1", "pause1"]);
    assert_eq!(
        b_only.pick(
            ready_stance_candidates(WeaponGripStyle::SingleSaber, false)
                .iter()
                .copied()
        ),
        Some("b2r1".into())
    );
    assert_eq!(
        b_only.pick(
            ready_stance_candidates(WeaponGripStyle::Rifle, false)
                .iter()
                .copied()
        ),
        Some("b7r1".into())
    );

    // 2. K1 missing `g3w1`/`g4w1` draw quirk safety.
    assert!(!k1_cat.has("g3w1"));
    assert!(!k1_cat.has("g4w1"));
    assert_eq!(
        k1_cat.pick(
            weapon_draw_candidates(WeaponGripStyle::DoubleSaber, true)
                .iter()
                .copied()
        ),
        Some("g2w1".into())
    );
    assert_eq!(
        k2_cat.pick(
            weapon_draw_candidates(WeaponGripStyle::DoubleSaber, false)
                .iter()
                .copied()
        ),
        Some("g3w1".into())
    );
    assert_eq!(
        k2_cat.pick(
            weapon_draw_candidates(WeaponGripStyle::DualSaber, false)
                .iter()
                .copied()
        ),
        Some("g4w1".into())
    );

    // 3. Base locomotion, injured, rifle, stealth, status loops, and death clips.
    let base = OdysseyActorState {
        entity_id: SimId(1),
        grip: WeaponGripStyle::SingleSaber,
        alive: true,
        hp_ratio: 1.0,
        ..OdysseyActorState::default()
    };
    assert_eq!(select_base_clip(&base, &k1_cat).unwrap().clip, "pause1");
    assert_eq!(
        select_base_clip(
            &OdysseyActorState {
                idle_variant: 1,
                ..base
            },
            &k1_cat
        )
        .unwrap()
        .clip,
        "pause2"
    );
    assert_eq!(
        select_base_clip(
            &OdysseyActorState {
                hp_ratio: 0.15,
                ..base
            },
            &k1_cat
        )
        .unwrap()
        .clip,
        "pauseinj"
    );
    assert_eq!(
        select_base_clip(
            &OdysseyActorState {
                speed_mps: 1.8,
                ..base
            },
            &k1_cat
        )
        .unwrap()
        .clip,
        "walk"
    );
    assert_eq!(
        select_base_clip(
            &OdysseyActorState {
                speed_mps: 1.8,
                hp_ratio: 0.15,
                ..base
            },
            &k1_cat
        )
        .unwrap()
        .clip,
        "walkinj"
    );
    assert_eq!(
        select_base_clip(
            &OdysseyActorState {
                speed_mps: 4.0,
                running: true,
                ..base
            },
            &k1_cat
        )
        .unwrap()
        .clip,
        "run"
    );
    assert_eq!(
        select_base_clip(
            &OdysseyActorState {
                speed_mps: 4.0,
                running: true,
                hp_ratio: 0.15,
                ..base
            },
            &k1_cat
        )
        .unwrap()
        .clip,
        "runinj"
    );
    assert_eq!(
        select_base_clip(
            &OdysseyActorState {
                speed_mps: 1.5,
                stealth: true,
                ..base
            },
            &k1_cat
        )
        .unwrap()
        .clip,
        "walkstlh"
    );
    assert_eq!(
        select_base_clip(
            &OdysseyActorState {
                stealth: true,
                ..base
            },
            &k1_cat
        )
        .unwrap()
        .clip,
        "pausestlh"
    );
    assert_eq!(
        select_base_clip(
            &OdysseyActorState {
                in_combat: true,
                weapon_drawn: true,
                ..base
            },
            &k1_cat
        )
        .unwrap()
        .clip,
        "g2r1"
    );
    assert_eq!(
        select_base_clip(
            &OdysseyActorState {
                grip: WeaponGripStyle::Rifle,
                weapon_drawn: true,
                speed_mps: 4.0,
                running: true,
                ..base
            },
            &k1_cat
        )
        .unwrap()
        .clip,
        "runrf"
    );

    // All 8 status loops resolve cleanly for both humanoids and minimal creatures.
    let statuses = [
        OdysseyStatusLoop::Stun,
        OdysseyStatusLoop::DroidStun,
        OdysseyStatusLoop::Fear,
        OdysseyStatusLoop::Paralyzed,
        OdysseyStatusLoop::Sleep,
        OdysseyStatusLoop::Choke,
        OdysseyStatusLoop::Whirlwind,
        OdysseyStatusLoop::Knockdown,
    ];
    for status in statuses {
        assert!(
            k1_cat
                .pick(status_loop_candidates(status, false).iter().copied())
                .is_some(),
            "humanoid missing status clip for {status:?}"
        );
        assert!(
            creature_cat
                .pick(status_loop_candidates(status, true).iter().copied())
                .is_some(),
            "creature missing fallback status clip for {status:?}"
        );
    }

    // Death clips.
    assert_eq!(
        select_base_clip(
            &OdysseyActorState {
                alive: false,
                dying_just_started: true,
                ..base
            },
            &k1_cat
        )
        .unwrap()
        .clip,
        "die"
    );
    assert_eq!(
        select_base_clip(
            &OdysseyActorState {
                alive: false,
                ..base
            },
            &k1_cat
        )
        .unwrap()
        .clip,
        "dead"
    );
}

#[test]
fn odyssey_paired_combat_exchanges_all_kinds_and_creature_fallbacks() {
    approved_tests::init_stage_plugins();
    let k1_cat = OdysseyClipCatalog::humanoid_supermodel(true);
    let creature_cat = OdysseyClipCatalog::minimal_creature();

    let all_kinds = [
        CombatExchangeKind::MeleeStrike,
        CombatExchangeKind::SaberClash,
        CombatExchangeKind::Flurry,
        CombatExchangeKind::PowerAttack,
        CombatExchangeKind::CriticalStrike,
        CombatExchangeKind::Parry,
        CombatExchangeKind::Dodge,
        CombatExchangeKind::BlasterFire,
        CombatExchangeKind::BlasterDeflect,
        CombatExchangeKind::ForceCast,
        CombatExchangeKind::GrenadeThrow,
        CombatExchangeKind::ItemUse,
        CombatExchangeKind::ForceLeap,
        CombatExchangeKind::KnockdownStun,
        CombatExchangeKind::HitReact,
        CombatExchangeKind::Death,
    ];

    for (idx, kind) in all_kinds.iter().copied().enumerate() {
        let (att_grip, def_grip, flags) = match kind {
            CombatExchangeKind::BlasterFire => (
                WeaponGripStyle::SinglePistol,
                WeaponGripStyle::SingleSaber,
                exchange_flags::RANGED_BOLT | exchange_flags::ANSWER_HURT,
            ),
            CombatExchangeKind::BlasterDeflect => (
                WeaponGripStyle::Rifle,
                WeaponGripStyle::SingleSaber,
                exchange_flags::RANGED_BOLT
                    | exchange_flags::ANSWER_GUARD
                    | EXCHANGE_FLAG_DEFLECTED,
            ),
            CombatExchangeKind::Parry | CombatExchangeKind::SaberClash => (
                WeaponGripStyle::SingleSaber,
                WeaponGripStyle::DoubleSaber,
                exchange_flags::ANSWER_GUARD,
            ),
            CombatExchangeKind::Dodge => {
                (WeaponGripStyle::SingleMelee, WeaponGripStyle::DualMelee, 0)
            }
            _ => (
                WeaponGripStyle::SingleSaber,
                WeaponGripStyle::SingleSaber,
                exchange_flags::ANSWER_HURT,
            ),
        };
        let ex = CombatExchange {
            exchange_id: (idx + 1) as u32,
            attacker: SimId(1),
            defender: Some(SimId(2)),
            kind,
            attacker_grip: att_grip,
            defender_grip: def_grip,
            swing_row: 1,
            answer_row: 1,
            start_tick: 100 + idx as u64,
            start_ms: 1600 + idx as u64 * 16,
            hit_ms: 250,
            duration_ms: 900,
            flags,
            bolt_style: 0,
            bolt_color: 0,
        };

        // 1. Humanoid vs Humanoid: synchronized start_tick & valid clips.
        let paired = select_paired_exchange_clips(&ex, &k1_cat, Some(&k1_cat));
        let defender_only = matches!(
            kind,
            CombatExchangeKind::HitReact | CombatExchangeKind::Death
        );
        let attacker_only = matches!(
            kind,
            CombatExchangeKind::ForceCast
                | CombatExchangeKind::GrenadeThrow
                | CombatExchangeKind::ItemUse
        );
        if !defender_only {
            let att = paired
                .attacker_clip
                .as_ref()
                .unwrap_or_else(|| panic!("missing attacker clip for {kind:?}"));
            assert_eq!(att.start_tick, Some(ex.start_tick));
            assert_eq!(att.start_ms, Some(ex.start_ms));
            assert!(
                k1_cat.has(&att.clip),
                "unknown clip {} for {kind:?}",
                att.clip
            );
        }
        if !attacker_only {
            let def = paired
                .defender_clip
                .as_ref()
                .unwrap_or_else(|| panic!("missing defender clip for {kind:?}"));
            assert_eq!(def.start_tick, Some(ex.start_tick));
            assert_eq!(def.start_ms, Some(ex.start_ms));
            assert!(
                k1_cat.has(&def.clip),
                "unknown defender clip {} for {kind:?}",
                def.clip
            );
        }

        // Verify key canonical Odyssey naming choices.
        match kind {
            CombatExchangeKind::BlasterDeflect => {
                let def = paired.defender_clip.as_ref().unwrap();
                assert!(
                    def.clip.starts_with('s') || def.clip.starts_with("g2g"),
                    "blaster deflection expected s#g# or g#g#, got {}",
                    def.clip
                );
            }
            CombatExchangeKind::ForceCast => {
                let att = paired.attacker_clip.as_ref().unwrap();
                assert!(att.clip.starts_with("castout"), "got {}", att.clip);
            }
            CombatExchangeKind::GrenadeThrow => {
                let att = paired.attacker_clip.as_ref().unwrap();
                assert_eq!(att.clip, "throwgren");
            }
            CombatExchangeKind::ItemUse => {
                let att = paired.attacker_clip.as_ref().unwrap();
                assert_eq!(att.clip, "inject");
            }
            CombatExchangeKind::ForceLeap => {
                let att = paired.attacker_clip.as_ref().unwrap();
                assert!(
                    att.clip.starts_with("f2a4") || att.clip.starts_with("g2a"),
                    "got {}",
                    att.clip
                );
            }
            _ => {}
        }

        // 2. Creature vs Creature fallback: every kind resolves safely without missing clips.
        let creature_ex = CombatExchange {
            attacker_grip: WeaponGripStyle::Creature,
            defender_grip: WeaponGripStyle::Creature,
            ..ex
        };
        let c_paired =
            select_paired_exchange_clips(&creature_ex, &creature_cat, Some(&creature_cat));
        if !defender_only {
            let c_att = c_paired
                .attacker_clip
                .as_ref()
                .unwrap_or_else(|| panic!("creature attacker fallback missing for {kind:?}"));
            assert!(creature_cat.has(&c_att.clip));
        }
        if !attacker_only {
            let c_def = c_paired
                .defender_clip
                .as_ref()
                .unwrap_or_else(|| panic!("creature defender fallback missing for {kind:?}"));
            assert!(creature_cat.has(&c_def.clip));
        }
    }
}

#[test]
fn odyssey_ja_absent_standalone_runtime_and_direct_clip_sampling() {
    approved_tests::init_stage_plugins();
    // JA is completely absent (`ja_available = false`): runtime forces OdysseyNative
    // and drives clip selection + bone sampling directly from AnimationIr clips.
    let (mut world, mod_impl, ids) = arena_ground_nav_world(2, |sheet| {
        sheet.weapons[0] = Some(Weapon::plain(8, 2, 8, (2, 2), 1 << 12, [0; 3]));
        sheet.weapons[1] = None;
    });
    let (a, b) = (ids[0], ids[1]);

    mod_impl.push_cmd(ValidatedSimCmd::PlayCombatExchange(
        SimCmdPlayCombatExchange {
            kind: sim_cmd::PLAY_COMBAT_EXCHANGE,
            flags: exchange_flags::ANSWER_GUARD,
            attacker: a.0,
            target: b.0,
            swing_row: 1,
            answer_row: 1,
            hit_ms: 250,
            duration_ms: 900,
            bolt_style: 0,
            bolt_color: 0,
            pad: 0,
        },
    ));
    let snap = step_at(&mut world, 2, &TickInput::default());

    let mut runtime = OdysseyAnimRuntime::new(false, false);
    assert!(!runtime.ja_available());
    assert_eq!(runtime.mode(), AnimationRigMode::OdysseyNative);

    // Even if snapshot switches back to JaDefault, JA-absent runtime stays OdysseyNative.
    let mode = runtime.sync_mode_from_snapshot(&snap, &[], snap.time_ms as f64);
    assert_eq!(mode, AnimationRigMode::OdysseyNative);

    // Build a standalone Odyssey clip catalog with real AnimationIr keyframes (zero JA assets).
    let clip_att = OdysseyAnimRuntime::synthetic_clip("c2a1", 0.9, "rhand", 1.2);
    let clip_def = OdysseyAnimRuntime::synthetic_clip("c2p1", 0.9, "rhand", -0.8);
    let clip_idle = OdysseyAnimRuntime::synthetic_clip("pause1", 1.0, "rhand", 0.1);
    let catalog = OdysseyClipCatalog::from_animations([clip_att, clip_def, clip_idle]);
    let peer_catalogs = BTreeMap::from([(a, catalog.clone()), (b, catalog.clone())]);

    let sheet_a = snap.get(a).unwrap().sheet.unwrap();
    let sheet_b = snap.get(b).unwrap().sheet.unwrap();
    let state_a = OdysseyActorState::from_snapshot_entity(
        snap.get(a).unwrap(),
        &sheet_a,
        false,
        true,
        snap.time_ms,
    );
    let state_b = OdysseyActorState::from_snapshot_entity(
        snap.get(b).unwrap(),
        &sheet_b,
        false,
        true,
        snap.time_ms,
    );

    let sel_a = runtime
        .resolve_actor_clip(
            &state_a,
            &snap.combat_exchanges,
            &catalog,
            &peer_catalogs,
            snap.time_ms,
        )
        .expect("attacker paired clip");
    let sel_b = runtime
        .resolve_actor_clip(
            &state_b,
            &snap.combat_exchanges,
            &catalog,
            &peer_catalogs,
            snap.time_ms,
        )
        .expect("defender paired clip");
    assert_eq!(sel_a.clip, "c2a1");
    assert_eq!(sel_b.clip, "c2p1");
    assert_eq!(sel_a.start_tick, sel_b.start_tick);

    // Sample the Odyssey AnimationIr directly onto a rest skeleton without JA.
    let nodes = vec!["rootdummy".to_string(), "rhand".to_string()];
    let rest = vec![([0.0; 3], QUAT_IDENTITY), ([0.2, 0.0, 1.0], QUAT_IDENTITY)];
    let sampled = sample_odyssey_clip(
        catalog.get(&sel_a.clip).unwrap(),
        &nodes,
        &rest,
        1.0,
        0.45,
        sel_a.looping,
    );
    // At t = 0.45 s (half of 0.9 s clip), rhand rotated to ~0.6 rad around Z.
    let expected_q = quat_from_rotation_z(0.6);
    let dot = sampled[1].1[0] * expected_q[0]
        + sampled[1].1[1] * expected_q[1]
        + sampled[1].1[2] * expected_q[2]
        + sampled[1].1[3] * expected_q[3];
    assert!(
        dot.abs() > 0.999,
        "standalone Odyssey AnimationIr sampling mismatch: got {:?}, expected {:?}",
        sampled[1].1,
        expected_q
    );
}

// ============================================================================
// 4. Table Run Speeds, Idle Facing, Leaps Across a Load & Drawn-Pose Fades
// ============================================================================

/// A seat out of a fight in a level with a `creaturespeed.2da` table runs at
/// the table's `PLAYER` run rate. The JA step writes a KOTOR pace over the
/// body's run speed, and the grounded step must not count that pace twice.
#[test]
fn ground_nav_runs_at_the_creaturespeed_table_rate() {
    approved_tests::init_stage_plugins();
    const TABLE_RUN_MPS: f32 = 5.0;
    let library = sim::script::Library::new(
        script_ncs::catalog::Catalog::default(),
        BTreeMap::new(),
        sim::script::Talents::default(),
    )
    .with_move_rates(sim::script::MoveRates {
        player: Some((1.6, TABLE_RUN_MPS)),
        default: Some((1.6, TABLE_RUN_MPS)),
    });
    let mut sheet = Sheet::dev_soldier();
    sheet.weapons = [None, None];
    let (mut world, _mod_impl, ids) =
        ground_nav_world_on(approved_tests::arena().with_scripts(library), 1, sheet);
    let mut snap = world.snapshot();
    for t in 2..=12 {
        snap = step_at(&mut world, t, &move_input(Seat(0), 127, 0, 0, 0));
    }
    let run_mps = horiz_speed_mps(snap.get(ids[0]).unwrap().velocity);
    assert!(
        (run_mps - TABLE_RUN_MPS).abs() < 0.25,
        "expected the table's run rate ~{TABLE_RUN_MPS} m/s, got {run_mps}"
    );
}

/// A seat that stops keeps facing the way it ran, though its camera looks
/// elsewhere, and keeps that facing when the mode switches back to JA.
#[test]
fn ground_nav_idle_seat_keeps_its_facing_through_a_switch_back_to_ja() {
    approved_tests::init_stage_plugins();
    let (mut world, _mod_impl, ids) = arena_ground_nav_world(1, |_| {});
    let pc = ids[0];
    let facing = |snap: &Snapshot| snap.get(pc).unwrap().player.unwrap().view[1];

    // The camera looks along 0 degrees while the seat strafes right, so the
    // body turns to face its run at -90 degrees.
    let mut snap = world.snapshot();
    for t in 2..=30 {
        snap = step_at(&mut world, t, &move_input_yaw(Seat(0), 0.0, 0, 127, 0, 0));
    }
    let running_yaw = facing(&snap);
    assert!(
        yaw_gap(running_yaw, -90.0) < 5.0,
        "the body faces its run, got {running_yaw}"
    );

    // Standing still with the camera unchanged, the body keeps its facing.
    for t in 31..=50 {
        snap = step_at(&mut world, t, &move_input_yaw(Seat(0), 0.0, 0, 0, 0, 0));
        assert!(
            yaw_gap(facing(&snap), running_yaw) < 1.0,
            "tick {t}: the idle body turned to the camera, got {}",
            facing(&snap)
        );
    }

    // Back in JA mode the body still faces -90 degrees.
    step_at(&mut world, 51, &toggle_mode_input(Seat(0), 0, false));
    assert_eq!(
        world.active_sim_modes().locomotion_mode(),
        LocomotionMode::JaDefault
    );
    for t in 52..=60 {
        snap = step_at(&mut world, t, &move_input_yaw(Seat(0), 0.0, 0, 0, 0, 0));
        assert!(
            yaw_gap(facing(&snap), running_yaw) < 1.0,
            "tick {t}: the switch back to JA turned the body, got {}",
            facing(&snap)
        );
    }
}

/// A save made while a Force Leap is in the air loads into a world that
/// finishes the leap exactly as the world that saved it does. The landing
/// exchange gets the same id in both, even after an earlier exchange expired,
/// and it names the target's own weapon grip.
#[test]
fn force_leap_and_exchange_ids_continue_identically_after_a_load() {
    approved_tests::init_stage_plugins();
    let (mut world, mod_impl, ids) = arena_ground_nav_world(2, |_| {});
    let (a, b) = (ids[0], ids[1]);
    let mut live = placed_apart(&mut world, a, b);
    let empty = TickInput::default();

    // A short exchange plays and expires before the leap.
    mod_impl.push_cmd(ValidatedSimCmd::PlayCombatExchange(
        SimCmdPlayCombatExchange {
            kind: sim_cmd::PLAY_COMBAT_EXCHANGE,
            flags: 0,
            attacker: b.0,
            target: a.0,
            swing_row: 1,
            answer_row: 1,
            hit_ms: 20,
            duration_ms: 40,
            bolt_style: 0,
            bolt_color: 0,
            pad: 0,
        },
    ));
    let mut tick = 2;
    let mut snap = step_at(&mut live, tick, &empty);
    assert_eq!(snap.combat_exchanges.len(), 1);
    while !snap.combat_exchanges.is_empty() {
        tick += 1;
        snap = step_at(&mut live, tick, &empty);
    }

    // Three ticks into the leap, the leaper is in the air.
    mod_impl.push_cmd(force_leap(a, b));
    for _ in 0..3 {
        tick += 1;
        snap = step_at(&mut live, tick, &empty);
    }
    assert_eq!(snap.force_leaps.len(), 1, "the leap is in the air");
    assert!(snap.get(a).unwrap().player.unwrap().ground.is_none());

    let decoded = Snapshot::decode(&snap.encode()).expect("decode a snapshot mid-leap");
    assert_eq!(decoded.force_leaps, snap.force_leaps);
    assert_eq!(decoded.first_party_hash(), {
        let mut stripped = snap.clone();
        stripped.force_leaps.clear();
        stripped.first_party_hash()
    });
    let mut loaded = SimWorld::from_snapshot(&decoded, live.level().clone()).expect("load");

    let mut landed = None;
    for _ in 0..60 {
        tick += 1;
        let l = step_at(&mut live, tick, &empty);
        let r = step_at(&mut loaded, tick, &empty);
        assert_eq!(
            r.get(a).unwrap().position,
            l.get(a).unwrap().position,
            "tick {tick}: the loaded leap left the saved one's path"
        );
        assert_eq!(r.force_leaps, l.force_leaps, "tick {tick}");
        assert_eq!(r.combat_exchanges, l.combat_exchanges, "tick {tick}");
        if let Some(ex) = l
            .combat_exchanges
            .iter()
            .find(|ex| ex.kind == CombatExchangeKind::ForceLeap)
        {
            landed = Some((*ex, l));
            break;
        }
    }
    let (exchange, snap) = landed.expect("the leap lands");
    assert!(snap.force_leaps.is_empty());
    assert_eq!(
        exchange.exchange_id, 1,
        "numbering follows the active exchanges"
    );
    let target_sheet = snap.get(b).unwrap().sheet.unwrap();
    assert_eq!(
        exchange.defender_grip,
        WeaponGripStyle::from_sheet(&target_sheet, false)
    );
    assert_ne!(exchange.defender_grip, WeaponGripStyle::Unarmed);
}

/// The cast captures the pose drawn on screen when a mode switch reverses a
/// fade still in flight. The new fade starts from that pose at weight 0, so
/// the drawn pose never jumps.
#[test]
fn runtime_reversal_fades_from_the_drawn_pose_at_weight_zero() {
    approved_tests::init_stage_plugins();
    let id = SimId(7);
    let ja_pose = vec![([0.0, 0.0, 0.0], QUAT_IDENTITY)];
    let drawn_mid_fade = vec![([0.0, 0.0, 0.3], quat_from_rotation_z(0.4))];
    let mut runtime = OdysseyAnimRuntime::new(true, false);

    runtime.set_mode(AnimationRigMode::OdysseyNative, 1000.0);
    runtime.begin_actor_pose_transition(
        id,
        AnimationRigMode::JaHybrid,
        AnimationRigMode::OdysseyNative,
        1000.0,
        (Some(1), ja_pose),
    );
    let fade = runtime.cross_fade(id).unwrap();
    assert!((fade.blend_weight(1050.0) - 1.0 / 3.0).abs() < 1e-4);

    // The mode switches back 50 ms in, as `Cast::draw` does it.
    runtime.set_mode(AnimationRigMode::JaHybrid, 1050.0);
    runtime.begin_actor_pose_transition(
        id,
        AnimationRigMode::OdysseyNative,
        AnimationRigMode::JaHybrid,
        1050.0,
        (Some(1), drawn_mid_fade.clone()),
    );
    let fade = runtime.cross_fade(id).unwrap();
    assert_eq!(fade.mode(), AnimationRigMode::JaHybrid);
    assert_eq!(
        fade.blend_weight(1050.0),
        0.0,
        "the drawn pose must not jump"
    );
    assert_eq!(fade.from_pose(), drawn_mid_fade.as_slice());
    assert!((fade.blend_weight(1125.0) - 0.5).abs() < 1e-4);
    assert_eq!(fade.blend_weight(1200.0), 1.0);

    // Characters no longer drawn are forgotten.
    runtime.retain_actors(|other| other != id);
    assert!(runtime.cross_fade(id).is_none());
}

/// A fade ends when the actor gets another body, as when a save made in the
/// other combat mode is loaded and the character is dressed in the clothes from
/// the save. The captured pose is a list by bone number, and another body's
/// bones have other numbers. It would move the new body's head hook.
#[test]
fn a_fade_ends_when_the_actor_gets_another_body() {
    approved_tests::init_stage_plugins();
    let id = SimId(7);
    let (first, second) = (Some(1), Some(2));
    let pose = vec![([0.0, 0.0, 1.7], QUAT_IDENTITY)];
    let mut runtime = OdysseyAnimRuntime::new(true, false);
    let (ja, native) = (AnimationRigMode::JaHybrid, AnimationRigMode::OdysseyNative);
    runtime.set_mode(native, 1000.0);
    runtime.begin_actor_pose_transition(id, ja, native, 1000.0, (first, pose.clone()));

    // On its own body the fade plays on.
    let fade = runtime.cross_fade_existing_mut(id).unwrap();
    assert!(!fade.end_on_other_body(first));
    assert!(fade.is_fading(1050.0));
    assert_eq!(fade.from_pose(), pose.as_slice());

    // On another body it is over, and stays over if the first body returns.
    assert!(fade.end_on_other_body(second));
    assert!(fade.from_pose().is_empty());
    assert_eq!(fade.mode(), native);
    assert!(!runtime.is_cross_fading(id, 1050.0));

    // The next mode switch fades on the new body.
    runtime.set_mode(ja, 1060.0);
    runtime.begin_actor_pose_transition(id, native, ja, 1060.0, (second, pose));
    let fade = runtime.cross_fade_existing_mut(id).unwrap();
    assert!(!fade.end_on_other_body(second));
    assert_eq!(fade.blend_weight(1060.0), 0.0);
    assert!(fade.is_fading(1100.0));
}

#[test]
fn ground_nav_stopping_on_walkmesh_does_not_float_or_drift() {
    approved_tests::init_stage_plugins();
    let (mut world, _mod_impl, pc) = synthetic_navmesh_world();

    // Run forward for 20 ticks on a level with BOTH solid floor collision and
    // a NavMesh (where missing `walker.lift` + idle fall-through to JA physics
    // previously caused an infinite 2-tick `room_nearby_once` float/drift loop).
    for t in 2..=21 {
        step_at(&mut world, t, &move_input_yaw(Seat(0), 0.0, 127, 0, 0, 0));
    }
    let stopped = world.snapshot();
    let p0 = stopped.get(pc).unwrap().player.expect("avatar player");

    // Release movement for 40 ticks: player must stay grounded with zero XY drift or Z float.
    let empty = TickInput::default();
    for i in 0..40 {
        let snap = step_at(&mut world, 22 + i, &empty);
        let p = snap.get(pc).unwrap().player.expect("avatar player");
        assert!(
            p.ground.is_some(),
            "idle tick {i}: player floated off ground (origin={:?}, vel={:?})",
            p.origin,
            p.velocity
        );
        let dxy =
            ((p.origin[0] - p0.origin[0]).powi(2) + (p.origin[1] - p0.origin[1]).powi(2)).sqrt();
        let dz = (p.origin[2] - p0.origin[2]).abs();
        assert!(
            dxy < 0.05 && dz < 0.25,
            "idle tick {i}: player drifted/floated after stopping (dxy={dxy}, dz={dz}, p0={:?}, p={:?})",
            p0.origin,
            p.origin
        );
    }

    // Switching back to JA mode (F7) must also keep the player solidly grounded.
    let mut deactivate = TickInput::default();
    deactivate.act(
        Seat(0),
        Action::SetModMode {
            mod_index: 0,
            active: false,
        },
    );
    step_at(&mut world, 62, &deactivate);
    for i in 0..10 {
        let snap = step_at(&mut world, 63 + i, &empty);
        let p = snap.get(pc).unwrap().player.expect("avatar player");
        assert!(
            p.ground.is_some(),
            "post-F7 tick {i}: player floated after switching back to JA (origin={:?})",
            p.origin
        );
    }
}

/// A body pressed on the end of a wall goes round it. The arena's 1 m block
/// spans x from -10 m to -6 m and y from -4 m to 4 m. The player stands
/// against its east face at y = 4.1 m, so the block's corner overlaps
/// 0.28 m of the body's width. The player runs west with the camera turned
/// 1 degree to the south, away from the corner. A plain slide along the
/// face would carry the body south and keep it there. The body instead goes
/// round the corner and is past the face within 2 seconds.
#[test]
fn ground_nav_rounds_the_end_of_a_wall_it_is_pressed_on() {
    approved_tests::init_stage_plugins();
    let (mut world, _mod_impl, ids) = arena_ground_nav_world(1, |_| {});
    let pc = ids[0];
    let mut world = placed_at(&mut world, &[(pc, [-5.6, 4.1])]);
    let west = move_input_yaw(Seat(0), 181.0, 127, 0, 0, 0);
    let ticks = 2_000 / u64::from(DT_MS);
    let passed = (2..2 + ticks).find_map(|tick| {
        let at = step_at(&mut world, tick, &west).get(pc)?.position;
        (at[0] < -6.5).then_some((tick, at))
    });
    let at = world.snapshot().get(pc).map(|e| e.position);
    assert!(
        passed.is_some(),
        "the body never went round the block's corner (it stands at {at:?})"
    );
}

/// A body held by a wall whose slide along it runs into the walkmesh's edge
/// goes round the wall's near end instead.
///
/// The arena's 1 m block has its south face at y = -4 m and its east face at
/// x = -6 m. The walkmesh covers x from -9 m to -3 m and y from -6 m to
/// -4.251 m, so its north edge lies 0.251 m south of the block. The body
/// starts east of the block at the walkmesh's edge, with its box 0.126 m
/// over the block's south face. It walks west-north-west, so the block's
/// east face holds it, and it slides north along the face to the walkmesh's
/// edge. Its box clears the block only 0.13 m south of that edge, more than
/// one step. This is how a post held the player in the Sith base on Taris
/// (`tar_m09aa`). Without the rule, the body went one step round the
/// block's corner, then slid north to the edge again, and it swung so for
/// good.
#[test]
fn ground_nav_goes_round_a_wall_end_when_its_slide_ends() {
    approved_tests::init_stage_plugins();
    let (x0, x1, y0, y1) = (-9.0_f32, -3.0, -6.0, -4.251);
    let tris = [
        [[x0, y0, 0.0], [x1, y0, 0.0], [x1, y1, 0.0]],
        [[x0, y0, 0.0], [x1, y1, 0.0], [x0, y1, 0.0]],
    ];
    let nav = collision::nav::NavMesh::build(&tris, 0.38);
    let level = approved_tests::arena().with_nav(nav);
    let (mut world, _mod_impl, ids) = ground_nav_world_on(level, 1, Sheet::dev_soldier());
    let pc = ids[0];
    let mut world = placed_at(&mut world, &[(pc, [-5.615, -4.255])]);
    let west_north_west = move_input_yaw(Seat(0), 120.0, 127, 0, 0, 0);
    let ticks = 2_000 / u64::from(DT_MS);
    let passed = (2..2 + ticks).any(|tick| {
        step_at(&mut world, tick, &west_north_west)
            .get(pc)
            .is_some_and(|e| e.position[0] < -6.5)
    });
    let at = world.snapshot().get(pc).map(|e| e.position);
    assert!(
        passed,
        "the body never went round the block's corner (it stands at {at:?})"
    );
}

/// A Classic ground walk that starts at the end of a wall goes round a gap
/// too narrow for a body, and reaches its goal.
///
/// The arena's 1 m block spans x from -10 m to -6 m and y from -4 m to 4 m,
/// so its south-east corner at (-6, -4) is the end of a wall that runs north.
/// The walkmesh covers the floor east of the block and south of it. It
/// leaves out a patch from x = -5.79 m to -5.29 m and y = -4.8 m to -4.23 m,
/// like a pillar's base. The patch's north-west corner stands 0.31 m from the
/// block's corner. The player starts on the patch's west edge, with the box
/// just clear of the block, and walks to (-4.5, -1.5) north-east of the patch.
///
/// Planned for the ground movement (`LocomotionMode::walk_profile`), the walk
/// goes round the patch's south side and arrives. Planned as for the action
/// mode's body, the walk leads between the block's corner and the patch,
/// where the box does not fit, and the player stays at the corner. This is
/// how the player stood still in the Unknown World's temple summit area
/// (`unk_m44aa`) on the way to its exit door.
#[test]
fn ground_nav_walk_from_a_wall_end_goes_round_a_gap_too_narrow_for_a_body() {
    approved_tests::init_stage_plugins();
    let [s1, se, ne, n1] = [[-6.0, -6.0], [-3.0, -6.0], [-3.0, 0.0], [-6.0, 0.0]];
    let [w1, w2, v, v2] = [[-9.0, -6.0], [-9.0, -4.0], [-6.0, -4.0], [-6.0, -3.0]];
    let [a, c, d, e] = [[-5.79, -4.8], [-5.79, -4.23], [-5.29, -4.23], [-5.29, -4.8]];
    let tris: Vec<[[f32; 3]; 3]> = [
        [w1, s1, v],
        [w1, v, w2],
        [s1, se, e],
        [s1, e, a],
        [s1, a, v],
        [v, a, c],
        [v, c, v2],
        [v2, c, d],
        [e, se, d],
        [d, se, ne],
        [v2, d, ne],
        [v2, ne, n1],
    ]
    .iter()
    .map(|tri| tri.map(|[x, y]| [x, y, 0.0]))
    .collect();
    let nav = collision::nav::NavMesh::build(&tris, 0.38);
    let start = [-5.80, -4.40];
    let goal = [-4.5_f32, -1.5];
    let ticks = 6_000 / u64::from(DT_MS);
    for (mode, arrives) in [
        (LocomotionMode::GroundNav, true),
        (LocomotionMode::JaDefault, false),
    ] {
        let level = approved_tests::arena().with_nav(nav.clone());
        let (mut world, _mod_impl, ids) = ground_nav_world_on(level, 1, Sheet::dev_soldier());
        let pc = ids[0];
        let mut world = placed_at(&mut world, &[(pc, start)]);
        let mut snap = world.snapshot();
        // A walk's goal stands at the height of a body's origin, as the
        // player's own does.
        let height = snap
            .get(pc)
            .and_then(|e| e.player)
            .expect("the player")
            .origin[2];
        let mut walker = sim::walk::Walker::new([goal[0] / UNIT, goal[1] / UNIT, height]);
        let reached = (2..2 + ticks).any(|tick| {
            let player = snap.get(pc).and_then(|e| e.player).expect("the player");
            let command = walker.command_round_profile(
                world.level(),
                &player,
                snap.time_ms,
                &|_| sim::ObjectState::default(),
                &|_| false,
                (false, false),
                mode.walk_profile(),
            );
            let mut input = TickInput::default();
            input.insert(Seat(0), command);
            snap = step_at(&mut world, tick, &input);
            snap.get(pc)
                .is_some_and(|e| dist_xy_m(e.position, [goal[0], goal[1], 0.0]) < 1.0)
        });
        let at = snap.get(pc).map(|e| e.position);
        assert_eq!(
            reached, arrives,
            "a walk planned for {mode:?} reached its goal: {reached}, the player stands at {at:?}"
        );
    }
}

/// A floor 10 m square with two placeable footprints side by side across its
/// middle, and a walker's route from its north side to its south side. When
/// the footprints stand 0.15 m apart, the route goes round one of them,
/// because KOTOR plans a creature's path with its size. When they stand
/// 1.5 m apart, the route goes straight through the gap between them.
#[test]
fn walkmesh_route_goes_round_a_gap_too_narrow_for_a_body() {
    approved_tests::init_stage_plugins();
    use collision::nav::{NavMesh, NavProfile, WalkmeshCosts};
    for (gap, goes_round) in [(0.15_f32, true), (1.5, false)] {
        let (west, east) = (5.0 - gap / 2.0, 5.0 + gap / 2.0);
        let xs = [0.0, 3.0, west, east, 7.0, 10.0];
        let ys = [0.0, 4.0, 6.0, 10.0];
        let mut tris = Vec::new();
        for x in xs.windows(2) {
            for y in ys.windows(2) {
                let (x0, x1, y0, y1) = (x[0], x[1], y[0], y[1]);
                tris.push([[x0, y0, 0.0], [x1, y0, 0.0], [x1, y1, 0.0]]);
                tris.push([[x0, y0, 0.0], [x1, y1, 0.0], [x0, y1, 0.0]]);
            }
        }
        let mut nav = NavMesh::build(&tris, 0.38);
        for face in &mut nav.faces {
            let [x, y, _] = face.centre;
            if (4.0..6.0).contains(&y) {
                face.entity = if (3.0..west).contains(&x) {
                    Some(0)
                } else if (east..7.0).contains(&x) {
                    Some(1)
                } else {
                    None
                };
            }
        }
        nav.compute_clearance(&|_| true);
        let corners = nav
            .route_round_avoid(
                [5.0, 8.0, 0.0],
                [5.0, 2.0, 0.0],
                false,
                &|_| false,
                &|_| false,
                NavProfile::Walkmesh,
                WalkmeshCosts::NONE,
                0,
                &[],
            )
            .expect("the floor's north and south sides are joined");
        let rounded = corners.iter().any(|c| c[0] < 3.0 || c[0] > 7.0);
        assert_eq!(
            rounded, goes_round,
            "footprints {gap} m apart: the route's corners are {corners:?}"
        );
    }
}

/// Two walkmesh triangles that cover the floor from `x0` to `x1` and from
/// `y0` to `y1` (metres). The floor stands at the height `z0` along its west
/// edge and at `z1` along its east edge.
fn floor_quad(x0: f32, y0: f32, x1: f32, y1: f32, [z0, z1]: [f32; 2]) -> [[[f32; 3]; 3]; 2] {
    [
        [[x0, y0, z0], [x1, y0, z1], [x1, y1, z1]],
        [[x0, y0, z0], [x1, y1, z1], [x0, y1, z0]],
    ]
}

/// A Classic walk steered by keys goes round a body that stands near a
/// corner of its route.
///
/// The walkmesh is an L-shaped floor. Its south arm runs from x = -3 m to
/// x = 2 m, between y = -3 m and y = -1.5 m. Its east arm runs from
/// y = -1.5 m to y = 3 m, between x = 0 m and x = 2 m. The player starts in
/// the south arm at (-2.5, -2.25) and walks to (0.6, 2.5) in the east arm.
/// A second player stands still at (0.4, -1.1), 0.57 m from the floor's
/// inner corner, where the walk's route turns north. The route passes
/// through the spot where the second player stands. There is room for a
/// body only on the second player's east side.
///
/// The walk is steered as the playthrough harness steers it. The walk plans
/// on the walkmesh (`LocomotionMode::walk_profile`), and
/// `Walker::meet_in_way` runs before each command. The walk then goes round
/// the second player and arrives. Without `meet_in_way`, the ground movement
/// holds the player's box at the second player's box, and the walk never
/// gets round the corner. This is how T3-M4 stood still beside 3C-FD in
/// TSL's prologue (`002ebo`).
#[test]
fn ground_nav_keyed_walk_goes_round_a_body_near_a_corner() {
    approved_tests::init_stage_plugins();
    let tris: Vec<[[f32; 3]; 3]> = [
        floor_quad(-3.0, -3.0, 0.0, -1.5, [0.0; 2]),
        floor_quad(0.0, -3.0, 2.0, -1.5, [0.0; 2]),
        floor_quad(0.0, -1.5, 2.0, 3.0, [0.0; 2]),
    ]
    .concat();
    let nav = collision::nav::NavMesh::build(&tris, 0.38);
    let (start, stand, goal) = ([-2.5_f32, -2.25], [0.4_f32, -1.1], [0.6_f32, 2.5]);
    let ticks = 10_000 / u64::from(DT_MS);
    let space = sim::personal_space_of(None);
    for (meets, arrives) in [(true, true), (false, false)] {
        let level = approved_tests::arena()
            .with_nav(nav.clone())
            .with_friendly_fire(sim::combat::FriendlyFire::Full);
        let (mut world, _mod_impl, ids) = ground_nav_world_on(level, 2, Sheet::dev_soldier());
        let (pc, other) = (ids[0], ids[1]);
        let mut world = placed_at(&mut world, &[(pc, start), (other, stand)]);
        let mut snap = world.snapshot();
        let origin = |snap: &Snapshot, id: SimId| {
            snap.get(id)
                .and_then(|e| e.player)
                .expect("a player's body")
        };
        let height = origin(&snap, pc).origin[2];
        let mut walker = sim::walk::Walker::new([goal[0] / UNIT, goal[1] / UNIT, height]);
        let reached = (2..2 + ticks).any(|tick| {
            let player = origin(&snap, pc);
            if meets {
                let met = sim::walk::Met {
                    who: other,
                    at: origin(&snap, other).origin,
                    space,
                    push: None,
                    walks: false,
                    hostile: false,
                    still: true,
                };
                let doors = |_| sim::ObjectState::default();
                walker.meet_in_way(world.level(), &player, space, &[met], &doors);
            }
            let command = walker.command_round_profile(
                world.level(),
                &player,
                snap.time_ms,
                &|_| sim::ObjectState::default(),
                &|_| false,
                (false, false),
                LocomotionMode::GroundNav.walk_profile(),
            );
            let mut input = TickInput::default();
            input.insert(Seat(0), command);
            snap = step_at(&mut world, tick, &input);
            snap.get(pc)
                .is_some_and(|e| dist_xy_m(e.position, [goal[0], goal[1], 0.0]) < 1.0)
        });
        let at = snap.get(pc).map(|e| e.position);
        assert_eq!(
            reached, arrives,
            "a walk that meets bodies in its way: {meets}. It reached its goal: {reached}, \
             and the player stands at {at:?}"
        );
    }
}

/// A Classic walk steered by keys climbs a steep face of the walkmesh.
///
/// The walkmesh is a floor 2 m wide, from x = -3 m to x = 3 m. Between
/// x = 0 m and x = 0.5 m it rises 0.6 m, a slope of 50 degrees, and east of
/// that it stays 0.6 m high. The action mode's body does not walk a face
/// whose slope is steeper than about 45 degrees and which rises more than
/// one step (0.46 m). K1 makes no test of a face's slope, and its walker
/// crosses any face whose surface material is walkable. The player starts
/// at x = -2 m and runs east. Within 3 seconds the player stands on the
/// high floor, east of x = 1 m. On the Ebon Hawk's outer hull in TSL's
/// prologue (`002ebo`), the player slid along the foot of such a face and
/// never reached the exposed wires.
#[test]
fn ground_nav_keyed_walk_climbs_a_steep_walkmesh_face() {
    approved_tests::init_stage_plugins();
    let tris: Vec<[[f32; 3]; 3]> = [
        floor_quad(-3.0, -1.0, 0.0, 1.0, [0.0; 2]),
        floor_quad(0.0, -1.0, 0.5, 1.0, [0.0, 0.6]),
        floor_quad(0.5, -1.0, 3.0, 1.0, [0.6; 2]),
    ]
    .concat();
    let nav = collision::nav::NavMesh::build(&tris, 0.38);
    assert!(
        nav.faces.iter().any(|face| face.steep),
        "the rise counts as steep for the action mode's body"
    );
    let (mut world, _mod_impl, ids) = ground_nav_world_on(
        approved_tests::arena().with_nav(nav),
        1,
        Sheet::dev_soldier(),
    );
    let pc = ids[0];
    let mut world = placed_at(&mut world, &[(pc, [-2.0, 0.0])]);
    let east = move_input_yaw(Seat(0), 0.0, 127, 0, 0, 0);
    let ticks = 3_000 / u64::from(DT_MS);
    let climbed = (2..2 + ticks).any(|tick| {
        step_at(&mut world, tick, &east)
            .get(pc)
            .is_some_and(|e| e.position[0] > 1.0)
    });
    let at = world.snapshot().get(pc).map(|e| e.position);
    assert!(
        climbed,
        "the player never climbed the steep face (the player stands at {at:?})"
    );
}

/// Regression test for report 102633: blaster-armed creature/droid models
/// (`creature = true`, weapon class 0) must play blaster firing clip `b0a1`,
/// never melee creature clips `g0a1`/`g0a2`, while melee beasts keep
/// `g0a1`/`g0a2` and ranged humanoids resolve `b5a1`/`b5a2`/`b7a1`/`b7a2`.
#[test]
fn ranged_creature_uses_blaster_clip_not_melee_g0() {
    approved_tests::init_stage_plugins();
    use sim::combat::rounds::{Side, Table};
    use sim::combat::sheet::{Blaster, Delivery, Weapon, build, feats};
    use std::collections::BTreeMap;

    let mut rows = BTreeMap::new();
    for &(name, row) in &[
        ("b0a1", 10u16),
        ("g0a1", 20),
        ("g0a2", 21),
        ("b5a1", 30),
        ("b5a2", 31),
        ("b7a1", 40),
        ("b7a2", 41),
    ] {
        rows.insert(name.to_string(), row);
    }
    let table = Table {
        rows,
        answers: BTreeMap::new(),
    };
    let mut droid = Sheet::commoner();
    droid.weapons[0] = Some(Weapon {
        delivery: Delivery::Blaster(Blaster::Rifle),
        ..Weapon::UNARMED
    });
    let beast = Sheet::commoner();
    let target_sheet = Sheet::commoner();
    let target = Side {
        sheet: &target_sheet,
        creature: false,
    };

    // Blaster-armed droid (`creature = true`, class 0) picks `b0a1`, never `g0a1`/`g0a2`.
    let droid_side = Side {
        sheet: &droid,
        creature: true,
    };
    assert_eq!(table.swing((droid_side, target), None, |_| 1), Some(10));
    assert_eq!(table.swing((droid_side, target), None, |_| 2), Some(10));

    // Melee beast (`creature = true`, class 0) still picks `g0a1`/`g0a2`.
    let beast_side = Side {
        sheet: &beast,
        creature: true,
    };
    assert_eq!(table.swing((beast_side, target), None, |_| 1), Some(20));
    assert_eq!(table.swing((beast_side, target), None, |_| 2), Some(21));

    // Ranged humanoid with blaster pistol (class 5) picks `b5a1`/`b5a2` and ranged feats.
    let mut gunslinger = Sheet::commoner();
    gunslinger.weapons[0] = Some(Weapon {
        delivery: Delivery::Blaster(Blaster::Pistol),
        build: build::ONE_HANDED,
        ..Weapon::UNARMED
    });
    let gun_side = Side {
        sheet: &gunslinger,
        creature: false,
    };
    assert_eq!(table.swing((gun_side, target), None, |_| 1), Some(30));
    assert_eq!(table.swing((gun_side, target), None, |_| 2), Some(31));
    assert_eq!(
        table.swing((gun_side, target), Some(feats::RAPID_SHOT[0]), |_| 1),
        Some(31)
    );
    assert_eq!(
        table.swing((gun_side, target), Some(feats::POWER_BLAST[0]), |_| 2),
        Some(30)
    );

    // Two-handed blaster rifle (class 7) picks `b7a1`/`b7a2`.
    let rifle_side = Side {
        sheet: &droid,
        creature: false,
    };
    assert_eq!(table.swing((rifle_side, target), None, |_| 1), Some(40));
    assert_eq!(table.swing((rifle_side, target), None, |_| 2), Some(41));
}
