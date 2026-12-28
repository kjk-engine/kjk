//! The probes of a body freed from the level (`kjk sim probes unbury`):
//! where `move_body` puts a body whose box stands inside a wall or a
//! ceiling. A KOTOR room is drawn as a shell of triangles, each solid only
//! a centimetre deep, with hollows behind it between the room and the rooms
//! beside it. The Ebon Hawk's corridor is such a shell. A Force jump there
//! left a body hanging with its head in the arched ceiling, and a body
//! freed into the nearest spot with room for it was put through the shell
//! into the hollow behind it (TSL 003ebo, bug report of 2026-12-17).
//!
//! The level is a corridor 1.6 m wide and 2 m high, drawn as triangles,
//! inside a hull 6 m wide and 5 m high, with a hollow between them.

use crate::math::DetFloat as _;
use collision::{Contents, Level, LevelBuilder, TRIANGLE_DEPTH, Tag, UNIT};

use super::{AnimTable, HALF_WIDTH, MotionState, SOLE_Z, STAND_HEIGHT, move_body};
use crate::math::Vec3;
use crate::probe::{Checks, check};

/// Half the corridor's width, its height, and its half length (metres).
const HALF_ACROSS_M: f32 = 0.8;
const HIGH_M: f32 = 2.0;
const HALF_LONG_M: f32 = 4.0;
/// Half the hull's width and its height (metres).
const HULL_HALF_ACROSS_M: f32 = 3.0;
const HULL_HIGH_M: f32 = 5.0;
/// How far the body's box stands into the wall or the ceiling (units).
const BURIED: f32 = 4.0;
/// How far the body's head stands into the ceiling's triangle when it only
/// grazes it (units): less than the quarter unit the ground probe looks
/// down.
const GRAZED: f32 = 0.1;
/// The step's length (milliseconds), and how many steps a body has to
/// come to rest on the floor.
const STEP_MS: u32 = 8;
const SETTLE_STEPS: usize = 250;

/// A flat four-cornered face of the corridor, as two drawn triangles.
fn face(builder: &mut LevelBuilder, corners: [[f32; 3]; 4]) {
    let [a, b, c, d] = corners;
    let tag = Tag::level(Contents::SOLID, 0);
    builder.triangle([a, b, c], tag);
    builder.triangle([a, c, d], tag);
}

/// The corridor along X, its walls and ceiling drawn triangles, in the
/// hull, which closes the hollow round it, on one floor. The ceiling's
/// triangles face up, so their slab hangs under `HIGH_M`.
fn corridor() -> Level {
    let mut builder = LevelBuilder::new();
    let solid = Tag::level(Contents::SOLID, 0);
    let (x, y, z) = (HALF_LONG_M, HALF_ACROSS_M, HIGH_M);
    let (hx, hy, hz) = (HALF_LONG_M + 0.2, HULL_HALF_ACROSS_M, HULL_HIGH_M);
    builder.aabb([-hx, -hy - 0.2, -1.0], [hx, hy + 0.2, 0.0], solid);
    for side in [-1.0, 1.0] {
        face(
            &mut builder,
            [
                [-x, side * y, 0.0],
                [x, side * y, 0.0],
                [x, side * y, z],
                [-x, side * y, z],
            ],
        );
        let (near, far) = (side * hy, side * (hy + 0.2));
        builder.aabb([-hx, near.fmin(far), 0.0], [hx, near.fmax(far), hz], solid);
        builder.aabb(
            [side * hx - 0.1, -hy, 0.0],
            [side * hx + 0.1, hy, hz],
            solid,
        );
    }
    face(
        &mut builder,
        [[-x, -y, z], [x, -y, z], [x, y, z], [-x, y, z]],
    );
    builder.aabb([-hx, -hy - 0.2, hz], [hx, hy + 0.2, hz + 0.2], solid);
    builder.build()
}

pub fn probes() -> Checks {
    let level = corridor();
    vec![
        ("unbury_ceiling_grazed_falls", fell_from_the_ceiling(&level)),
        (
            "unbury_ceiling_frees_under_it",
            freed_under_the_ceiling(&level),
        ),
        (
            "unbury_wall_frees_into_the_room",
            freed_from_the_wall(&level),
        ),
        (
            "unbury_keeps_inside_the_walkmesh_edge",
            kept_inside_the_edge(),
        ),
    ]
}

