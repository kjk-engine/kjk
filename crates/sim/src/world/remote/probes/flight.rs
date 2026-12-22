//! How a droid flies: between its floor bounds, never inside the level,
//! leashed to the party, back behind the leader when stuck or recalled.

use super::super::super::SimWorld;
use super::super::Remotes;
use super::super::flight::{self, FLOOR_MAX_M, FLOOR_MIN_M, HALF_SIZE_M, LEASH_M};
use super::{bare, bare_on, droids};
use crate::input::{Command, Seat, TickInput, buttons};
use crate::math::DetFloat as _;
use crate::probe::{Checks, check};
use crate::snapshot::Snapshot;

pub(super) fn probes() -> Checks {
    vec![
        ("hovers_between_floor_bounds", hovers()),
        ("never_inside_the_level", outside()),
        ("stays_near_the_party", leashed()),
        ("leash_pulls_to_the_nearest", leash()),
        ("snaps_when_stuck", stuck()),
        ("recall", recall()),
        ("slides_along_walls", slides()),
        ("back_to_a_wall", backed()),
        ("stays_out_of_floor_gaps", gaps()),
        ("low_ceiling_clears_and_flies", low_ceiling()),
        ("stuck_leader_breaks_loop", stuck_leader_escapes()),
    ]
}

/// Seat 1's command: its keys (forward, right, up, buttons), looking along
/// `yaw` degrees.
fn keys(forward: i8, right: i8, up: i8, pressed: u16, yaw: f32) -> Command {
    Command {
        angles: crate::moves::view_angles(0.0, yaw),
        forward,
        right,
        up,
        buttons: pressed,
        ..Command::default()
    }
}

/// One authority step, seat 0 standing and seat 1 flying by `command`.
fn fly(world: &mut SimWorld, command: Command) -> Snapshot {
    let mut input = TickInput::default();
    input.insert(Seat(0), keys(0, 0, 0, 0, 0.0));
    input.insert(Seat(1), command);
    let tick = world.tick() + 1;
    crate::step(world, tick, &input, 8, crate::StepReason::Authority)
}

/// Seat 1's droid, flying after a first step.
fn flying() -> Result<(SimWorld, Snapshot), String> {
    let mut world = bare(2)?;
    let first = fly(&mut world, keys(0, 0, 0, 0, 0.0));
    if droids(&first) != [1] {
        return Err(format!("no droid to fly: {:?}", droids(&first)));
    }
    Ok((world, first))
}

fn droid(snapshot: &Snapshot) -> Result<[f32; 3], String> {
    snapshot
        .remote(Seat(1))
        .map(|remote| remote.at)
        .ok_or("the droid is gone".into())
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3)
        .map(|i| {
            let d = a[i] - b[i];
            d * d
        })
        .sum::<f32>()
        .sqrt()
}

/// Seat 0's body (m).
fn leader(snapshot: &Snapshot) -> Result<[f32; 3], String> {
    snapshot
        .body(Seat(0))
        .map(|entity| entity.position)
        .ok_or("no leader".into())
}

/// Held up for 300 steps it stops at most `FLOOR_MAX_M` over its floor;
/// held down, at least `FLOOR_MIN_M`.
fn hovers() -> Result<String, String> {
    let mut heights = Vec::new();
    for up in [127, -127] {
        let (mut world, mut last) = flying()?;
        for _ in 0..300 {
            last = fly(&mut world, keys(0, 0, up, 0, 0.0));
        }
        let at = droid(&last)?;
        let floor = flight::floor(world.level(), at).ok_or("no floor under the droid")?;
        heights.push(at[2] - floor);
    }
    let slack = 0.05;
    check(
        heights[0] <= FLOOR_MAX_M + slack && heights[1] >= FLOOR_MIN_M - slack,
        format!(
            "held up {:.2} m over its floor, held down {:.2} m",
            heights[0], heights[1]
        ),
    )
}

