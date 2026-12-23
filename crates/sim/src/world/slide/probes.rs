//! Checks of a slide alone (`super`), for `kjk sim probes --only "classic
//! force"`: its direction, and the stairs it goes up.

use std::sync::Arc;

use collision::{Contents, LevelBuilder, Tag, UNIT};

use crate::Level;
use crate::combat::Fighter;
use crate::input::Command;
use crate::math::{self, Vec3};
use crate::motion::{AnimTable, MotionState};
use crate::probe::{Checks, check};
use crate::script::standing;

type Found = Result<String, String>;

const BOOK: &rules::RuleBook = &rules::DEFAULTS;

/// The step lengths (ms) a slide and a walk go up the stairs with.
const STEPS_MS: [u32; 2] = [8, 33];

/// The stairs a body goes up: how high and how deep each step is (metres). Each
/// is tried with a walkmesh, which is a ramp over the steps, and without one.
const STAIRS: [(f32, f32); 8] = [
    (0.15, 0.30),
    (0.20, 0.25),
    (0.25, 0.25),
    (0.30, 0.30),
    (0.30, 0.15),
    (0.40, 0.40),
    (0.40, 0.20),
    (0.45, 0.30),
];
/// Where the first step of a stair begins, how many steps it has, and how
/// far a body that goes up the whole stair gets at least (metres).
const FIRST_M: f32 = 1.0;
const STEPS: u16 = 6;
const UP_M: f32 = 4.9;

/// A stair up along +X with a floor before and behind it, 4 m wide.
fn stair((rise, depth): (f32, f32), ramp: bool) -> Level {
    let quad = |[a, b]: [(f32, f32); 2]| {
        let [near, far] = [a, b].map(|(x, z)| ([x, -2.0, z], [x, 2.0, z]));
        [[near.0, far.0, far.1], [near.0, far.1, near.1]]
    };
    let foot = |n: u16| FIRST_M + depth * f32::from(n);
    let mut builder = LevelBuilder::new();
    let mut solid = |ends| {
        for triangle in quad(ends) {
            builder.triangle(triangle, Tag::level(Contents::SOLID, 1));
        }
    };
    solid([(-3.0, 0.0), (FIRST_M, 0.0)]);
    for n in 0..STEPS {
        let (low, high) = (rise * f32::from(n), rise * f32::from(n + 1));
        let end = if n + 1 == STEPS { 12.0 } else { foot(n + 1) };
        // The front of the step, which faces the one who comes up, and its top.
        solid([(foot(n), low), (foot(n), high)]);
        solid([(foot(n), high), (end, high)]);
    }
    let level = Level::new(
        "stair",
        Arc::new(builder.build()),
        Arc::new(AnimTable::stand_in()),
    );
    if !ramp {
        return level;
    }
    let top = rise * f32::from(STEPS);
    let ways = [
        [(-3.0, 0.0), (FIRST_M, 0.0)],
        [(FIRST_M, 0.0), (foot(STEPS), top)],
        [(foot(STEPS), top), (12.0, top)],
    ];
    let floor: Vec<_> = ways.into_iter().flat_map(quad).collect();
    level.with_nav(collision::nav::NavMesh::build(
        &floor,
        crate::walk::CLEARANCE * UNIT,
    ))
}

/// A body that stands at the foot of the stair and faces up it.
fn standing_body() -> MotionState {
    MotionState::standing(standing([0.0; 3]), 0.0)
}

/// Begins a push at a body as `standing_body`, from a place `beside` its middle
/// (metres).
fn pushed(beside: Vec3) -> MotionState {
    let mut ps = standing_body();
    let from = math::add(ps.origin, math::scale(beside, 1.0 / UNIT));
    let mut fighter = Fighter::fresh(100, 0);
    super::start(&mut ps, &mut fighter, from, (0, 200), false, BOOK);
    ps
}

/// How far along +X a slide goes on `level` with steps of `msec`.
fn slid_m(level: &Level, msec: u32) -> f32 {
    let mut ps = pushed([-1.0, 0.0, 0.0]);
    level.with(None, |world| {
        super::measure(level, world, &mut ps, BOOK);
        while super::sliding(&ps) {
            let stepped = super::step(level, world, &mut ps, msec, BOOK);
            ps.hold_ms -= msec as i32;
            (ps.origin, ps.velocity) = (stepped.origin, stepped.velocity);
        }
    });
    ps.origin[0] * UNIT
}

/// How far along +X a run of 3 s goes on `level` with steps of `msec`.
fn walked_m(level: &Level, msec: u32) -> f32 {
    let mut ps = standing_body();
    let fighter = Fighter::fresh(100, 0);
    let ahead = Command {
        forward: 127,
        ..Command::default()
    };
    level.with(None, |world| {
        for step in 0..3000 / msec {
            let clock = (msec, u64::from(step * msec));
            let stepped = super::super::ground_nav::step_grounded_actor(
                level, world, &ps, &fighter, &ahead, true, None, clock, BOOK,
            );
            (ps.origin, ps.velocity) = (stepped.origin, stepped.velocity);
        }
    });
    ps.origin[0] * UNIT
}

/// A slide goes up every stair that a run goes up.
fn stairs() -> Found {
    let tries = || {
        let ways = STAIRS.into_iter().flat_map(|of| [(of, true), (of, false)]);
        ways.flat_map(|way| STEPS_MS.map(|msec| (way, msec)))
    };
    let (mut climbed, mut wrong) = (0, Vec::new());
    for (way, msec) in tries() {
        let level = stair(way.0, way.1);
        let (walked, slid) = (walked_m(&level, msec), slid_m(&level, msec));
        climbed += usize::from(walked >= UP_M);
        if walked >= UP_M && slid < UP_M {
            wrong.push(format!(
                "{way:?} at {msec} ms a step: walked {walked:.2} m, slid {slid:.2} m"
            ));
        }
    }
    check(
        climbed > 0 && wrong.is_empty(),
        format!(
            "a run goes up {climbed} of {}, a slide stops on {wrong:?}",
            tries().count()
        ),
    )
}

/// A push from below or above takes the whole speed along the floor, and one
/// from the place the body stands on goes along +X.
fn direction() -> Found {
    let push = &BOOK.force.push.classic;
    let cases = [
        ("level", [0.0, 3.0, 0.0], [0.0, -1.0]),
        ("from below", [0.0, 3.0, -4.0], [0.0, -1.0]),
        ("from above", [0.0, 3.0, 4.0], [0.0, -1.0]),
        ("from the same place", [0.0, 0.0, 0.0], [1.0, 0.0]),
        ("from right above", [0.0, 0.0, 2.0], [1.0, 0.0]),
    ];
    let mut wrong = Vec::new();
    for (name, centre, [x, y]) in cases {
        let [vx, vy, vz] = math::scale(pushed(centre).velocity, UNIT / push.speed_mps);
        if (vx - x).abs() > 1e-3 || (vy - y).abs() > 1e-3 || vz != 0.0 {
            wrong.push(format!("{name}: {vx:.2}, {vy:.2}, {vz:.2}"));
        }
    }
    check(
        wrong.is_empty(),
        format!("{} pushes, wrong {wrong:?}", cases.len()),
    )
}

pub fn probes() -> Checks {
    vec![
        ("slide_direction", direction()),
        ("slide_up_the_stairs_a_run_goes_up", stairs()),
    ]
}