/// A body whose middle is shut in a window's frame, half a metre from a
/// wall of the walkmesh's edge (10 cm thick), with nothing beyond that wall
/// and the frame's bulk on the room's side (Citadel Station's sloped
/// windows). The nearest spot with room for its box is past the wall, where
/// no floor is. The body is not put there.
fn kept_inside_the_edge() -> Result<String, String> {
    /// Where the edge's wall begins, along Y (metres).
    const EDGE_M: f32 = 0.5;
    let mut builder = LevelBuilder::new();
    let solid = Tag::level(Contents::SOLID, 0);
    builder.aabb([-4.0, -4.0, -1.0], [4.0, EDGE_M, 0.0], solid);
    builder.aabb([-4.0, -4.0, 0.0], [4.0, 0.1, 4.0], solid);
    builder.aabb(
        [-4.0, EDGE_M, -1.0],
        [4.0, EDGE_M + 0.1, 4.0],
        Tag::level(Contents::WALK_CLIP, 0),
    );
    let (_, rest) = settle(&builder.build(), [0.0, 0.0, -SOLE_Z + 0.25]);
    let across = rest.origin[1] * UNIT;
    check(
        across < EDGE_M,
        format!("the body comes to rest {across:.2} m along, the edge's wall at {EDGE_M} m"),
    )
}

/// Where a body let go at `origin` (units) stands after the steps it takes
/// to come to rest, with no keys: the origin after its first step, and
/// after the rest.
fn settle(level: &Level, origin: Vec3) -> (Vec3, MotionState) {
    let anims = AnimTable::stand_in();
    let mut ps = MotionState::standing(origin, 0.0);
    ps.ground = None;
    let command = Default::default();
    let mut time_ms = 0;
    let mut first = None;
    for _ in 0..SETTLE_STEPS {
        time_ms += u64::from(STEP_MS);
        move_body(&mut ps, &command, STEP_MS, time_ms, level, &anims, None);
        first.get_or_insert(ps.origin);
    }
    (first.unwrap_or(origin), ps)
}

/// Whether a body standing at `origin` (units) has its box inside the
/// corridor: between its walls and under its ceiling.
fn in_corridor(origin: Vec3) -> bool {
    let across = origin[1].abs() + HALF_WIDTH;
    let top = origin[2] + STAND_HEIGHT;
    across * UNIT <= HALF_ACROSS_M && top * UNIT <= HIGH_M
}

/// Whether a body has come to rest standing on the corridor's floor.
fn on_floor(rest: &MotionState) -> bool {
    rest.ground.is_some() && (rest.origin[2] + SOLE_Z).abs() < 1.0
}

/// A body whose head stands a tenth of a unit into the ceiling's triangle
/// (where a Force jump left the body in the Ebon Hawk's corridor). Its
/// ground probe a quarter unit down gets out of the ceiling, and its own
/// fall each step does not. The body is freed and falls to the floor.
fn fell_from_the_ceiling(level: &Level) -> Result<String, String> {
    let top = (HIGH_M - TRIANGLE_DEPTH) / UNIT + GRAZED;
    let (_, rest) = settle(level, [0.0, 0.0, top - STAND_HEIGHT]);
    let fell = (top - STAND_HEIGHT - rest.origin[2]) * UNIT;
    check(
        in_corridor(rest.origin) && on_floor(&rest),
        format!(
            "with its head {GRAZED} units into the ceiling, the body falls {fell:.2} m and stands on the floor ({})",
            on_floor(&rest),
        ),
    )
}

/// A body whose box's top stands a few units into the ceiling, in the
/// corridor's middle. No spot level with it or higher has room for its box
/// inside the corridor. The nearest that has room lies behind the wall, in
/// the hollow. The body is freed under the ceiling, and it lands on the
/// corridor's floor.
fn freed_under_the_ceiling(level: &Level) -> Result<String, String> {
    let origin = [0.0, 0.0, HIGH_M / UNIT + BURIED - STAND_HEIGHT];
    let (freed, rest) = settle(level, origin);
    check(
        in_corridor(freed) && in_corridor(rest.origin) && on_floor(&rest),
        format!(
            "wedged {BURIED} units into the ceiling, the body is freed to {:.2} m across and {:.2} m up (its box inside the corridor: {}), and comes to rest at {:.2} m across on the floor ({})",
            freed[1] * UNIT,
            freed[2] * UNIT,
            in_corridor(freed),
            rest.origin[1] * UNIT,
            on_floor(&rest),
        ),
    )
}

/// A body whose box stands a few units into the corridor's wall at the
/// floor (a blow knocked it there) is freed back into the corridor beside
/// the wall, as before, and stands on the floor.
fn freed_from_the_wall(level: &Level) -> Result<String, String> {
    let across = HALF_ACROSS_M / UNIT - HALF_WIDTH + BURIED;
    let origin = [0.0, across, -SOLE_Z + 0.25];
    let (freed, rest) = settle(level, origin);
    let moved = (across - freed[1]) * UNIT;
    check(
        in_corridor(freed) && on_floor(&rest) && moved < 0.2,
        format!(
            "{BURIED} units into the wall, the body is freed {moved:.2} m back into the corridor (its box inside it: {}), and stands on the floor ({})",
            in_corridor(freed),
            on_floor(&rest),
        ),
    )
}
