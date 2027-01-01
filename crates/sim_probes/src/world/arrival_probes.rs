//! Probes for arrivals over no floor (`kjk sim probes --only arrivals`):
//! a module whose entry lies off its rooms still installs, its seats and
//! companions standing round the walkmesh's closest face (on the face
//! itself where no room is found round it), or at the entry itself where
//! the module has no walkmesh, and the install says so. A jump to the
//! floor under a seat drawn over the walkmesh stands there.

use std::sync::Arc;

use collision::{Contents, LevelBuilder, Tag, UNIT};

use crate::StepReason;
use crate::determinism::{ground_point, proving_ground};
use crate::input::{Command, Seat, TickInput};
use crate::install::APART;
use crate::math::Vec3;
use crate::motion::AnimTable;
use crate::probe::Checks;
use crate::reconcile_probes::mesh_ground;
use crate::snapshot::{Kind, Snapshot};
use crate::world::{Guests, Level, SimWorld, WorldConfig};

/// Where the entry is moved: 40 m out past the proving ground's walls.
const VOID: (f32, f32) = (-40.0, 0.0);
/// How long a step of the world is here, in milliseconds.
const STEP_MS: u32 = 8;
/// The half width (metres) of `ledge`'s floor and walkmesh: room for one.
const LEDGE_HALF_M: f32 = 0.1;

/// `level`'s module, under a name of its own, with its entry out in the
/// void.
fn entry_in_void(level: Level) -> Level {
    let mut data = (**level.module().expect("the proving ground is a module")).clone();
    data.name = "probe_void".into();
    data.entry.position = ground_point(VOID.0, VOID.1, 0.0);
    level.with_module(data)
}

/// The proving ground's module on a floor and walkmesh `LEDGE_HALF_M`
/// either way of its middle, the only floor there is, its entry out in
/// the void: no room round the face for more than one.
fn ledge() -> Level {
    let ground = entry_in_void(proving_ground());
    let data = (**ground.module().expect("the proving ground is a module")).clone();
    floors("ledge", &square(LEDGE_HALF_M, 0.0), &[]).with_module(data)
}

/// The half width (metres) of `under_a_seat`'s walkable floor, and of the
/// seat drawn over its middle, and the seat's height over the floor.
const SEAT_FLOOR_HALF_M: f32 = 2.0;
const SEAT_HALF_M: f32 = 0.3;
const SEAT_HEIGHT_M: f32 = 0.7;

/// A square of two triangles `half` metres either way of the proving
/// ground's middle, `z` metres over its floor.
fn square(half: f32, z: f32) -> [[Vec3; 3]; 2] {
    rectangle([half, half], z)
}

/// A rectangle of two triangles, `half[0]` metres either way of the proving
/// ground's middle along x and `half[1]` along y, `z` metres over its floor.
fn rectangle(half: [f32; 2], z: f32) -> [[Vec3; 3]; 2] {
    let corner = |x: f32, y: f32| ground_point(x * half[0], y * half[1], z);
    let [a, b, c, d] =
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| corner(x, y));
    [[a, b, c], [a, c, d]]
}

/// A level named `name` whose collision is `builder`'s and whose walkmesh
/// is the triangles `walkable`.
fn level_of(name: &str, builder: LevelBuilder, walkable: &[[Vec3; 3]]) -> Level {
    let nav = collision::nav::NavMesh::build(walkable, crate::walk::CLEARANCE * UNIT);
    Level::new(
        name,
        Arc::new(builder.build()),
        Arc::new(AnimTable::stand_in()),
    )
    .with_nav(nav)
}

/// A level named `name` whose collision is the squares `walkable` (in its
/// walkmesh too) and `drawn` (in its collision alone).
fn floors(name: &str, walkable: &[[Vec3; 3]], drawn: &[[Vec3; 3]]) -> Level {
    floors_drawn_as(name, walkable, (drawn, Contents::SOLID))
}

