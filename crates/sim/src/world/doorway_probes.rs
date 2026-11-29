//! The probe of a route through a doorway whose walkable floor runs on under
//! the wall beside it (`kjk sim probes --only doorway`; `walk::fit_legs`),
//! no install: two rooms joined by a doorway, its floor wider than its
//! opening, the jamb on one side standing over the floor. A route from one
//! room to the other along the jamb's side keeps every leg one a standing
//! body walks straight along (Nar Shaddaa's refugee quad: the upper level's
//! doors, routed at their far ends, held the Exile against the wall).

use std::sync::Arc;

use collision::{Contents, LevelBuilder, Tag, UNIT};

use crate::math::Vec3;
use crate::motion::AnimTable;
use crate::probe::{Checks, check};
use crate::world::Level;

pub fn probes() -> Checks {
    vec![
        ("doorway_legs_pass_the_jamb", legs_pass()),
        (
            "false_doorway_behind_wall_is_pruned",
            false_doorway_pruned(),
        ),
        ("a_prune_keeps_a_stepped_seam_open", stepped_seam_kept()),
    ]
}

/// A cell's side (metres) and the rooms' floor: from x to x, from y to y.
const CELL: f32 = 0.5;
const ROOM_Y: [f32; 2] = [-2.0, 2.0];
const WEST_X: [f32; 2] = [-4.0, -0.5];
const EAST_X: [f32; 2] = [0.5, 4.0];
/// The doorway's floor (metres): through the wall, from y to y.
const DOOR_X: [f32; 2] = [-0.5, 0.5];
const DOOR_FLOOR_Y: [f32; 2] = [-1.0, 1.5];
/// The jambs (metres, from y to y): the south one at the floor's edge, the
/// north one standing a metre over the doorway's floor.
const SOUTH_JAMB_Y: [f32; 2] = [-2.0, -1.0];
const NORTH_JAMB_Y: [f32; 2] = [0.5, 2.0];
const WALL_HIGH: f32 = 3.0;
/// Where the walk starts and ends (metres, soles), along the north side.
const START: [f32; 2] = [-3.0, 1.5];
const GOAL: [f32; 2] = [3.0, 1.5];

/// The two triangles of each cell of `x` by `y` (metres) on the floor.
fn cells(x: [f32; 2], y: [f32; 2]) -> Vec<[Vec3; 3]> {
    cells_at(x, y, 0.0)
}

/// The two triangles of each cell of `x` by `y` (metres) on a floor `z`
/// metres high.
fn cells_at(x: [f32; 2], y: [f32; 2], z: f32) -> Vec<[Vec3; 3]> {
    let count = |[from, to]: [f32; 2]| ((to - from) / CELL) as usize;
    (0..count(x))
        .flat_map(|i| (0..count(y)).map(move |j| (i, j)))
        .flat_map(|(i, j)| {
            let (cx, cy) = (x[0] + i as f32 * CELL, y[0] + j as f32 * CELL);
            let [a, b, c, d] = [
                (cx, cy),
                (cx + CELL, cy),
                (cx + CELL, cy + CELL),
                (cx, cy + CELL),
            ]
            .map(|(x, y)| [x, y, z]);
            [[a, b, c], [a, c, d]]
        })
        .collect()
}

/// The collision of a floor of `triangles` and solid boxes `walls` (each
/// its low and its high corner, metres).
fn collision_of(triangles: &[[Vec3; 3]], walls: &[(Vec3, Vec3)]) -> Arc<collision::Level> {
    let mut builder = LevelBuilder::new();
    let solid = Tag::level(Contents::SOLID, 1);
    for &triangle in triangles {
        builder.triangle(triangle, solid);
    }
    for &(low, high) in walls {
        builder.aabb(low, high, solid);
    }
    Arc::new(builder.build())
}

fn level() -> Level {
    let triangles: Vec<[Vec3; 3]> = [(WEST_X, ROOM_Y), (EAST_X, ROOM_Y), (DOOR_X, DOOR_FLOOR_Y)]
        .into_iter()
        .flat_map(|(x, y)| cells(x, y))
        .collect();
    let jambs = [SOUTH_JAMB_Y, NORTH_JAMB_Y]
        .map(|[low, high]| ([DOOR_X[0], low, 0.0], [DOOR_X[1], high, WALL_HIGH]));
    let nav = collision::nav::NavMesh::build(&triangles, crate::walk::CLEARANCE * UNIT);
    Level::new(
        "doorway",
        collision_of(&triangles, &jambs),
        Arc::new(AnimTable::stand_in()),
    )
    .with_nav(nav)
}

/// The origin (units) of a character standing at `(x, y)` (metres) on the
/// floor.
fn origin_at([x, y]: [f32; 2]) -> Vec3 {
    [x / UNIT, y / UNIT, -crate::motion::SOLE_Z]
}

fn legs_pass() -> Result<String, String> {
    let level = level();
    let from = origin_at(START);
    let corners = crate::walk::route(&level, from, origin_at(GOAL), &|_| {
        crate::snapshot::ObjectState::default()
    })
    .ok_or("no route through the doorway")?;
    let points: Vec<Vec3> = std::iter::once(from)
        .chain(corners.iter().copied())
        .collect();
    let blocked = points
        .windows(2)
        .filter(|leg| !level.leg_fits_level(leg[0], leg[1]))
        .count();
    let shown: Vec<String> = corners
        .iter()
        .map(|c| format!("({:.2}, {:.2})", c[0] * UNIT, c[1] * UNIT))
        .collect();
    check(
        blocked == 0,
        format!(
            "{} corners {}, {blocked} legs the body does not pass (the jamb from y {})",
            corners.len(),
            shown.join(" "),
            NORTH_JAMB_Y[0]
        ),
    )
}