/// Flown full ahead 400 steps in each of eight ways, its middle is never
/// inside the level.
fn outside() -> Result<String, String> {
    let mut inside = Vec::new();
    for way in 0..8 {
        let yaw = way as f32 * 45.0;
        let (mut world, _) = flying()?;
        for step in 0..400 {
            let at = droid(&fly(&mut world, keys(127, 0, 0, 0, yaw)))?;
            if flight::inside(world.level(), at) {
                inside.push((yaw, step));
                break;
            }
        }
    }
    check(
        inside.is_empty(),
        format!("inside the level (yaw, step): {inside:?}"),
    )
}

/// Flown full ahead for 2000 steps it stays within `LEASH_M` of the leader.
fn leashed() -> Result<String, String> {
    let (mut world, _) = flying()?;
    let mut farthest: f32 = 0.0;
    for step in 0..2000 {
        let after = fly(&mut world, keys(127, 0, 0, 0, (step / 400) as f32 * 90.0));
        farthest = farthest.fmax(apart(droid(&after)?, leader(&after)?));
    }
    check(
        farthest <= LEASH_M + 0.5,
        format!("at most {farthest:.1} m from the leader (leash {LEASH_M} m)"),
    )
}

/// 30 m out from one member and 25 from another, it is pulled to `LEASH_M`
/// from the nearer; within the leash, or with no party, it stays.
fn leash() -> Result<String, String> {
    let party = [[0.0, 0.0, 0.0], [55.0, 0.0, 0.0]];
    let pulled = flight::leashed(&party, [30.0, 0.0, 0.0]);
    let kept = flight::leashed(&party, [10.0, 0.0, 0.0]);
    let alone = flight::leashed(&[], [99.0, 0.0, 0.0]);
    check(
        apart(pulled, [55.0 - LEASH_M, 0.0, 0.0]) < 1e-3
            && kept == [10.0, 0.0, 0.0]
            && alone == [99.0, 0.0, 0.0],
        format!("pulled to {pulled:?}, kept at {kept:?}, alone at {alone:?}"),
    )
}

/// Put inside the level, 50 m under its floor, it is back near the
/// leader the next step.
fn stuck() -> Result<String, String> {
    let (mut world, _) = flying()?;
    if let Some(remote) = world.world.resource_mut::<Remotes>().0.first_mut() {
        remote.at[2] -= 50.0;
    }
    let after = fly(&mut world, keys(0, 0, 0, 0, 0.0));
    let near = apart(droid(&after)?, leader(&after)?);
    check(
        near <= 3.0,
        format!("{near:.1} m from the leader after the snap"),
    )
}

/// Flown away for 300 steps, Use brings it back near the leader at once.
fn recall() -> Result<String, String> {
    let (mut world, _) = flying()?;
    for _ in 0..300 {
        fly(&mut world, keys(127, 0, 0, 0, 0.0));
    }
    let away = fly(&mut world, keys(0, 0, 0, 0, 0.0));
    let back = fly(&mut world, keys(0, 0, 0, buttons::USE, 0.0));
    let (was, is) = (
        apart(droid(&away)?, leader(&away)?),
        apart(droid(&back)?, leader(&back)?),
    );
    check(
        was > 5.0 && is <= 3.0,
        format!("{was:.1} m from the leader, then {is:.1} m after Use"),
    )
}

/// Flown into a wall, then along it pressed half into it, it slides along
/// the wall rather than sticking to it.
fn slides() -> Result<String, String> {
    let (mut world, _) = flying()?;
    let mut at = [0.0; 3];
    for _ in 0..400 {
        at = droid(&fly(&mut world, keys(127, 0, 0, 0, 0.0)))?;
    }
    let mut along = at;
    for _ in 0..125 {
        along = droid(&fly(&mut world, keys(127, 127, 0, 0, 0.0)))?;
    }
    let moved = apart(at, along);
    check(
        moved >= 1.5,
        format!("{moved:.2} m along the wall in a second pressed half into it"),
    )
}