/// `floors`, with the `drawn` triangles of the `contents` given.
fn floors_drawn_as(
    name: &str,
    walkable: &[[Vec3; 3]],
    (drawn, contents): (&[[Vec3; 3]], Contents),
) -> Level {
    let mut builder = LevelBuilder::new();
    for &triangle in walkable {
        builder.triangle(triangle, Tag::level(Contents::SOLID, 1));
    }
    for &triangle in drawn {
        builder.triangle(triangle, Tag::level(contents, 0));
    }
    level_of(name, builder, walkable)
}

/// Where a jump to `mark` (soles, metres) in `level` puts the jumper (a
/// box origin, units).
fn jump_from(level: &Level, mark: Vec3) -> Result<Vec3, String> {
    let space = crate::world::strikes::humanoid_space(0.0);
    level
        .with(None, |world| {
            crate::install::jump_place(level, world, mark, &[], (space, crate::install::JUMP))
        })
        .ok_or_else(|| "no place found".to_string())
}

/// `jump_from`, for the party's arrival (`install::PARTY`).
fn party_from(level: &Level, mark: Vec3) -> Result<Vec3, String> {
    let space = crate::world::strikes::humanoid_space(0.0);
    level
        .with(None, |world| {
            crate::install::jump_place(level, world, mark, &[], (space, crate::install::PARTY))
        })
        .ok_or_else(|| "no place found".to_string())
}

/// The half width (metres) of the floors `drawn_over`'s walkmesh and drawn
/// floor are.
const DRAWN_HALF_M: f32 = 2.0;

/// A walkmesh floor with a second floor drawn `over` metres above it, in the
/// level's collision alone (K1's swoop track draws its floor half a metre
/// above its walkmesh).
fn drawn_over(over: f32) -> Level {
    floors(
        "drawn_over",
        &square(DRAWN_HALF_M, 0.0),
        &square(DRAWN_HALF_M, over),
    )
}

/// The party's arrival on a walkmesh with a floor drawn a little over it
/// stands on the drawn floor, with its whole body in the level: the place
/// stays at the mark's x and y, its soles on the floor drawn `over` metres
/// up (101per's Atton, and five more creatures' spots in 101per and 301nar).
fn party_over_a_drawn_floor(over: f32) -> Result<String, String> {
    let level = drawn_over(over);
    let mark = ground_point(0.0, 0.0, 0.0);
    let place = party_from(&level, mark)?;
    let soles = (place[2] + crate::motion::SOLE_Z) * UNIT;
    let (off, rise) = (flat_m(place, mark), soles - mark[2]);
    told(
        off <= 0.05 && (rise - over).abs() <= 0.02,
        format!(
            "{off:.2} m from the mark, soles {rise:.2} m over the walkmesh, the floor {over:.2} m"
        ),
    )
}

/// A walkmesh whose only floor in the level's collision is drawn half a
/// metre over it, as K1's swoop track draws it.
fn swoop_track() -> Level {
    let mut builder = LevelBuilder::new();
    for triangle in square(DRAWN_HALF_M, 0.5) {
        builder.triangle(triangle, Tag::level(Contents::SOLID, 0));
    }
    level_of("swoop_track", builder, &square(DRAWN_HALF_M, 0.0))
}

/// A jump to a walkmesh with a floor drawn half a metre over it, and none
/// under it, finds no place: no body stands under the floor drawn over the
/// walkmesh, as a body that moves by the level's collision would walk
/// beneath it.
fn jump_under_a_drawn_floor() -> Result<String, String> {
    let level = swoop_track();
    let mark = ground_point(0.0, 0.0, 0.0);
    match jump_from(&level, mark) {
        Err(_) => Ok("no place under the drawn floor".into()),
        Ok(place) => Err(format!(
            "placed at {:.2} m over the walkmesh, under the floor",
            (place[2] + crate::motion::SOLE_Z) * UNIT - mark[2]
        )),
    }
}

