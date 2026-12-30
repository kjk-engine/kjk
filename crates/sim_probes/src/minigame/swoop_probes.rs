//! A swoop's sideways motion and what it meets, as both executables have
//! them, on courses of our own making, no game files (`kjk sim probes
//! "minigame swoop"`):
//! - full steer from rest: the drift and offset after one second, as the
//!   executables' equation has them (the drift nears `MovementPerSec` times
//!   the strafe axis, held back by the lateral acceleration over
//!   `MovementPerSec`), at the races' top lateral acceleration and at a
//!   third of it;
//! - half steer: half the drift;
//! - the walls: K1 keeps the drift, TSL stops a fast one;
//! - the hits: a pad's reach counts the swoop's height above it, a buoy is
//!   met only where the swoop's middle passes into its box;
//! - an accel pad met anywhere over its drawn width (QUIRKS.md Q-0766);
//! - an accel pad met only within the two spheres once a script sets its
//!   sphere;
//! - an accel pad read with no reach from a snapshot older than its reach.

use fmt_odyssey::ncs::{Const, Op};
use script_ncs::probes::Asm;
use script_ncs::vm::ObjectId;

use super::probes::{MSEC, again, track};
use super::tsl_probes::{advance, call, course_of, world_in};
use super::{Course, Follower, Hook, Kind, Obstacle, Path, Rules};
use crate::input::{Command, TickInput};
use crate::probe::{Checks, check};
use crate::script::Pending;

pub fn probes() -> Checks {
    vec![
        ("full_steer_at_300", steer(300.0, 127, (68.326, 95.021))),
        ("full_steer_at_100", steer(100.0, 127, (36.788, 63.212))),
        ("half_steer", steer(300.0, 64, (34.432, 47.885))),
        ("k1_wall_keeps_drift", wall(false)),
        ("tsl_wall_stops_drift", wall(true)),
        ("pad_reach_counts_height", pad()),
        ("accel_pad_met_over_its_width", accel_pad()),
        (
            "accel_pad_sphere_set_by_script",
            sphere_set().unwrap_or_else(Err),
        ),
        ("accel_pad_old_snapshot", old_snapshot()),
        ("buoy_met_by_middle", buoy()),
    ]
}

/// K1's races: `MovementPerSec` 100, the lateral acceleration given, a
/// still track, walls `wall` metres out.
fn race(lateral_accel: f32, wall: f32) -> Rules {
    let mut rules = Rules::bare(Kind::Swoop);
    rules.movement_per_sec = 100.0;
    rules.lateral_accel = lateral_accel;
    rules.use_inertia = true;
    rules.player = Follower {
        path: track(0.0, 0.0),
        radius: 3.0,
        hp: 1,
        max_hp: 1,
        tunnel_pos: [wall, 0.0, 0.0],
        tunnel_neg: [-wall, 0.0, 0.0],
        ..Follower::default()
    };
    rules
}

/// Steps `course` `steps` times with the strafe axis at `right`; the hooks
/// raised on the player.
fn steps(rules: &Rules, course: &mut Course, right: i8, steps: u64) -> Vec<Hook> {
    let command = Command {
        right,
        ..Command::default()
    };
    (0..steps)
        .flat_map(|tick| course.step(rules, &[(0, command)], MSEC, tick))
        .filter(|raised| raised.who == 0)
        .map(|raised| raised.hook)
        .collect()
}

/// The strafe axis at `right` for one second from rest: the offset and the
/// drift there, against `want`. The executables' equation, solved:
/// drift = M (1 − e^(−t L/M)) u, offset = M t u − (M² / L)(1 − e^(−t L/M)) u,
/// with M = 100, L the lateral acceleration and u = `right` / 127.
fn steer(lateral_accel: f32, right: i8, want: (f32, f32)) -> Result<String, String> {
    let rules = race(lateral_accel, 1000.0);
    let mut course = Course::new(&rules);
    steps(&rules, &mut course, right, 1000 / u64::from(MSEC));
    let mover = &course.movers[0];
    let (offset, drift) = (mover.offset[0], mover.drift[0]);
    let near = |a: f32, b: f32| (a - b).abs() <= 0.01;
    check(
        near(offset, want.0) && near(drift, want.1),
        format!(
            "at lateral acceleration {lateral_accel}, strafe {right}: after 1 s the swoop is \
             {offset:.3} m across at {drift:.3} m/s (the executables: {:.3} m at {:.3} m/s)",
            want.0, want.1
        ),
    )
}