/// The leader's back to a wall: recalled, the droid comes back on the
/// leader's side of it, never inside it.
fn backed() -> Result<String, String> {
    let (mut world, first) = flying()?;
    let at = leader(&first)?;
    // The wall behind seat 0 (its yaw is 0: behind is -X).
    let level = world.level().clone();
    let behind = [at[0] - 20.0, at[1], at[2] + 1.0];
    let hit = level.line(None, [at[0], at[1], at[2] + 1.0], behind);
    let wall_x = hit.end[0];
    let units = 1.0 / collision::UNIT;
    {
        let mut bodies = world.world.query::<(
            &super::super::super::Avatar,
            &mut super::super::super::Player,
        )>();
        for (avatar, mut player) in bodies.iter_mut(&mut world.world) {
            if avatar.0 == Seat(0) {
                player.0.origin[0] = (wall_x + 0.45) * units;
                player.0.view[1] = 0.0;
            }
        }
    }
    let back = droid(&fly(&mut world, keys(0, 0, 0, buttons::USE, 0.0)))?;
    let after = fly(&mut world, keys(0, 0, 0, 0, 0.0));
    let body = leader(&after)?;
    let seen = level
        .line(None, [body[0], body[1], body[2] + 1.0], back)
        .fraction
        >= 1.0;
    check(
        !flight::inside(&level, back) && back[0] > wall_x && seen,
        format!("the wall at x {wall_x:.2}, the droid back at {back:?}, the leader sees it {seen}"),
    )
}

/// Flown across a walkable platform toward a 5 m deep decorative pit sealed
/// by a `WALK_CLIP` edge wall (Telos Academy, issue 859), it stops at the
/// edge wall, hovers above the platform without dropping into the pit,
/// slides along the edge, and recalls on the platform side even when the
/// leader stands with their back to the pit.
fn gaps() -> Result<String, String> {
    use collision::{Contents, LevelBuilder, Tag, UNIT, player::HALF_WIDTH};
    use std::sync::Arc;

    let set_back = HALF_WIDTH * UNIT;
    let mut builder = LevelBuilder::new();
    let solid = Tag::level(Contents::SOLID, 1);
    let pit = Tag::level(Contents::SOLID, 0);
    // Walkable platform (x in [-6, 0]) and a 5 m pit beside it (x in [0, 6]).
    builder.aabb([-6.0, -6.0, -0.5], [0.0, 6.0, 0.0], solid);
    builder.aabb([0.0, -6.0, -5.5], [6.0, 6.0, -5.0], pit);
    builder.aabb([-0.1, -6.0, -5.5], [0.0, 6.0, 0.0], pit);
    // Outer walls so nothing leaves the room.
    builder.aabb([-6.5, -6.5, -5.5], [-6.0, 6.5, 6.0], pit);
    builder.aabb([6.0, -6.5, -5.5], [6.5, 6.5, 6.0], pit);
    builder.aabb([-6.5, -6.5, -5.5], [6.5, -6.0, 6.0], pit);
    builder.aabb([-6.5, 6.0, -5.5], [6.5, 6.5, 6.0], pit);
    // Edge wall set back from the walkable rim at x = 0, as `edges` builds it.
    builder.aabb(
        [set_back, -6.0, -0.1],
        [set_back + 0.1, 6.0, 10.0],
        Tag::level(Contents::WALK_CLIP, 0),
    );
    let ground = crate::determinism::proving_ground();
    let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
    module.entry.position = [-2.0, 0.0, 0.0];
    module.entry.yaw = 0.0;
    module.placements.clear();
    let level = crate::Level::new(
        "gaps",
        Arc::new(builder.build()),
        Arc::new(crate::world::AnimTable::stand_in()),
    )
    .with_module(module);

    let mut world = bare_on(2, level)?;
    let first = fly(&mut world, keys(0, 0, 0, 0, 0.0));
    if droids(&first) != [1] {
        return Err(format!("no droid to fly: {:?}", droids(&first)));
    }
    let max_x = set_back - HALF_SIZE_M + 0.05;
    let min_z = FLOOR_MIN_M - 0.05;
    let mut edge_at = [0.0; 3];
    for step in 0..300 {
        edge_at = droid(&fly(&mut world, keys(127, 0, 0, 0, 0.0)))?;
        if edge_at[2] < min_z || edge_at[0] > max_x {
            return Err(format!(
                "step {step} dropped/crossed edge to {edge_at:?} (max_x {max_x:.3}, min_z {min_z:.3})"
            ));
        }
    }
    let start_y = edge_at[1];
    let mut slid = edge_at;
    for step in 0..125 {
        slid = droid(&fly(&mut world, keys(127, 127, 0, 0, 0.0)))?;
        if slid[2] < min_z || slid[0] > max_x {
            return Err(format!(
                "slide step {step} dropped/crossed edge to {slid:?}"
            ));
        }
    }
    let dy = (slid[1] - start_y).abs();
    // Leader standing right at the edge with back toward the pit (yaw = 180).
    let units = 1.0 / UNIT;
    {
        let mut bodies = world.world.query::<(
            &super::super::super::Avatar,
            &mut super::super::super::Player,
        )>();
        for (avatar, mut player) in bodies.iter_mut(&mut world.world) {
            if avatar.0 == Seat(0) {
                player.0.origin[0] = -0.25 * units;
                player.0.view[1] = 180.0;
            }
        }
    }
    let step_back = |world: &mut SimWorld, pressed: u16| {
        let mut input = TickInput::default();
        input.insert(Seat(0), keys(0, 0, 0, 0, 180.0));
        input.insert(Seat(1), keys(0, 0, 0, pressed, 0.0));
        let tick = world.tick() + 1;
        crate::step(world, tick, &input, 8, crate::StepReason::Authority)
    };
    let recalled = droid(&step_back(&mut world, buttons::USE))?;
    let settled = droid(&step_back(&mut world, 0))?;
    check(
        edge_at[0] > -1.0
            && dy >= 1.0
            && recalled[0] <= max_x
            && recalled[2] >= min_z
            && settled[0] <= max_x
            && settled[2] >= min_z,
        format!(
            "at edge {edge_at:?}, slid dy={dy:.2} m, recalled {recalled:?}, next {settled:?} (max_x {max_x:.3})"
        ),
    )
}