/// A walkable floor with a seat drawn over its middle, as TSL's Ebon Hawk
/// cockpits draw the pilot's chair over the walkmesh's floor. The seat is
/// in the level's collision but not in its walkmesh.
fn under_a_seat() -> Level {
    floors(
        "under_a_seat",
        &square(SEAT_FLOOR_HALF_M, 0.0),
        &square(SEAT_HALF_M, SEAT_HEIGHT_M),
    )
}

/// A walkable floor with a seat drawn as a solid block standing on it,
/// as a cantina's chairs are drawn. The block is in the level's collision
/// alone, as a placeable's drawn shape is, with the non-walkable faces such
/// a shape has, and the floor under it is walkable.
fn in_a_seat() -> Level {
    let floor = square(SEAT_FLOOR_HALF_M, 0.0);
    let mut builder = LevelBuilder::new();
    for &triangle in &floor {
        builder.triangle(triangle, Tag::level(Contents::SOLID, 1));
    }
    let middle = ground_point(0.0, 0.0, 0.0);
    builder.aabb(
        [middle[0] - SEAT_HALF_M, middle[1] - SEAT_HALF_M, middle[2]],
        [
            middle[0] + SEAT_HALF_M,
            middle[1] + SEAT_HALF_M,
            middle[2] + SEAT_HEIGHT_M,
        ],
        Tag::level(Contents(Contents::SHAPE.0 | Contents::NONWALK.0), 0),
    );
    level_of("in_a_seat", builder, &floor)
}

/// A place on the floor inside a drawn seat stays where it is, as a
/// seated character's place in a module's creature list does: the
/// executables test a creature's place against the walkmesh and the other
/// creatures alone (issue 824, TSLRCM's cantina in Iziz).
fn place_inside_a_seat() -> Result<String, String> {
    let level = in_a_seat();
    let mark = ground_point(0.05, 0.1, 0.0);
    let place = jump_from(&level, mark)?;
    let soles = (place[2] + crate::motion::SOLE_Z) * UNIT;
    let (off, rise) = (flat_m(place, mark), soles - mark[2]);
    told(
        off <= 0.001 && rise.abs() <= 0.05,
        format!("{off:.2} m from the mark, soles {rise:.2} m over the floor"),
    )
}

/// The height (metres) of `place_on_a_low_seat`'s seats over the floor. It
/// is lower than a step, as the seats of the chairs on the Republic
/// cruiser's bridge (222tel) are drawn 0.40 m over its walkmesh.
const LOW_SEAT_HEIGHT_M: f32 = 0.4;
/// The half sizes (metres) of a chair's seat and of a bench's seat, along x
/// and along y.
const CHAIR_HALF_M: [f32; 2] = [0.25, 0.25];
const BENCH_HALF_M: [f32; 2] = [1.0, 0.25];
/// The height (metres) of a pedestal's top over the floor, as the base of
/// the torture cage in Korriban's academy (`korr_m35aa`) lies 0.12 m over
/// the walkmesh.
const PEDESTAL_HEIGHT_M: f32 = 0.12;