/// Two rooms joined by a real open doorway (south) and a shorter 0.77 m
/// walkmesh seam completely behind a `Contents::SOLID` wall (north), as in
/// Relighting TSL's replaced `101PERt.wok` beside the Peragus brig door.
/// `NavMesh::mark` prunes the wall-blocked portal so routes take the open
/// doorway without hitting the wall.
fn false_doorway_pruned() -> Result<String, String> {
    let room_a = cells([-4.0, -0.5], [-2.0, 2.0]);
    let room_b = cells([0.5, 4.0], [-2.0, 2.0]);
    let open_door = cells([-0.5, 0.5], [-1.5, -0.5]);
    // 0.77 m seam behind a solid wall (north side: y in 0.73..1.50).
    let false_door = vec![
        [[-0.5, 0.73, 0.0], [0.5, 0.73, 0.0], [0.5, 1.50, 0.0]],
        [[-0.5, 0.73, 0.0], [0.5, 1.50, 0.0], [-0.5, 1.50, 0.0]],
    ];
    let triangles: Vec<[Vec3; 3]> = room_a
        .into_iter()
        .chain(room_b)
        .chain(open_door)
        .chain(false_door)
        .collect();
    // Dividing wall covering everything except the open south doorway (-1.5..-0.5).
    let world_level = collision_of(
        &triangles,
        &[
            ([-0.5, -2.0, 0.0], [0.5, -1.5, WALL_HIGH]),
            ([-0.5, -0.5, 0.0], [0.5, 2.0, WALL_HIGH]),
        ],
    );
    let mut nav = collision::nav::NavMesh::build(&triangles, crate::walk::CLEARANCE * UNIT);
    nav.mark(&world_level);
    let level = Level::new(
        "false_doorway",
        world_level,
        Arc::new(AnimTable::stand_in()),
    )
    .with_nav(nav);
    let from = origin_at([-2.0, 1.1]);
    let to = origin_at([2.0, 1.1]);
    let corners = crate::walk::route(&level, from, to, &|_| {
        crate::snapshot::ObjectState::default()
    })
    .ok_or("no route through open doorway")?;
    let points: Vec<Vec3> = std::iter::once(from)
        .chain(corners.iter().copied())
        .collect();
    let blocked = points
        .windows(2)
        .filter(|leg| !level.leg_fits_level(leg[0], leg[1]))
        .count();
    let cross_y: Vec<f32> = corners.iter().map(|c| c[1] * UNIT).collect();
    let through_open = cross_y.iter().any(|&y| y < -0.5);
    check(
        blocked == 0 && through_open,
        format!("blocked legs {blocked}, corners y {cross_y:?}"),
    )
}

/// How far (metres) the east room's floor stands above the west room's in
/// `stepped_seam_kept`: more than a tenth of a metre, within a seam's rise.
const SEAM_STEP: f32 = 0.2;

/// Two rooms whose floors meet along a seam with a step of `SEAM_STEP`, and
/// a wall across the far end of the west room that prunes every portal
/// through it (`NavMesh::mark`). After the prune, the portals' ends are
/// stepped off the walls the bake found and the pruned stretches alone, so
/// every portal more than 1.5 m from the pruned wall turns where it turned
/// before. The seam stays open: it does not become a wall.
fn stepped_seam_kept() -> Result<String, String> {
    let triangles: Vec<[Vec3; 3]> = cells_at([-4.0, 0.0], ROOM_Y, 0.0)
        .into_iter()
        .chain(cells_at([0.0, 4.0], ROOM_Y, SEAM_STEP))
        .collect();
    let wall = ([-3.6, ROOM_Y[0], 0.0], [-3.4, ROOM_Y[1], WALL_HIGH]);
    let mut nav = collision::nav::NavMesh::build(&triangles, crate::walk::CLEARANCE * UNIT);
    // Each portal of a face well away from the wall: its face, where it
    // leads, and the ends a body turns round.
    let rounds = |nav: &collision::nav::NavMesh| -> Vec<(usize, u32, Vec3, Vec3)> {
        (nav.faces.iter().enumerate())
            .filter(|(_, face)| face.centre[0] > wall.1[0] + 1.5)
            .flat_map(|(at, face)| {
                (face.portals.iter())
                    .map(move |portal| (at, portal.to, portal.a_round, portal.b_round))
            })
            .collect()
    };
    let portals = |nav: &collision::nav::NavMesh| -> usize {
        nav.faces.iter().map(|face| face.portals.len()).sum()
    };
    let (baked, baked_portals) = (rounds(&nav), portals(&nav));
    nav.mark(&collision_of(&triangles, &[wall]));
    let (marked, marked_portals) = (rounds(&nav), portals(&nav));
    let moved: Vec<_> = (baked.iter().zip(&marked))
        .filter(|(before, after)| {
            let apart = |p: Vec3, q: Vec3| (0..3).any(|axis| (p[axis] - q[axis]).abs() > 1e-4);
            before.0 != after.0
                || before.1 != after.1
                || apart(before.2, after.2)
                || apart(before.3, after.3)
        })
        .map(|(before, after)| (before.0, before.2, after.2, before.3, after.3))
        .collect();
    check(
        nav.seams > 0
            && marked_portals < baked_portals
            && baked.len() == marked.len()
            && moved.is_empty(),
        format!(
            "{} seam edges, portals {baked_portals} then {marked_portals} after the prune, {} portals away from the wall, moved {moved:?}",
            nav.seams,
            baked.len()
        ),
    )
}
