//! Checks of a slide alone (`super`), for `kjk sim probes --only "classic
//! force"`: its direction and its length, the stairs it goes up, and what an
//! edge of the floor does to it.

use std::sync::Arc;

use collision::{Bodies, Body, Contents, LevelBuilder, Tag, UNIT};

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
/// A place one metre behind a body, as high as the body is (metres).
const BEHIND: Vec3 = [-1.0, 0.0, 0.0];
/// Where the first step of a stair begins, how many steps it has, and how
/// far a body that goes up the whole stair gets at least (metres).
const FIRST_M: f32 = 1.0;
const STEPS: u16 = 6;
const UP_M: f32 = 4.9;

/// How far a slide may end from where it should (metres): it lasts whole
/// milliseconds, in each of which it goes 0.025 m.
const OFF_M: f32 = 0.015;

/// A surface 4 m wide across X, from the first place (its X and its height, in
/// metres) to the second.
fn quad([a, b]: [(f32, f32); 2]) -> [[Vec3; 3]; 2] {
    let [near, far] = [a, b].map(|(x, z)| ([x, -2.0, z], [x, 2.0, z]));
    [[near.0, far.0, far.1], [near.0, far.1, near.1]]
}

/// A stair up along +X with a floor before and behind it, 4 m wide.
fn stair((rise, depth): (f32, f32), ramp: bool) -> Level {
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

/// How far along +X a slide goes on `level` with steps of `msec`, after a push
/// from a place `beside` the body's middle (metres). `bodies` stand there too.
fn slid_m(level: &Level, (beside, bodies): (Vec3, &[Body]), msec: u32) -> f32 {
    let mut ps = pushed(beside);
    level.with(None, |world| {
        super::measure(level, &Bodies::new(world, bodies), &mut ps, BOOK);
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
        let (walked, slid) = (walked_m(&level, msec), slid_m(&level, (BEHIND, &[]), msec));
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

/// A floor 4 m wide that ends at `edge_m` along +X, with the wall that a level
/// has along every edge of its walkable floor. `beside` adds a surface each,
/// from one place to another, made of the contents named.
fn ledge(edge_m: f32, beside: &[([(f32, f32); 2], Contents)]) -> Level {
    let floor = quad([(-3.0, 0.0), (edge_m, 0.0)]);
    let mut builder = LevelBuilder::new();
    let surfaces = beside.iter().map(|(ends, of)| (quad(*ends), *of));
    for (triangles, of) in std::iter::once((floor, Contents::SOLID)).chain(surfaces) {
        for triangle in triangles {
            builder.triangle(triangle, Tag::level(of, 1));
        }
    }
    let wall_m = edge_m + BOOK.movement.body.half_width * UNIT;
    builder.aabb(
        [wall_m, -2.0, -0.1],
        [wall_m + 0.1, 2.0, 100.0],
        Tag::level(Contents::WALK_CLIP, 0),
    );
    let nav = collision::nav::NavMesh::build(&floor, crate::walk::CLEARANCE * UNIT);
    Level::new(
        "ledge",
        Arc::new(builder.build()),
        Arc::new(AnimTable::stand_in()),
    )
    .with_nav(nav)
}

/// A push from a place beside a body, how much of the 5 m its way along the
/// floor is, and which way it goes. The way is 5 m long in a straight line from
/// that place, so it is shorter along the floor when the place is higher or
/// lower. A body that stands on the place goes along +X.
const PUSHES: [(&str, Vec3, [f32; 2]); 7] = [
    ("level", [-3.0, 0.0, 0.0], [1.0, 0.0]),
    ("to a side", [0.0, 1.5, 0.0], [0.0, -1.0]),
    ("from below", [-3.0, 0.0, -4.0], [0.6, 0.0]),
    ("from above", [-4.0, 0.0, 3.0], [0.8, 0.0]),
    ("from the same place", [0.0, 0.0, 0.0], [1.0, 0.0]),
    ("from a little lower", [0.0, 0.01, -0.2], [1.0, 0.0]),
    ("from right above", [0.0, 0.0, 2.0], [0.0, 0.0]),
];

/// Each of `PUSHES` begins as it says, and a slide along +X goes as far as it
/// says.
fn direction() -> Found {
    let push = &BOOK.force.push.classic;
    let level = ledge(12.0, &[]);
    let mut wrong = Vec::new();
    for (name, beside, [x, y]) in PUSHES {
        let [vx, vy, vz] = math::scale(pushed(beside).velocity, UNIT / push.speed_mps);
        if (vx - x).abs() > 1e-3 || (vy - y).abs() > 1e-3 || vz != 0.0 {
            wrong.push(format!("{name}: {vx:.2}, {vy:.2}, {vz:.2}"));
        }
        for msec in STEPS_MS {
            let went = slid_m(&level, (beside, &[]), msec);
            if (went - x * push.distance_m).abs() > OFF_M {
                wrong.push(format!("{name}: {went:.2} m at {msec} ms a step"));
            }
        }
    }
    check(
        wrong.is_empty(),
        format!("{} pushes, wrong {wrong:?}", PUSHES.len()),
    )
}

/// A body does not slide when its way leads over an open edge of the floor, 3 m
/// away. It slides to a wall or a creature that stands there, and up to 0.35 m
/// from blocked floor. A wall that is only drawn does not count, because the
/// games do not know it.
fn edges() -> Found {
    const EDGE_M: f32 = 3.0;
    let blocked = Contents::SOLID | Contents::NONWALK;
    let wall = |x: f32, of| ([(x, 0.0), (x, 3.0)], of);
    let half = BOOK.movement.body.half_width * UNIT;
    let creature = Body {
        entity: 7,
        min: [EDGE_M - 0.8, -0.4, 0.0],
        max: [EDGE_M, 0.4, 1.8],
        contents: Contents::BODY,
    };
    // From here a slide is half as long, and ends before the edge.
    let above = [-1.0, 0.0, 3f32.sqrt()];
    let cases = [
        ("an open edge", vec![], None, BEHIND, 0.0),
        (
            "a drawn wall",
            vec![wall(EDGE_M + 0.1, Contents::SOLID)],
            None,
            BEHIND,
            0.0,
        ),
        (
            "a wall",
            vec![wall(EDGE_M, blocked)],
            None,
            BEHIND,
            EDGE_M - half,
        ),
        (
            "blocked floor",
            vec![([(EDGE_M, 0.0), (EDGE_M + 2.0, 0.0)], blocked)],
            None,
            BEHIND,
            EDGE_M - BOOK.walking.walkmesh.radius_m,
        ),
        (
            "a creature",
            vec![],
            Some(creature),
            BEHIND,
            EDGE_M - 0.8 - half,
        ),
        ("an edge further away", vec![], None, above, 2.5),
    ];
    let (mut wrong, mut told) = (false, Vec::new());
    for (name, beside, body, from, expected) in cases {
        let level = ledge(EDGE_M, &beside);
        for msec in STEPS_MS {
            let went = slid_m(&level, (from, body.as_slice()), msec);
            wrong |= (went - expected).abs() > OFF_M;
            told.push(format!("{name}: {went:.2} of {expected:.2} m"));
        }
    }
    check(!wrong, told.join("; "))
}

pub fn probes() -> Checks {
    vec![
        ("slide_direction_and_length", direction()),
        ("slide_stays_off_an_open_edge", edges()),
        ("slide_up_the_stairs_a_run_goes_up", stairs()),
    ]
}