/// A place on a seat drawn over the walkmesh stays at the walkmesh's height
/// when the seat is lower than a step and narrower than a body. The seat
/// is drawn as part of the room, so it is in the level's collision but not
/// in its walkmesh. The executables put a creature at the walkmesh's height
/// under its place, and its sitting animation then puts it on the seat. A
/// body lifted onto the seat sits in the air over it (the bridge crew in
/// 222tel). The check is made for a chair and for a bench. A pedestal as
/// narrow as the chair, but with non-walkable faces in the walkmesh, leaves
/// no room for the walker's column at the walkmesh's height, so a place on
/// it stands on its top.
fn place_on_a_low_seat() -> Result<String, String> {
    let mark = ground_point(0.0, 0.0, 0.0);
    let floor = square(SEAT_FLOOR_HALF_M, 0.0);
    let pedestal = Contents(Contents::SOLID.0 | Contents::NONWALK.0);
    let cases = [
        (
            "chair",
            CHAIR_HALF_M,
            LOW_SEAT_HEIGHT_M,
            Contents::SOLID,
            0.0,
        ),
        (
            "bench",
            BENCH_HALF_M,
            LOW_SEAT_HEIGHT_M,
            Contents::SOLID,
            0.0,
        ),
        (
            "pedestal",
            CHAIR_HALF_M,
            PEDESTAL_HEIGHT_M,
            pedestal,
            PEDESTAL_HEIGHT_M,
        ),
    ];
    let mut lines = Vec::new();
    let mut ok = true;
    for (name, half, height, contents, stands_at) in cases {
        let seat = rectangle(half, height);
        let level = floors_drawn_as(name, &floor, (&seat, contents));
        let place = jump_from(&level, mark)?;
        let soles = (place[2] + crate::motion::SOLE_Z) * UNIT;
        let (off, rise) = (flat_m(place, mark), soles - mark[2]);
        ok &= off <= 0.001 && (rise - stands_at).abs() <= 0.05;
        lines.push(format!(
            "{name} {off:.2} m from the mark, soles {rise:.2} m over the floor"
        ));
    }
    told(ok, lines.join("; "))
}

/// The slope (height over distance) of `on_a_slope`'s floor: a floor whose
/// normal points up by 0.01 less than the least a walker climbs.
fn slope() -> f32 {
    let up = crate::motion::WALKABLE_NORMAL_Z - 0.01;
    (1.0 - up * up).sqrt() / up
}

/// The half width (metres) of `on_a_slope`'s floor. The walkmesh build
/// keeps a face steeper than a walker climbs only when it rises less than
/// a step, so the floor is small enough for that.
const SLOPE_HALF_M: f32 = 0.2;

/// A walkable floor rising along its x axis at `slope()`.
fn on_a_slope() -> Level {
    let half = SLOPE_HALF_M;
    let corner = |x: f32, y: f32| ground_point(x * half, y * half, x * half * slope());
    let [a, b, c, d] =
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| corner(x, y));
    floors("on_a_slope", &[[a, b, c], [a, c, d]], &[])
}

/// A place on a slope steeper than a walker climbs stays where it is: the
/// executables put a creature at the walkmesh's height under its place and
/// test no slope there (issue 808, TSLRCM's Nar Shaddaa cantina).
fn place_on_a_slope() -> Result<String, String> {
    let level = on_a_slope();
    let mark = ground_point(0.05, 0.05, 0.05 * slope());
    let place = jump_from(&level, mark)?;
    let off = flat_m(place, mark);
    told(off <= 0.001, format!("{off:.2} m from the mark"))
}

/// The half widths (metres) of `under_a_pad`'s ground and pad, and the
/// pad's height over the ground.
const PAD_GROUND_HALF_M: f32 = 10.0;
const PAD_HALF_M: f32 = 4.0;
const PAD_HEIGHT_M: f32 = 2.5;

/// A walkable landing pad over a ground drawn under it, the module's entry
/// on the ground under the pad's middle. Mission to Sleheyron gives its
/// landing pad this arrival. The ground is in the level's collision but not
/// in its walkmesh.
fn under_a_pad() -> Level {
    let level = floors(
        "under_a_pad",
        &square(PAD_HALF_M, PAD_HEIGHT_M),
        &square(PAD_GROUND_HALF_M, 0.0),
    );
    let mut data = (**proving_ground()
        .module()
        .expect("the proving ground is a module"))
    .clone();
    data.name = "probe_pad".into();
    data.entry.position = ground_point(0.0, 0.0, 0.0);
    level.with_module(data)
}