/// In a room whose ceiling sits at 2.10 m (below the 2.31 m top of the
/// default 1.5 m lift above the leader's 0.61 m center), the remote droid
/// spawns and recalls clear of the ceiling and flies freely instead of
/// trapping itself in a `start_solid` reset loop.
fn low_ceiling() -> Result<String, String> {
    use collision::{Contents, LevelBuilder, Tag};
    use std::sync::Arc;

    let mut builder = LevelBuilder::new();
    let solid = Tag::level(Contents::SOLID, 1);
    let wall = Tag::level(Contents::SOLID, 0);
    // Floor at z = 0, low ceiling at z = 2.10 m, spacious 12 x 12 m room.
    builder.aabb([-6.0, -6.0, -0.5], [6.0, 6.0, 0.0], solid);
    builder.aabb([-6.0, -6.0, 2.10], [6.0, 6.0, 2.60], wall);
    builder.aabb([-6.5, -6.5, -0.5], [-6.0, 6.5, 2.60], wall);
    builder.aabb([6.0, -6.5, -0.5], [6.5, 6.5, 2.60], wall);
    builder.aabb([-6.5, -6.5, -0.5], [6.5, -6.0, 2.60], wall);
    builder.aabb([-6.5, 6.0, -0.5], [6.5, 6.5, 2.60], wall);
    let ground = crate::determinism::proving_ground();
    let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
    module.entry.position = [0.0, 0.0, 0.0];
    module.entry.yaw = 0.0;
    module.placements.clear();
    let level = crate::Level::new(
        "low_ceiling",
        Arc::new(builder.build()),
        Arc::new(crate::world::AnimTable::stand_in()),
    )
    .with_module(module);

    let mut world = bare_on(2, level)?;
    let first = fly(&mut world, keys(0, 0, 0, 0, 0.0));
    let spawned = droid(&first)?;
    let spawn_clear = !flight::inside(world.level(), spawned);
    let mut moved_to = spawned;
    for _ in 0..125 {
        moved_to = droid(&fly(&mut world, keys(127, 0, 0, 0, 0.0)))?;
    }
    let moved = apart(spawned, moved_to);
    let recalled = droid(&fly(&mut world, keys(0, 0, 0, buttons::USE, 0.0)))?;
    let recall_clear = !flight::inside(world.level(), recalled);
    check(
        spawn_clear && moved >= 1.5 && recall_clear && recalled[2] <= 2.10 - HALF_SIZE_M + 0.02,
        format!(
            "spawned {spawned:?} clear={spawn_clear}, moved {moved:.2} m to {moved_to:?}, recalled {recalled:?} clear={recall_clear}"
        ),
    )
}