/// The strafe axis full into a wall 5 m out for a second: K1 keeps the
/// drift there, TSL's executable stops it once the wall holds the swoop
/// back fast enough.
fn wall(tsl: bool) -> Result<String, String> {
    let mut rules = race(300.0, 5.0);
    rules.tsl = tsl;
    let mut course = Course::new(&rules);
    steps(&rules, &mut course, 127, 1000 / u64::from(MSEC));
    let mover = &course.movers[0];
    let (offset, drift) = (mover.offset[0], mover.drift[0]);
    let held = (offset - 5.0).abs() < 1e-3;
    let kept = drift > 90.0;
    let ok = held && if tsl { drift < 65.0 } else { kept };
    check(
        ok,
        format!(
            "{}: pushed into the wall for 1 s, the swoop is {offset:.2} m across, its drift \
             {drift:.2} m/s",
            if tsl { "TSL" } else { "K1" }
        ),
    )
}

/// The swoop 2.655 m above the ground (K1's races' hook), down the track at
/// 10 m/s, `across` metres to the side of a pad of radius 2 on the ground
/// (its own 3): the hooks raised on the player as it passes.
fn passing(across: f32, obstacle: Option<Obstacle>) -> Vec<Hook> {
    let k1 = Swoop {
        height: 2.655,
        radius: 3.0,
    };
    passing_over(across, k1, 0.0, obstacle)
}

/// The main character's swoop in a probe race (metres).
#[derive(Clone, Copy)]
struct Swoop {
    /// How high its track runs above the ground.
    height: f32,
    /// Its sphere's radius.
    radius: f32,
}

/// As `passing`, with the main character's `swoop` and the pad's `reach`.
fn passing_over(across: f32, swoop: Swoop, reach: f32, obstacle: Option<Obstacle>) -> Vec<Hook> {
    let rules = pad_race(swoop, reach, obstacle);
    let mut course = Course::new(&rules);
    course.started = true;
    course.movers[0].speed = 100.0;
    course.movers[0].offset[0] = across;
    steps(&rules, &mut course, 0, 4000 / u64::from(MSEC))
}

/// The race `passing_over` runs: the main character's `swoop` down the
/// track at 10 m/s, and either `obstacle` or a pad 20 m ahead with `reach`.
fn pad_race(swoop: Swoop, reach: f32, obstacle: Option<Obstacle>) -> Rules {
    let mut rules = race(300.0, 10.0);
    rules.player.radius = swoop.radius;
    rules.player.path = Path {
        origin: [0.0, 0.0, swoop.height],
        ..track(100.0, 10.0)
    };
    rules.player.hooks = super::Hooks::from_labels(&[
        ("OnHitFollower".into(), "pad".into()),
        ("OnHitObstacle".into(), "buoy".into()),
    ]);
    rules.player.max_speed = 100.0;
    if let Some(obstacle) = obstacle {
        rules.obstacles = vec![obstacle];
    } else {
        rules.enemies = vec![Follower {
            path: Path {
                origin: [0.0, 20.0, 0.0],
                ..track(0.0, 0.0)
            },
            radius: 2.0,
            reach,
            hp: 1,
            max_hp: 1,
            trigger: true,
            ..Follower::default()
        }];
    }
    rules
}

/// A pad met within the two radii (5 m) of the swoop's middle, the swoop's
/// height above it counting: passing 4.5 m to its side, 2.655 m above it,
/// the swoop is 5.2 m off and misses; 4 m to its side it touches.
fn pad() -> Result<String, String> {
    let missed = !passing(4.5, None).contains(&Hook::HitFollower);
    let met = passing(4.0, None).contains(&Hook::HitFollower);
    check(
        missed && met,
        format!(
            "a pad 4.5 m to the side, 2.655 m below: {}; 4 m to the side: {}",
            if missed { "missed" } else { "met" },
            if met { "met" } else { "missed" }
        ),
    )
}

/// An accel pad as on TSL's Telos track. The swoop's track runs 3.8 m above
/// the pad, and the pad is 4.08 m half its drawn width. The pad's reach is
/// 5.58 m, as the session sets it. Both spheres are 2 m. A swoop 2 m off
/// the pad's middle is 4.29 m from it. That is outside the two radii (4 m)
/// but within the reach, so the swoop meets the pad. A swoop 5 m off, past
/// the pad's edge, is 6.28 m away and misses it.
fn accel_pad() -> Result<String, String> {
    let reach = telos_reach();
    let narrow = passing_over(2.0, TELOS, 0.0, None).contains(&Hook::HitFollower);
    let met = passing_over(2.0, TELOS, reach, None).contains(&Hook::HitFollower);
    let missed = !passing_over(5.0, TELOS, reach, None).contains(&Hook::HitFollower);
    check(
        !narrow && met && missed,
        format!(
            "2 m off an accel pad's middle, 3.8 m above it: {} by the two radii alone, {} \
             by its reach of {reach:.2} m; 5 m off: {}",
            if narrow { "met" } else { "missed" },
            if met { "met" } else { "missed" },
            if missed { "missed" } else { "met" }
        ),
    )
}

/// The main character's swoop on TSL's Telos track.
const TELOS: Swoop = Swoop {
    height: 3.8,
    radius: 2.0,
};