/// An entry under the walkable pad stands the player on the pad, not on
/// the ground drawn under it: KOTOR stands an arrival on its walkmesh.
fn arrival_under_a_pad() -> Result<String, String> {
    let level = under_a_pad();
    let mut world = SimWorld::new(WorldConfig::one_seat(), Level::arena())
        .map_err(|error| error.to_string())?;
    let after = world
        .install(level, None)
        .map_err(|error| error.to_string())?;
    let seat = *seats(&after).first().ok_or("no seat")?;
    let soles = (seat[2] + crate::motion::SOLE_Z) * UNIT;
    let pad = ground_point(0.0, 0.0, PAD_HEIGHT_M)[2];
    told(
        (soles - pad).abs() <= 0.05,
        format!(
            "soles {:.2} m over the ground, the pad {PAD_HEIGHT_M:.2} m",
            soles - ground_point(0.0, 0.0, 0.0)[2]
        ),
    )
}

/// A jump to the floor under a drawn seat stands the jumper there, on the
/// floor: the executables test a place's room on the walkmesh alone
/// (issue 479, Atton in the Ebon Hawk's pilot chair).
fn jump_under_a_seat() -> Result<String, String> {
    let level = under_a_seat();
    let mark = ground_point(0.0, 0.0, 0.0);
    let place = jump_from(&level, [mark[0], mark[1], mark[2] + 1.0])?;
    let soles = (place[2] + crate::motion::SOLE_Z) * UNIT;
    let (off, rise) = (flat_m(place, mark), soles - mark[2]);
    told(
        off <= 0.05 && rise.abs() <= 0.05,
        format!("{off:.2} m from the mark, soles {rise:.2} m over the floor"),
    )
}

/// The half width (metres) of the walkable floor under the drawn shapes of
/// `placed_under_shapes`.
const SHAPE_FLOOR_HALF_M: f32 = 3.0;
/// The half width (metres) of each drawn square over the creature's mark.
const SHAPE_HALF_M: f32 = 0.5;
/// The heights (metres) of a cage's roof and of its floor plate. The roof
/// is lower than the top of the column that a place's room is tested in.
const CAGE_ROOF_M: f32 = 1.5;
const CAGE_PLATE_M: f32 = 0.01;
/// The height (metres) of the top of a low placeable, lower than a step.
const LOW_TOP_M: f32 = 0.2;

/// A creature that the GIT places on a walkable floor under the drawn
/// shape of a placeable (`Contents::SHAPE`). Each square of `shapes` is
/// drawn over the creature's mark at its height with its contents. The
/// result says how far the creature stands from its mark and how high its
/// soles stand over the floor. Both are in metres.
fn placed_under_shapes(name: &str, shapes: &[(f32, Contents)]) -> Result<(f32, f32), String> {
    use crate::combat::Sheet;
    use crate::module::{ObjectData, ObjectKind, Placement};
    use crate::world::{Id, Object};

    let walkable = square(SHAPE_FLOOR_HALF_M, 0.0);
    let mut builder = LevelBuilder::new();
    for triangle in walkable {
        builder.triangle(triangle, Tag::level(Contents::SOLID, 1));
    }
    for &(z, contents) in shapes {
        let tag = Tag {
            contents,
            surface: collision::Surface::default(),
            entity: None,
            states: 1,
        };
        for triangle in square(SHAPE_HALF_M, z) {
            builder.triangle(triangle, tag);
        }
    }
    let nav = collision::nav::NavMesh::build(&walkable, crate::walk::CLEARANCE * UNIT);
    let mut data = (**proving_ground()
        .module()
        .expect("the proving ground is a module"))
    .clone();
    data.name = format!("probe_{name}");
    data.entry.position = ground_point(1.5, 0.0, 0.0);
    let mark = ground_point(0.0, 0.0, 0.0);
    let creature = ObjectData {
        sheet: Some(Sheet::commoner()),
        ..ObjectData::bare(ObjectKind::Creature, name, mark)
    };
    data.placements.push(Placement::Own(creature));
    let level = Level::new(
        name,
        Arc::new(builder.build()),
        Arc::new(AnimTable::stand_in()),
    )
    .with_nav(nav)
    .with_module(data);

    let mut world =
        SimWorld::new(WorldConfig::one_seat(), level.clone()).map_err(|error| error.to_string())?;
    let id = {
        let mut objects = world.world.query::<(&Id, &Object)>();
        objects
            .iter(&world.world)
            .find(|(_, object)| object.facts.as_ref().is_some_and(|f| f.tag == name))
            .map(|(id, _)| id.0)
            .ok_or_else(|| format!("no creature {name}"))?
    };
    let placed = world
        .snapshot()
        .entities
        .iter()
        .find(|e| e.id == id)
        .and_then(|e| e.player)
        .ok_or_else(|| format!("no body for {name}"))?
        .origin;
    let rise = (placed[2] + crate::motion::SOLE_Z) * UNIT - mark[2];
    Ok((flat_m(placed, mark), rise))
}