/// If both the droid and the leader are inside solid geometry (such as a
/// scripted jump into a wall), the droid holds its position with zero velocity
/// instead of snapping into the leader or clipping through walls. As soon as
/// the leader returns to open space, the droid snaps back clear and flies.
fn stuck_leader_escapes() -> Result<String, String> {
    use collision::{Contents, LevelBuilder, Tag};
    use std::sync::Arc;

    let mut builder = LevelBuilder::new();
    let solid = Tag::level(Contents::SOLID, 1);
    let wall = Tag::level(Contents::SOLID, 0);
    // Floor at z = 0, high ceiling at z = 4 m, solid wall block at x in [2, 4].
    builder.aabb([-6.0, -6.0, -0.5], [6.0, 6.0, 0.0], solid);
    builder.aabb([-6.0, -6.0, 4.0], [6.0, 6.0, 4.5], wall);
    builder.aabb([-6.5, -6.5, -0.5], [-6.0, 6.5, 4.5], wall);
    builder.aabb([6.0, -6.5, -0.5], [6.5, 6.5, 4.5], wall);
    builder.aabb([-6.5, -6.5, -0.5], [6.5, -6.0, 4.5], wall);
    builder.aabb([-6.5, 6.0, -0.5], [6.5, 6.5, 4.5], wall);
    builder.aabb([2.0, -2.0, 0.0], [4.0, 2.0, 4.0], wall);
    let ground = crate::determinism::proving_ground();
    let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
    module.entry.position = [0.0, 0.0, 0.0];
    module.entry.yaw = 0.0;
    module.placements.clear();
    let level = crate::Level::new(
        "stuck_wall",
        Arc::new(builder.build()),
        Arc::new(crate::world::AnimTable::stand_in()),
    )
    .with_module(module);

    let mut world = bare_on(2, level)?;
    let _ = fly(&mut world, keys(0, 0, 0, 0, 0.0));
    let units = 1.0 / collision::UNIT;
    let set_leader = |world: &mut crate::SimWorld, pos: [f32; 3]| {
        let mut bodies = world.world.query::<(
            &super::super::super::Avatar,
            &mut super::super::super::Player,
        )>();
        for (avatar, mut player) in bodies.iter_mut(&mut world.world) {
            if avatar.0 == Seat(0) {
                player.0.origin = [pos[0] * units, pos[1] * units, pos[2] * units];
            }
        }
    };
    // Put both the leader and the droid inside the solid wall at [3, 0, 1].
    set_leader(&mut world, [3.0, 0.0, 1.0]);
    let trapped = [2.6, 0.5, 1.2];
    if let Some(remote) = world.world.resource_mut::<Remotes>().0.first_mut() {
        remote.at = trapped;
    }
    let mut after_hold = trapped;
    for _ in 0..10 {
        after_hold = droid(&fly(&mut world, keys(127, 0, 0, 0, 0.0)))?;
    }
    let held_still = apart(trapped, after_hold) < 0.01;
    // Move the leader back into open space: the droid should snap clear and fly.
    set_leader(&mut world, [0.0, 0.0, 0.61]);
    let recovered = droid(&fly(&mut world, keys(0, 0, 0, 0, 0.0)))?;
    let clear_after = !flight::inside(world.level(), recovered);
    let mut flown = recovered;
    for _ in 0..60 {
        flown = droid(&fly(&mut world, keys(-127, 0, 0, 0, 0.0)))?;
    }
    let moved = apart(recovered, flown);
    check(
        held_still && clear_after && moved >= 0.5,
        format!(
            "held_still={held_still} (at {after_hold:?}), recovered {recovered:?} clear={clear_after}, moved {moved:.2} m"
        ),
    )
}