/// The reach the session gives an accel pad on TSL's Telos track: from the
/// pad's middle to its edge (4.08 m) at the swoop's height (3.8 m).
fn telos_reach() -> f32 {
    (4.08f32 * 4.08 + 3.8 * 3.8).sqrt()
}

/// The routines `probe_sphere` calls, as `nwscript.nss` declares them.
const SPHERE_CATALOG: &str = r#"
// 0
object SWMG_GetEnemy(int nEntry);
// 1
void SWMG_SetSphereRadius(object oFollower, float fRadius);
"#;

/// The accel pad of `accel_pad`, its sphere set by a script to the 2 m it
/// already had. The pad's reach is gone after it, so the swoop meets it
/// only within the two radii again (4 m).
fn sphere_set() -> Result<Result<String, String>, String> {
    let rules = pad_race(TELOS, telos_reach(), None);
    let mut script = Asm::default();
    script.op(Op::Const(Const::Float(2.0)));
    script.op(Op::Const(Const::Int(0)));
    call(&mut script, 0, 1);
    call(&mut script, 1, 2);
    script.op(Op::Retn);
    let library = crate::probe::library(SPHERE_CATALOG, [("probe_sphere", script.build())]);
    let mut world = world_in(&rules, ("probe", "tsl"), Vec::new(), library)?;
    let before = course_of(&mut world)?.pad_reach(1);
    let mut state = world.script_state().clone();
    state
        .pending
        .push_back(Pending::new("probe_sphere", ObjectId(super::id(0, 0))));
    world.set_script_state(state);
    advance(&mut world, 0, 1, &TickInput::default());
    let course = course_of(&mut world)?;
    let pad = &course.movers[1];
    let after = course.pad_reach(1);
    let faults = world.script_report().faults.len();
    Ok(check(
        (before - telos_reach()).abs() < 1e-4
            && pad.radius == 2.0
            && pad.reach == 0.0
            && after == 4.0
            && faults == 0,
        format!(
            "the pad is met within {before:.2} m before the script and {after:.2} m after it \
             (its sphere {} m, its reach {} m, {faults} faults)",
            pad.radius, pad.reach
        ),
    ))
}

/// The race of `accel_pad` written as this build writes it, then read as
/// the snapshot before `FIX_1052`, which has no reach. Every mover reads
/// reach 0 and the rest as written.
fn old_snapshot() -> Result<String, String> {
    use crate::wire::{Reader, Versions, Writer};
    let course = Course::new(&pad_race(TELOS, telos_reach(), None));
    let with_reach = |reach: f32| {
        let mut course = course.clone();
        for mover in &mut course.movers {
            mover.reach = reach;
        }
        course
    };
    let bytes = |course: &Course| {
        let mut out = Writer::default();
        course.encode(&mut out);
        out.0
    };
    // Every byte of a reach differs between these two encodings, so the
    // bytes that differ are exactly the reaches.
    let ones = bytes(&with_reach(f32::from_bits(0x0101_0101)));
    let twos = bytes(&with_reach(f32::from_bits(0x0202_0202)));
    let old: Vec<u8> = bytes(&course)
        .into_iter()
        .zip(ones.iter().zip(&twos))
        .filter(|(_, (one, two))| one == two)
        .map(|(byte, _)| byte)
        .collect();
    let cut = ones.len() - old.len();
    let versions = Versions {
        snapshot: crate::since::snapshot::FIX_1052.1 - 1,
        ..Versions::THIS_BUILD
    };
    let mut input = Reader::new("snapshot", &old).with_versions(versions);
    let read = Course::decode(&mut input).map_err(|why| why.to_string())?;
    input.finish().map_err(|why| why.to_string())?;
    let kept = again(&course)? == course;
    check(
        cut == 4 * course.movers.len() && read == with_reach(0.0) && kept,
        format!(
            "{cut} bytes of reach cut for {} movers; the old snapshot's pad reach {} m, \
             the rest as written: {}; this build's reads back the same: {kept}",
            course.movers.len(),
            read.movers[1].reach,
            read == with_reach(0.0)
        ),
    )
}

/// A buoy (K1's, 2.44 m half its width) met only where the swoop's middle
/// passes into its box: 3 m from its middle the swoop passes, 2 m from it
/// the swoop meets it.
fn buoy() -> Result<String, String> {
    let buoy = Obstacle {
        model: "probe_buoy".into(),
        name: "PROBE_BUOY".into(),
        position: [0.0, 20.0, 0.0],
        centre: [0.0, 20.0, 8.5],
        extent: [2.44, 4.24, 8.5],
        hooks: super::Hooks::default(),
    };
    let passed = !passing(3.0, Some(buoy.clone())).contains(&Hook::HitObstacle);
    let met = passing(2.0, Some(buoy)).contains(&Hook::HitObstacle);
    check(
        passed && met,
        format!(
            "a buoy's middle 3 m to the side: {}; 2 m to the side: {}",
            if passed { "passed" } else { "met" },
            if met { "met" } else { "passed" }
        ),
    )
}