/// A creature that the GIT places inside a cage stays at its mark. The
/// cage's roof is a drawn shape over the creature's head, and the cage's
/// floor plate is a drawn shape under its feet. The executables test the
/// room over a place against the walkmesh alone, and a drawn shape is not
/// part of the walkmesh. Brotherhood of Shadow places `bos_tran` in a cage
/// in `bos_czerka`. A creature that the GIT places on a low placeable
/// stands on the placeable's drawn top. It does not stand on the floor
/// inside the placeable's shape, where its own moves would meet the shape
/// on every side.
fn arrival_under_drawn_shape() -> Result<String, String> {
    let roof = Contents::SHAPE | Contents::NONWALK;
    let cases = [
        (
            "caged",
            vec![(CAGE_ROOF_M, roof), (CAGE_PLATE_M, Contents::SHAPE)],
            CAGE_PLATE_M,
        ),
        ("on_a_low_top", vec![(LOW_TOP_M, roof)], LOW_TOP_M),
    ];
    let mut lines = Vec::new();
    let mut ok = true;
    for (name, shapes, stands_at) in cases {
        let (off, rise) = placed_under_shapes(name, &shapes)?;
        ok &= off <= 0.05 && (rise - stands_at).abs() <= 0.05;
        lines.push(format!(
            "{name} {off:.2} m from the mark, soles {rise:.2} m over the floor"
        ));
    }
    told(ok, lines.join("; "))
}

/// `level` installed over `world`: the snapshot after and the line the
/// install gave for its fallback.
fn install(mut world: SimWorld, level: &Level) -> Result<(Snapshot, String), String> {
    let after = world
        .install(level.clone(), None)
        .map_err(|error| error.to_string())?;
    let said = world
        .arrival_fallback()
        .ok_or("no fallback said")?
        .to_string();
    Ok((after, said))
}

/// `level` installed for `seats` players.
fn arrive(level: &Level, seats: u8) -> Result<(Snapshot, String), String> {
    let config = WorldConfig {
        seats,
        ..WorldConfig::one_seat()
    };
    let world = SimWorld::new(config, Level::arena()).map_err(|error| error.to_string())?;
    install(world, level)
}

/// The seats' origins (units), by seat.
fn seats(after: &Snapshot) -> Vec<Vec3> {
    let mut avatars: Vec<_> = after
        .entities
        .iter()
        .filter_map(|entity| match entity.kind {
            Kind::Avatar(slot) => Some((slot, entity.player?.origin)),
            _ => None,
        })
        .collect();
    avatars.sort_by_key(|(slot, _)| *slot);
    avatars.into_iter().map(|(_, origin)| origin).collect()
}

