//! The probe of a character stepping down off a raised floor its walk's
//! goal is not on (`kjk sim probes --only step down`; `walk::down_to`, the
//! playthrough's driver), no install: a ledge 1 m over a floor, a wall
//! along its north edge, the goal on the floor far north. The character
//! steps down where it can walk straight over to, off the open south
//! side, not towards the floor beyond the wall (Dantooine's Enclave
//! sublevel: the Exile up on the ledge round the dung pit, held against
//! the ledge's wall). Without the wall, the floor nearest the goal is a
//! pocket that a placeable shuts in on every side, and the character steps
//! down past it, onto floor from which a way leads to the goal (the same
//! sublevel: the Exile beside the dung heaps).

use std::sync::Arc;

use collision::{Contents, LevelBuilder, Tag, UNIT};

use crate::math::Vec3;
use crate::motion::AnimTable;
use crate::probe::{Checks, check};
use crate::world::Level;

pub fn probes() -> Checks {
    vec![
        ("steps_down_where_it_can_walk", steps_down()),
        ("steps_down_where_a_way_leads_on", steps_past_a_pocket()),
    ]
}

/// The floor's cells (metres): its extent and a cell's side.
const FLOOR_X: [f32; 2] = [-5.0, 5.0];
const FLOOR_Y: [f32; 2] = [-4.0, 7.0];
const CELL: f32 = 0.5;
/// The ledge's half side and height (metres), round the origin.
const LEDGE_HALF: f32 = 1.0;
const LEDGE_HIGH: f32 = 1.0;
/// The wall along the ledge's north edge (metres): from y to y, its height.
const WALL_Y: [f32; 2] = [1.0, 1.4];
const WALL_HIGH: f32 = 3.0;
/// The pocket (metres), as far north as a character steps down to: its half
/// width, from y to y, and how wide the band round it is that the placeable
/// covers. The floor then runs on north to `FAR_Y`, and the goal is on it.
const POCKET_HALF: f32 = 1.0;
const POCKET_Y: [f32; 2] = [5.0, 6.5];
const POCKET_BAND: f32 = 0.5;
const FAR_Y: f32 = 12.0;
const FAR_GOAL: [f32; 2] = [0.0, 11.0];
/// Where the character stands on the ledge and where its goal is
/// (metres, soles).
const ON_LEDGE: [f32; 2] = [0.0, 0.5];
const GOAL: [f32; 2] = [0.0, 6.5];

/// The two triangles of the cell at `(x, y)` (its south-west corner),
/// `z` high.
fn cell(x: f32, y: f32, z: f32) -> [[Vec3; 3]; 2] {
    let [a, b, c, d] =
        [(x, y), (x + CELL, y), (x + CELL, y + CELL), (x, y + CELL)].map(|(x, y)| [x, y, z]);
    [[a, b, c], [a, c, d]]
}

/// The cells of `x` by `y` (metres) at `z`, but those `keep` turns down.
fn cells(x: [f32; 2], y: [f32; 2], z: f32, keep: impl Fn(f32, f32) -> bool) -> Vec<[Vec3; 3]> {
    let count = |[from, to]: [f32; 2]| ((to - from) / CELL) as usize;
    (0..count(x))
        .flat_map(|i| (0..count(y)).map(move |j| (i, j)))
        .map(|(i, j)| (x[0] + i as f32 * CELL, y[0] + j as f32 * CELL))
        .filter(|&(cx, cy)| keep(cx, cy))
        .flat_map(|(cx, cy)| cell(cx, cy, z))
        .collect()
}

/// The ledge over the floor, with the wall along its north edge or with the
/// pocket.
fn level(pocket: bool) -> Level {
    let side = -LEDGE_HALF..LEDGE_HALF;
    let under_ledge = |x: f32, y: f32| side.contains(&x) && side.contains(&y);
    let floor_y = [FLOOR_Y[0], if pocket { FAR_Y } else { FLOOR_Y[1] }];
    let mut triangles = cells(FLOOR_X, floor_y, 0.0, |x, y| !under_ledge(x, y));
    let ledge = [-LEDGE_HALF, LEDGE_HALF];
    triangles.extend(cells(ledge, ledge, LEDGE_HIGH, |_, _| true));
    let mut builder = LevelBuilder::new();
    let solid = Tag::level(Contents::SOLID, 1);
    for &triangle in &triangles {
        builder.triangle(triangle, solid);
    }
    builder.aabb(
        [-LEDGE_HALF, -LEDGE_HALF, 0.0],
        [LEDGE_HALF, LEDGE_HALF, LEDGE_HIGH],
        solid,
    );
    if !pocket {
        builder.aabb(
            [FLOOR_X[0], WALL_Y[0], 0.0],
            [FLOOR_X[1], WALL_Y[1], WALL_HIGH],
            solid,
        );
    }
    let mut nav = collision::nav::NavMesh::build(&triangles, crate::walk::CLEARANCE * UNIT);
    for face in &mut nav.faces {
        if pocket && in_pocket(face.centre, POCKET_BAND) && !in_pocket(face.centre, 0.0) {
            face.entity = Some(0);
        }
    }
    Level::new(
        "step_down",
        Arc::new(builder.build()),
        Arc::new(AnimTable::stand_in()),
    )
    .with_nav(nav)
}

/// Whether `(x, y)` (metres) is in the pocket or within `band` of it.
fn in_pocket([x, y, _]: Vec3, band: f32) -> bool {
    x.abs() < POCKET_HALF + band && y > POCKET_Y[0] - band && y < POCKET_Y[1] + band
}

/// The origin (units) of a character standing at `feet` (metres).
fn origin_at([x, y, z]: Vec3) -> Vec3 {
    [x / UNIT, y / UNIT, z / UNIT - crate::motion::SOLE_Z]
}

/// Where the character stands, and its goal (origins, units).
fn from_and_goal(goal: [f32; 2]) -> [Vec3; 2] {
    [
        origin_at([ON_LEDGE[0], ON_LEDGE[1], LEDGE_HIGH]),
        origin_at([goal[0], goal[1], 0.0]),
    ]
}

fn steps_down() -> Result<String, String> {
    let level = level(false);
    let [from, goal] = from_and_goal(GOAL);
    let spot = crate::walk::down_to(&level, from, goal).ok_or("no spot to step down to")?;
    let (y, passes) = (spot[1] * UNIT, level.passes(from, spot));
    check(
        passes && y < WALL_Y[0],
        format!(
            "steps down towards y {y:.2} m (the wall at {WALL_Y:?}), a straight walk there: {passes}"
        ),
    )
}

fn steps_past_a_pocket() -> Result<String, String> {
    let level = level(true);
    let [from, goal] = from_and_goal(FAR_GOAL);
    let leading = crate::walk::leading_to(&level, goal, &|_| crate::ObjectState::default());
    let spots = [&[][..], &leading].map(|leading| {
        crate::walk::down_to_leading(&level, from, goal, leading).map(|at| at.map(|v| v * UNIT))
    });
    let [Some(nearest), Some(spot)] = spots else {
        return Err(format!("no spot to step down to: {spots:?}"));
    };
    let leads = crate::walk::on_faces(&level, spot.map(|v| v / UNIT), &leading);
    check(
        in_pocket(nearest, 0.0) && !in_pocket(spot, 0.0) && leads,
        format!(
            "the floor nearest the goal {nearest:.2?}; steps down to {spot:.2?}, a way leads on: {leads}"
        ),
    )
}