/// A party arrives inside a solid block 10 m across, drawn over the middle
/// of a wide floor. No free spot is near, so only the walkmesh leads out.
/// The player runs `yaw` degrees round for four seconds, and has to get out
/// of the block and stand on the floor beside it. The rooms of a damaged
/// copy of the Taris sewers were such a block to the party that came in.
fn walks_out_of_a_solid(yaw: f32) -> Result<String, String> {
    const FLOOR_HALF_M: f32 = 12.0;
    const BLOCK_HALF_M: f32 = 5.0;
    let ground = proving_ground();
    let mut data = (**ground.module().expect("the proving ground is a module")).clone();
    let middle = ground_point(0.0, 0.0, 0.0);
    data.name = "probe_solid".into();
    data.entry.position = middle;
    let floor = square(FLOOR_HALF_M, 0.0);
    let mut builder = LevelBuilder::new();
    for triangle in floor {
        builder.triangle(triangle, Tag::level(Contents::SOLID, 1));
    }
    builder.aabb(
        ground_point(-BLOCK_HALF_M, -BLOCK_HALF_M, -1.0),
        ground_point(BLOCK_HALF_M, BLOCK_HALF_M, 5.0),
        Tag::level(Contents::SOLID, 0),
    );
    let level = level_of("solid", builder, &floor)
        .with_module(data)
        .without_scripts()
        .without_creatures();
    let mut world = SimWorld::new(WorldConfig::one_seat(), Level::arena())
        .map_err(|error| error.to_string())?;
    let mut last = world
        .install(level.clone(), None)
        .map_err(|error| error.to_string())?;
    let start = *seats(&last).first().ok_or("no seat")?;
    let command = Command {
        angles: [0, crate::math::degrees_to_short(yaw), 0],
        forward: 127,
        ..Command::default()
    };
    for _ in 0..4_000 / STEP_MS {
        let mut input = TickInput::default();
        input.insert(Seat(0), command);
        last = crate::step(
            &mut world,
            last.tick + 1,
            &input,
            STEP_MS,
            StepReason::Authority,
        );
    }
    let end = *seats(&last).first().ok_or("no seat")?;
    told(
        !level.fits(start) && level.fits(end) && flat_m(end, middle) > BLOCK_HALF_M,
        format!(
            "from {:.2} m to {:.2} m from the block's middle; its box fits there: {}",
            flat_m(start, middle),
            flat_m(end, middle),
            level.fits(end)
        ),
    )
}

/// How far (metres, seen from above) `origin` (units) is from `at`.
fn flat_m(origin: Vec3, at: Vec3) -> f32 {
    let (dx, dy) = (origin[0] * UNIT - at[0], origin[1] * UNIT - at[1]);
    (dx * dx + dy * dy).sqrt()
}

/// Ok with `detail` when `ok`, else an error with it.
fn told(ok: bool, detail: String) -> Result<String, String> {
    if ok { Ok(detail) } else { Err(detail) }
}

pub fn probes() -> Checks {
    let mesh = entry_in_void(mesh_ground());
    let on_the_mesh = arrive(&mesh, 1).and_then(|(after, said)| {
        let origins = seats(&after);
        let ok = !origins.is_empty()
            && origins
                .iter()
                .all(|&origin| crate::walk::on_mesh(&mesh, origin))
            && said.contains("round the walkmesh's closest face");
        told(ok, format!("{origins:?}; {said}"))
    });
    let ledge = ledge();
    let middle = ground_point(0.0, 0.0, 0.0);
    let crowded = arrive(&ledge, 3).and_then(|(after, said)| {
        let origins = seats(&after);
        let ok = origins.len() == 3
            && origins
                .iter()
                .all(|&origin| flat_m(origin, middle) <= 3.0 * APART * UNIT)
            && said.contains("crowded on the walkmesh's closest face");
        told(ok, format!("{origins:?}; {said}"))
    });
    let companions =
        super::drivers::probes::party_world(Guests::Avatars, 1).and_then(|(world, _, ids)| {
            let (after, said) = install(world, &mesh)?;
            let seat = *seats(&after).first().ok_or("no seat")?;
            let mates: Vec<Vec3> = ids
                .iter()
                .filter_map(|id| after.entities.iter().find(|entity| entity.id == *id))
                .filter_map(|entity| entity.player.map(|player| player.origin))
                .collect();
            let near = mates.iter().all(|&mate| {
                flat_m(mate, [seat[0] * UNIT, seat[1] * UNIT, 0.0])
                    <= rules::scripts::jumps::PARTY_M
            });
            let unstacked = mates.len() == ids.len()
                && mates.iter().all(|mate| *mate != seat)
                && mates.windows(2).all(|pair| pair[0] != pair[1]);
            told(
                near && unstacked,
                format!("seat {seat:?}, companions {mates:?}; {said}"),
            )
        });
    let stacked =
        super::drivers::probes::party_world(Guests::Avatars, 1).and_then(|(world, _, ids)| {
            let (after, said) = install(world, &ledge)?;
            let seat = after.body(Seat(0)).ok_or("no seat")?.id;
            let passing: Vec<[u32; 2]> = ids
                .iter()
                .filter_map(|id| after.entities.iter().find(|entity| entity.id == *id))
                .filter_map(|entity| entity.player.map(|player| player.jam.passing))
                .collect();
            let through = |mate: &[u32; 2]| mate.contains(&(seat.0 | super::BODY));
            told(
                passing.len() == ids.len() && passing.iter().all(through),
                format!("seat {seat:?}, the companions walk through {passing:x?}; {said}"),
            )
        });
    let bare = entry_in_void(proving_ground());
    let entry = ground_point(VOID.0, VOID.1, 0.0);
    let at_the_entry = arrive(&bare, 2).and_then(|(after, said)| {
        let origins = seats(&after);
        let ok = origins.len() == 2
            && origins
                .iter()
                .all(|&origin| flat_m(origin, entry) <= 2.0 * APART * UNIT)
            && origins[0] != origins[1]
            && said.contains("no walkmesh");
        told(ok, format!("{origins:?}; {said}"))
    });
    vec![
        (
            "a party inside a drawn solid walks out of it",
            walks_out_of_a_solid(0.0),
        ),
        (
            "a party inside a drawn solid walks out the other way too",
            walks_out_of_a_solid(135.0),
        ),
        (
            "an entry over no floor stands on the walkmesh's closest face",
            on_the_mesh,
        ),
        (
            "seats with no room round the closest face crowd onto it",
            crowded,
        ),
        (
            "companions gather round the party's moved arrival, apart",
            companions,
        ),
        (
            "companions with no room round the arrival walk through the player",
            stacked,
        ),
        (
            "an entry with no walkmesh anywhere stands its seats at the entry",
            at_the_entry,
        ),
        (
            "a jump to the floor under a drawn seat stands there",
            jump_under_a_seat(),
        ),
        (
            "a place inside a drawn seat stays where it is",
            place_inside_a_seat(),
        ),
        (
            "a place on a low drawn seat stays at the walkmesh's height where it has room",
            place_on_a_low_seat(),
        ),
        (
            "a place on a steep slope stays where it is",
            place_on_a_slope(),
        ),
        (
            "an entry under a walkable pad stands on the pad",
            arrival_under_a_pad(),
        ),
        (
            "a creature placed under a drawn shape stays at its mark",
            arrival_under_drawn_shape(),
        ),
        (
            "the party's arrival stands on a floor drawn 2 cm over the walkmesh",
            party_over_a_drawn_floor(0.02),
        ),
        (
            "the party's arrival stands on a floor drawn 10 cm over the walkmesh",
            party_over_a_drawn_floor(0.1),
        ),
        (
            "a jump under a floor drawn half a metre over the walkmesh finds no place",
            jump_under_a_drawn_floor(),
        ),
    ]
}
