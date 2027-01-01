//! Probes on a module's own collision (`kjk collision probes k1 end_m01aa`,
//! and the approved test `collision_probes` when an install is there):
//! the entry's floor and walls, every door closed and open, the tree
//! against tracing every brush, `fits` against the trace it stands for,
//! and what 100 000 traces cost and answer.

use std::time::Instant;

use asset_odyssey::module::{AreaIr, Kind, ModuleIr};
use collision::probes::{Draw, Fnv, Probes, near, player};
use collision::{CollisionWorld, Contents, Extents, Shape, Trace};

use crate::{AreaCollision, Surfaces};

/// One run outward from the entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    /// Degrees from +X.
    pub bearing: u32,
    pub trace: Trace,
    /// How far it got, metres (of 40).
    pub distance: f32,
}

/// A run through a door's doorway, the door closed and open.
#[derive(Debug, Clone, PartialEq)]
pub struct DoorRun {
    pub entity: u32,
    pub tag: String,
    pub model: String,
    pub closed: Trace,
    pub open: Trace,
}

/// What the module probes measured besides pass and fail.
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleFacts {
    pub entry: [f32; 3],
    /// Where the player dropped at the entry came to rest.
    pub standing: [f32; 3],
    pub ring: Vec<Ray>,
    pub doors: Vec<DoorRun>,
    /// The cost run: traces, microseconds each, how many hit, and the
    /// digest of their answers.
    pub traces: u32,
    pub trace_us: f64,
    pub hits: usize,
    pub traces_digest: String,
    /// `Level::digest`.
    pub digest: String,
}

/// The module probes over an area's collision. Doors are switched and put
/// back closed.
pub fn module(
    ir: &ModuleIr,
    area: &AreaIr,
    surfaces: &Surfaces,
    collision: &mut AreaCollision,
) -> (Probes, ModuleFacts) {
    let mut probes = Probes::default();
    let player = player();
    let feet = player.mins[2];
    let entry = ir.entry_position;
    let level = &collision.level;
    let start = [entry[0], entry[1], entry[2] + 1.0];
    let drop = level.trace(
        start,
        [entry[0], entry[1], entry[2] - 10.0],
        &player,
        Contents::PLAYER_SOLID,
    );
    let walkable = surfaces.walkable(u32::from(drop.surface.material));
    probes.check(
        "entry drop",
        "a player dropped at the module's entry point lands on a walkable walkmesh material, near the entry's height",
        Some(drop),
        drop.fraction < 1.0 && walkable && near(drop.end[2] + feet, entry[2], 0.3),
    );
    let standing = drop.end;
    let mut ring = Vec::new();
    let mut all_hit = true;
    for k in 0..16 {
        let (sin, cos) = collision::trig::sin_cos(k as f32 * std::f32::consts::PI / 8.0);
        let to = [
            standing[0] + cos * 40.0,
            standing[1] + sin * 40.0,
            standing[2],
        ];
        let t = level.trace(standing, to, &player, Contents::PLAYER_SOLID);
        all_hit &= t.fraction < 1.0 && !t.start_solid;
        ring.push(Ray {
            bearing: k * 45 / 2,
            trace: t,
            distance: t.fraction * 40.0,
        });
    }
    probes.check(
        "entry ring",
        "16 runs of 40 m outward from the entry each stop at a wall",
        None,
        all_hit,
    );
    if ir.name == "tar_m04aa" {
        island_arm(&mut probes, level, &player);
    }
    // Every door: a player runs through its doorway (along the door's own
    // Y, the way through) closed and open. Where the open run gets past the
    // door, the closed one must stop at the door; some doorways lead
    // nowhere (a wall behind the door), and are counted apart.
    let mut doors = Vec::new();
    let entities: Vec<_> = collision
        .entities
        .iter()
        .filter(|e| e.kind == Kind::Door)
        .cloned()
        .collect();
    let mut passable = 0;
    let mut blocked_closed = 0;
    let mut clear_open = 0;
    for entity in &entities {
        let instance = &area.instances[entity.entity as usize];
        let (sin, cos) = crate::turn(instance.direction);
        // The door's local +Y in the world.
        let through = [-sin, cos];
        let p = instance.position;
        let z = p[2] - feet + 0.3;
        let from = [p[0] - through[0] * 1.5, p[1] - through[1] * 1.5, z];
        let to = [p[0] + through[0] * 1.5, p[1] + through[1] * 1.5, z];
        let level = &mut collision.level;
        level.set_state(entity.entity, 0);
        let closed = level.trace(from, to, &player, Contents::PLAYER_SOLID);
        level.set_state(entity.entity, 1);
        let open = level.trace(from, to, &player, Contents::PLAYER_SOLID);
        level.set_state(entity.entity, 0);
        let passes = open.fraction > 0.5 && !open.start_solid;
        if passes {
            passable += 1;
            blocked_closed += usize::from(closed.entity == Some(entity.entity));
            clear_open += usize::from(open.fraction == 1.0 || open.entity != Some(entity.entity));
        }
        doors.push(DoorRun {
            entity: entity.entity,
            tag: entity.tag.clone(),
            model: entity.model.clone(),
            closed,
            open,
        });
    }
    probes.check(
        "doors",
        &format!(
            "running through the doorways of the {passable} of {} doors whose doorway leads on: closed, the door stops the player ({blocked_closed}); open, it does not ({clear_open})",
            entities.len()
        ),
        None,
        passable > 0 && blocked_closed == passable && clear_open == passable,
    );
    // Cost: random player traces of up to 4 m inside the walkmesh's bounds.
    let (min, max) = collision.walkable.iter().flat_map(|(c, _)| c.iter()).fold(
        ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]),
        |(lo, hi), p| {
            (
                std::array::from_fn(|i| lo[i].min(p[i])),
                std::array::from_fn(|i| hi[i].max(p[i])),
            )
        },
    );
    let level = &collision.level;
    let segment = |draw: &mut Draw, reach: f32| {
        let start = [
            draw.range(min[0], max[0]),
            draw.range(min[1], max[1]),
            draw.range(min[2], max[2] + 2.0),
        ];
        let end = [
            start[0] + draw.range(-reach, reach),
            start[1] + draw.range(-reach, reach),
            start[2] + draw.range(-reach / 2.0, reach / 2.0),
        ];
        (start, end)
    };
    // The tree against every brush in order: the same answer, bit for bit.
    let mut draw = Draw(7);
    let (mut same, total) = (0, 2_000);
    let mut first_difference = None;
    for i in 0..total {
        let (start, end) = segment(&mut draw, 8.0);
        let extents = if i % 2 == 0 { player } else { Extents::POINT };
        let a = level.trace(start, end, &extents, Contents::PLAYER_SOLID);
        let b = level.trace_every_brush(start, end, &extents, Contents::PLAYER_SOLID);
        if a == b {
            same += 1;
        } else if first_difference.is_none() {
            first_difference = Some(a);
        }
    }
    probes.check(
        "tree differential",
        &format!(
            "{total} random player and point traces up to 8 m through the module: the tree gives the answer of tracing every brush in order, every field bit for bit ({same} of {total})"
        ),
        first_difference,
        same == total,
    );
    let mut draw = Draw(11);
    let (mut agree, mut solid, total) = (0, 0, 4_000);
    let mut first_difference = None;
    for i in 0..total {
        let (at, _) = segment(&mut draw, 0.0);
        let shape = if i % 2 == 0 {
            Shape::Upright(player)
        } else {
            Shape::Box(player)
        };
        let trace = level.sweep(at, at, &shape, Contents::PLAYER_SOLID);
        solid += usize::from(trace.all_solid);
        if level.fits(at, &shape, Contents::PLAYER_SOLID) != trace.all_solid {
            agree += 1;
        } else if first_difference.is_none() {
            first_difference = Some(trace);
        }
    }
    probes.check(
        "fits differential",
        &format!(
            "fits agrees with a zero-length trace at {agree} of {total} spots in the module, and {solid} spots are all solid"
        ),
        first_difference,
        agree == total && solid > total / 10 && solid < total * 9 / 10,
    );
    // What 100 000 traces answer, digested: the same on every build and
    // machine that builds the same level.
    let mut draw = Draw(99);
    let count = 100_000;
    let started = Instant::now();
    let mut hits = 0;
    let mut digest = Fnv::new();
    for _ in 0..count {
        let (start, end) = segment(&mut draw, 4.0);
        let t = level.trace(start, end, &player, Contents::PLAYER_SOLID);
        hits += usize::from(t.hit());
        digest.trace(&t);
    }
    let trace_us = started.elapsed().as_secs_f64() * 1e6 / f64::from(count);
    let facts = ModuleFacts {
        entry,
        standing,
        ring,
        doors,
        traces: count,
        trace_us,
        hits,
        traces_digest: format!("{:016x}", digest.0),
        digest: collision.level.digest(),
    };
    (probes, facts)
}

/// Checks on the surface materials table: the grass column is read per
/// material. Run by the approved test `surface_probes`.
pub fn probes() -> Vec<(&'static str, Result<String, String>)> {
    let check = |ok: bool, detail: String| -> Result<String, String> {
        if ok { Ok(detail) } else { Err(detail) }
    };
    let mut checks = Vec::new();

    let table = fmt_odyssey::twoda::TwoDa {
        columns: ["label", "walk", "walkcheck", "lineofsight", "grass"]
            .map(|c| c.as_bytes().to_vec())
            .to_vec(),
        row_labels: [b"0".to_vec(), b"1".to_vec(), b"2".to_vec()].to_vec(),
        cells: [
            ["Dirt", "1", "1", "1", "0"],
            ["Grass", "1", "1", "1", "1"],
            ["Stone", "1", "1", "1", "****"],
        ]
        .map(|row| row.map(|cell| cell.as_bytes().to_vec()).to_vec())
        .to_vec(),
        column_separator: b'\t',
        row_separator: b'\t',
    };
    let grass = Surfaces::from_2da(&table).grass();
    checks.push((
        "surfaces_grass_column",
        check(grass == [false, true, false], format!("{grass:?}")),
    ));

    checks.push(("edge_walls_slight_bend", slight_bend()));
    checks.push(("edge_walls_wide_turn", wide_turn()));
    checks.push(("edge_walls_turn_back", turn_back()));
    checks.push(("edge_walls_furniture_tops", furniture_tops()));
    checks.push(("footprint_walls", footprint_walls()));
    checks.push(("footprint_nav_marks", footprint_nav_marks()));
    checks.push(("sliver_nav_open", sliver_nav_open()));
    checks.push(("wide_face_nav_open", wide_face_nav_open()));
    checks.push(("track_face_nav_marked", track_face_nav_marked()));
    checks.push(("turret_face_nav_grid", turret_face_nav_grid()));
    checks.push(("nav_grid_levels", collision::nav::grid_probe()));
    checks.push(("diagonal_edge_nav", diagonal_edge_nav()));
    checks.push((
        "nav_past_gate_between_corners",
        nav_past_gate_between_corners(),
    ));
    checks.push(("additive_texture_not_met", additive_texture()));
    checks.push(("damaged_mesh_left_out", damaged_mesh()));
    checks.push(("floor_clutter_left_out", floor_clutter()));
    checks.push(("floor_grounds_follow_material", floor_grounds()));
    checks.push(("rooms_out_of_sight", rooms_out_of_sight()));
    checks.push(("placeable_box_prop", box_prop()));
    checks.push(("placeable_low_parts", low_parts()));
    checks.push(("placeable_shape_marks_its_floor", shape_routes_pass()));
    checks.push(("edge_walls_furniture_rules", furniture_rules()));
    checks.push(("edge_walls_low_benches", low_benches()));
    checks.push(("clip_leave_steep_faces", leave_steep_faces()));
    checks.push((
        "door_placeholder_vertical_sheets",
        door_placeholder_vertical_sheets(),
    ));
    checks.push((
        "footprintless_corpse_base_dropped",
        footprintless_corpse_base_dropped(),
    ));
    checks
}

/// Probes written but not yet approved by the owner. They join [`probes`]
/// and the approved test `surface_probes` once approved. `kjk collision
/// probes` runs them.
pub fn awaiting_approval() -> Vec<(&'static str, Result<String, String>)> {
    vec![
        ("edge_walls_island_jump", island_jump()),
        ("edge_walls_island_refusals", island_refusals()),
        ("roof_walls_high_tops", high_tops()),
        ("roof_walls_catwalk", catwalk()),
        ("roof_walls_slope_merge", slope_merge()),
        ("roof_walls_sparse_sky", sparse_sky()),
        ("roof_walls_over_a_shelf", over_a_shelf()),
        ("footprint_cut_many_disjoint", footprint_cut_many_disjoint()),
    ]
}

/// The walls round high tops (`crate::roofs`) over the walkable faces
/// `walkable`, with the boxes `solids` standing on them (each walkable
/// face is solid too), as a level of their own; and how many there are.
fn roof_walls(walkable: &Floor, solids: &[Corners]) -> (collision::Level, usize) {
    roof_walls_over(walkable, &[], solids)
}

/// `roof_walls` with the faces `unwalkable` in the walkmesh and the solid
/// as well. No character walks on these faces, so they are left out of the
/// walkable faces that the walls are built over.
fn roof_walls_over(
    walkable: &Floor,
    unwalkable: &Floor,
    solids: &[Corners],
) -> (collision::Level, usize) {
    use collision::{LevelBuilder, Tag};
    let mut floor = LevelBuilder::new();
    let mut solid = LevelBuilder::new();
    let unwalkable = unwalkable.iter().map(|(corners, _)| (corners, &0));
    for (corners, material) in walkable.iter().map(|(c, m)| (c, m)).chain(unwalkable) {
        let tag = Tag::level(Contents::SOLID, *material as u16);
        floor.triangle(*corners, tag);
        solid.triangle(*corners, tag);
    }
    for (low, high) in solids {
        solid.aabb(*low, *high, Tag::level(Contents::SOLID, 0));
    }
    let (floor, solid) = (floor.build(), solid.build());
    let walls = crate::roofs::walls(walkable, &floor, &solid, &test_surfaces());
    let mut level = LevelBuilder::new();
    for wall in &walls {
        wall.add_to(&mut level, Tag::level(Contents::WALK_CLIP, 0));
    }
    (level.build(), walls.len())
}

/// How far a player's box gets of a run along X at y = 0 in `level`, from
/// `from` to `to`, its soles `soles` up.
fn run_along_x(level: &collision::Level, from: f32, to: f32, soles: f32) -> f32 {
    let box_ = player();
    let z = soles - box_.mins[2];
    let hit = level.trace([from, 0.0, z], [to, 0.0, z], &box_, Contents::PLAYER_SOLID);
    hit.fraction * (to - from).abs()
}

/// The walls round high tops (`crate::roofs`). A walkable floor 8 m square
/// has a slab 4 m up over part of it (an overhang, x from 1 to 3) and a
/// crate 1 m high on it (x from -3 to -2). A player's box running at the
/// slab with its soles just over the slab's top is stopped by a wall
/// before the slab. The same box running under the slab on the floor, and
/// one running onto the crate's top, meet no wall.
fn high_tops() -> Result<String, String> {
    let slab = ([1.0, -1.0, 4.0], [3.0, 1.0, 4.3]);
    let crate_ = ([-3.0, -1.0, 0.0], [-2.0, 1.0, 1.0]);
    let (level, count) = roof_walls(&rect([-4.0, -4.0], [4.0, 4.0]), &[slab, crate_]);
    let onto_slab = run_along_x(&level, 0.0, 2.0, 4.4);
    let under_slab = run_along_x(&level, 0.0, 2.0, 0.05);
    let onto_crate = run_along_x(&level, -1.0, -2.5, 1.05);
    let detail = format!(
        "{count} walls; onto the slab {onto_slab:.2} m of 2, under it {under_slab:.2} m of 2, onto the crate {onto_crate:.2} m of 1.5"
    );
    let ok = onto_slab < 1.0 && under_slab >= 2.0 - 1e-3 && onto_crate >= 1.5 - 1e-3;
    if ok { Ok(detail) } else { Err(detail) }
}

/// A walkable catwalk beside a high top. A walkable floor 8 m square has a
/// ledge on it whose top is 3.1 m up (x from -2 to 0), and a walkable
/// catwalk (x from 0.2 to 3) ends 0.2 m past the grid line the ledge's
/// columns end on. With the catwalk as high as the ledge (3.0 m), and with
/// it 0.45 m over the ledge's top (between how far the look down and the
/// look up for a floor overhead used to start), a box on the catwalk walks
/// to the catwalk's edge without meeting a wall. A box at the ledge's top
/// coming from the far side is still stopped by a wall.
fn catwalk() -> Result<String, String> {
    let ledge = ([-2.0, -1.0, 0.0], [0.0, 1.0, 3.1]);
    let mut details = Vec::new();
    let mut ok = true;
    for height in [3.0, 3.55] {
        let mut walkable = rect([-4.0, -4.0], [4.0, 4.0]);
        walkable.extend(
            rect([0.2, -1.0], [3.0, 1.0])
                .into_iter()
                .map(|(corners, material)| (corners.map(|[x, y, _]| [x, y, height]), material)),
        );
        let (level, count) = roof_walls(&walkable, &[ledge]);
        let along = run_along_x(&level, 2.5, 0.2, height + 0.05);
        let from_far = run_along_x(&level, -3.5, -1.0, 3.2);
        ok &= along >= 2.3 - 1e-3 && from_far < 2.5 - 1e-3;
        details.push(format!(
            "catwalk {height} m: {count} walls, along it {along:.2} m of 2.3, onto the ledge from the far side {from_far:.2} m of 2.5"
        ));
    }
    let detail = details.join("; ");
    if ok { Ok(detail) } else { Err(detail) }
}

/// Sides along one grid line under a top sloping down 0.2 m a side
/// (`crate::roofs::merge`), with tops sloping down as much, make several
/// walls. In none of them are the feet, or the tops, of its sides more
/// than 0.25 m apart, so no wall drifts down the slope below its sides.
fn slope_merge() -> Result<String, String> {
    let sides: Vec<(u8, usize, usize, [f32; 2])> = (0..12)
        .map(|at| (0, 3, at, [5.0 - 0.2 * at as f32, 9.0 - 0.2 * at as f32]))
        .collect();
    let runs = crate::roofs::merge(sides);
    let spread = runs
        .iter()
        .map(|(.., [feet, tops])| (feet[1] - feet[0]).max(tops[1] - tops[0]))
        .fold(0.0f32, f32::max);
    let covered: usize = runs.iter().map(|run| run.3 - run.2).sum();
    let detail = format!(
        "{} walls over {covered} sides, the widest spread of feet or tops {spread:.2} m",
        runs.len()
    );
    let ok = runs.len() > 1 && covered == 12 && spread <= crate::roofs::MERGE + 1e-4;
    if ok { Ok(detail) } else { Err(detail) }
}

/// The walls round a top over a walkmesh face that is higher than every
/// walkable face. A walkable floor 8 m square is at z = 0. A walkmesh face
/// that no character walks on (a shelf) is 2 m up, from x = 1 to x = 3. A
/// slab hangs from 13.6 m to 13.8 m over the shelf. The box is let down from
/// 12.5 m over the shelf, so the box rests on the slab. The skip of empty
/// columns must still look at the slab's columns, though the slab starts
/// higher than 12.5 m over the walkable floor. A player's box running at the
/// slab with its soles just over the slab's top is stopped by a wall.
fn over_a_shelf() -> Result<String, String> {
    let shelf: Vec<_> = rect([1.0, -1.0], [3.0, 1.0])
        .into_iter()
        .map(|(corners, material)| (corners.map(|[x, y, _]| [x, y, 2.0]), material))
        .collect();
    let slab = ([1.0, -1.0, 13.6], [3.0, 1.0, 13.8]);
    let (level, count) = roof_walls_over(&rect([-4.0, -4.0], [4.0, 4.0]), &shelf, &[slab]);
    let onto = run_along_x(&level, 0.0, 2.0, 13.9);
    let detail = format!("{count} walls, onto the slab {onto:.2} m of 2");
    if count > 0 && onto < 1.0 {
        Ok(detail)
    } else {
        Err(detail)
    }
}

/// The walls round high tops over a walkable floor 4 km square, with one
/// slab 2 m square 4 m over the floor's middle. The walls are built only
/// round the slab, and a player's box running at the slab's top is stopped
/// by one. The same floor with no slab gets no walls. A turret area such as
/// `m12ab` has a walkmesh kilometres wide. Each column of such an area
/// that no solid overlaps is skipped, so the walls are built quickly.
fn sparse_sky() -> Result<String, String> {
    let slab = ([-1.0, -1.0, 4.0], [1.0, 1.0, 4.3]);
    let (level, count) = roof_walls(&rect([-2000.0, -2000.0], [2000.0, 2000.0]), &[slab]);
    let onto = run_along_x(&level, -3.0, 0.0, 4.4);
    let (_, empty_count) = roof_walls(&rect([-2000.0, -2000.0], [2000.0, 2000.0]), &[]);
    let detail = format!("{count} walls around pillar, onto {onto:.2} m of 3, empty {empty_count}");
    if count > 0 && onto < 2.0 && empty_count == 0 {
        Ok(detail)
    } else {
        Err(detail)
    }
}

/// One floor triangle of 5000 m² cut by the footprints of 40 placeables,
/// each a square of 1 m made of 4 triangles. The cut floor still covers
/// 5000 m², and it has fewer than 5000 faces. Before, each footprint cut
/// every piece left by the footprints before it again, and the count of
/// faces grew past what the build could finish. Mission to Sleheyron's
/// arena `slem60` has 45 dung heaps on one floor.
fn footprint_cut_many_disjoint() -> Result<String, String> {
    let floor = [[[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [0.0, 100.0, 0.0]]];
    let mut prints = Vec::new();
    for k in 0..40 {
        let x = 2.0 + (k % 8) as f32 * 5.0;
        let y = 2.0 + (k / 8) as f32 * 5.0;
        // Each footprint is a square cut into 4 triangles that meet at its
        // middle.
        let c = [x + 0.5, y + 0.5, 0.0];
        let p = [
            [x, y, 0.0],
            [x + 1.0, y, 0.0],
            [x + 1.0, y + 1.0, 0.0],
            [x, y + 1.0, 0.0],
        ];
        for i in 0..4 {
            prints.push([c, p[i], p[(i + 1) % 4]]);
        }
    }
    let faces = crate::footprints::cut(&floor, &prints);
    let total_area: f32 = faces
        .iter()
        .map(|[a, b, c]| {
            ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() * 0.5
        })
        .sum();
    let detail = format!("{} faces, area {total_area:.1} m² of 5000.0", faces.len());
    if faces.len() < 5000 && (total_area - 5000.0).abs() < 1.0 {
        Ok(detail)
    } else {
        Err(detail)
    }
}

/// Which rooms' drawn triangles are left out of the level
/// (`crate::laid_over`). A hall and a corridor see each other, and each has
/// a floor 10 m square at z = 5, the corridor's east of the hall's. The
/// corridor and four rooms that the visibility file cuts off from both
/// have a wall
/// 2 m high, from z = 4.5 to 6.5. A deck with its own floor at z = 1.8, its
/// wall standing on the hall's floor, is left out. The same deck is kept in
/// an area with no visibility file, where no room is cut off from the
/// others. A stage with its own floor, its wall far from
/// any other room's floor, is kept. A sky with no floor of its own, its
/// wall on the hall's floor, is kept, because the renderer draws it from
/// every room. A balcony with its own floor, its wall 3 m over the hall's
/// floor, higher than a standing body, is kept. The corridor, which the
/// hall sees, keeps its wall on the hall's floor. Names match whatever
/// their case.
fn rooms_out_of_sight() -> Result<String, String> {
    let room = |model: &str, visible: &[&str]| asset_odyssey::module::RoomIr {
        model: model.to_string(),
        position: [0.0; 3],
        visible: visible.iter().map(|name| name.to_string()).collect(),
        has_walkmesh: true,
        disable_weather: false,
        force_rating: 0,
        acoustics: 0,
    };
    let square = |x: f32, y: f32, z: f32, size: f32| {
        let corner = |dx: f32, dy: f32| [x + dx * size, y + dy * size, z];
        [
            [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0)],
            [corner(0.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)],
        ]
    };
    // A wall across y from x, 2 m wide, from `bottom` 2 m up.
    let wall = |x: f32, bottom: f32| {
        let top = bottom + 2.0;
        [
            [[x, 4.0, bottom], [x, 6.0, bottom], [x, 6.0, top]],
            [[x, 4.0, bottom], [x, 6.0, top], [x, 4.0, top]],
        ]
    };
    // Hall, corridor, deck, stage, sky, balcony.
    let floors: Vec<([[f32; 3]; 3], usize)> = [
        (0, square(0.0, 0.0, 5.0, 10.0)),
        (1, square(10.0, 0.0, 5.0, 10.0)),
        (2, square(-20.0, 0.0, 1.8, 10.0)),
        (3, square(-40.0, 0.0, 5.0, 10.0)),
        (5, square(-60.0, 0.0, 5.0, 10.0)),
    ]
    .into_iter()
    .flat_map(|(room, faces)| faces.map(|corners| (corners, room)))
    .collect();
    let drawn: Vec<(usize, [[f32; 3]; 3], String)> = [
        (1, wall(5.0, 4.5)),
        (2, wall(5.0, 4.5)),
        (3, wall(-35.0, 4.5)),
        (4, wall(5.0, 4.5)),
        (5, wall(5.0, 8.0)),
    ]
    .into_iter()
    .flat_map(|(room, faces)| faces.map(|corners| (room, corners, String::new())))
    .collect();
    let rooms = |listed: bool| {
        let sees = |names: &'static [&'static str]| if listed { names } else { &[] };
        [
            room("Hall", sees(&["corridor"])),
            room("Corridor", sees(&["hall"])),
            room("Deck", &[]),
            room("Stage", sees(&["stage"])),
            room("Sky", &[]),
            room("Balcony", &[]),
        ]
    };
    let found = (
        crate::laid_over(&rooms(true), &floors, &drawn),
        crate::laid_over(&rooms(false), &floors, &drawn),
    );
    let what = format!("{found:?}");
    if found
        == (
            vec![false, false, true, false, false, false],
            vec![false; 6],
        )
    {
        Ok(what)
    } else {
        Err(what)
    }
}

/// A placeable's drawn shape shuts only the navigation mesh's floor it
/// stands over (`collision::nav::NavMesh::mark`). Counted as a body's width
/// round each face's points, the chairs round Javyyar's cantina tables on
/// Taris shut the floor between them. Not counted, a swoop bike's shape on
/// Tatooine's Anchorhead, standing out past its footprint, stalled the
/// walk to the exit. On an 8 m floor of 1 m squares: a box 2 m square and
/// 0.9 m high tags the faces under it as its placeable's, and so does one
/// 0.3 m high, lower than a step, that a walker may not step onto; two
/// boxes 0.6 m square with a metre between them tag none; a walkable base
/// 0.25 m high, 2 m square, tags none.
fn shape_routes_pass() -> Result<String, String> {
    use collision::{LevelBuilder, Tag};
    let floor: Vec<[[f32; 3]; 3]> = (0..8)
        .flat_map(|i| (0..8).map(move |j| (i as f32 - 4.0, j as f32 - 4.0)))
        .flat_map(|(x, y)| {
            let [a, b, c, d] = [[x, y], [x + 1.0, y], [x + 1.0, y + 1.0], [x, y + 1.0]]
                .map(|[x, y]| [x, y, 0.0f32]);
            [[a, b, c], [a, c, d]]
        })
        .collect();
    let tagged = |boxes: &[([f32; 3], [f32; 3])], contents: Contents| {
        let mut level = LevelBuilder::new();
        for corners in &floor {
            level.triangle(*corners, Tag::level(Contents::SOLID, 1));
        }
        for (min, max) in boxes {
            for (corners, _) in cuboid(*min, *max) {
                level.triangle(
                    corners,
                    Tag {
                        entity: Some(1),
                        ..Tag::level(contents, 0)
                    },
                );
            }
        }
        let mut nav = collision::nav::NavMesh::build(&floor, 0.5);
        nav.mark(&level.build());
        nav.faces
            .iter()
            .filter(|face| face.entity.is_some())
            .count()
    };
    let solid = Contents::SHAPE | Contents::NONWALK;
    let big = tagged(&[([-1.0, -1.0, 0.0], [1.0, 1.0, 0.9])], solid);
    let pair = tagged(
        &[
            ([-1.1, -0.3, 0.0], [-0.5, 0.3, 0.9]),
            ([0.5, -0.3, 0.0], [1.1, 0.3, 0.9]),
        ],
        solid,
    );
    let base = tagged(&[([-1.0, -1.0, 0.0], [1.0, 1.0, 0.25])], Contents::SHAPE);
    let low = tagged(&[([-1.0, -1.0, 0.0], [1.0, 1.0, 0.3])], solid);
    let detail = format!(
        "faces tagged under a 2 m box {big}, by two chairs a metre apart {pair}, by a low base {base}, under a low non-walkable box {low}"
    );
    if big > 0 && pair == 0 && base == 0 && low > 0 {
        Ok(detail)
    } else {
        Err(detail)
    }
}

/// A box's twelve triangles, its corners shared so they touch, with no
/// texture.
fn cuboid(min: [f32; 3], max: [f32; 3]) -> Vec<([[f32; 3]; 3], String)> {
    let corner = |k: usize| -> [f32; 3] {
        std::array::from_fn(|axis| {
            if k >> axis & 1 == 1 {
                max[axis]
            } else {
                min[axis]
            }
        })
    };
    // Each face's four corners, by the bits of the axes at their max.
    const FACES: [[usize; 4]; 6] = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    FACES
        .iter()
        .flat_map(|[a, b, c, d]| {
            [
                [corner(*a), corner(*b), corner(*c)],
                [corner(*a), corner(*c), corner(*d)],
            ]
        })
        .map(|corners| (corners, String::new()))
        .collect()
}

/// A walkable floor, 8 m square round the origin, as a walkmesh.
fn flat_floor() -> collision::Level {
    use collision::{LevelBuilder, Tag};
    let mut floor = LevelBuilder::new();
    let [a, b, c, d] =
        [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]].map(|[x, y]| [x, y, 0.0f32]);
    for corners in [[a, b, c], [a, c, d]] {
        floor.triangle(corners, Tag::level(Contents::SOLID, 1));
    }
    floor.build()
}

/// The floor with a made-up placeable's drawn triangles sorted
/// (`crate::placeable_shape`, facing +X) and put in as `build_area` puts
/// them, owned by entity 1; and the shape.
fn prop_level(drawn: Vec<([[f32; 3]; 3], String)>) -> (collision::Level, crate::Shape) {
    use collision::{LevelBuilder, Tag};
    let floor = flat_floor();
    let shape = crate::placeable_shape(drawn, &floor, &test_surfaces(), (0.0, 1.0));
    let mut level = LevelBuilder::new();
    let [a, b, c, d] =
        [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]].map(|[x, y]| [x, y, 0.0f32]);
    for corners in [[a, b, c], [a, c, d]] {
        level.triangle(corners, Tag::level(Contents::SOLID, 1));
    }
    for (corners, _, base) in &shape.solid {
        let contents = if *base {
            Contents::SHAPE
        } else {
            Contents::SHAPE | Contents::NONWALK
        };
        level.triangle(
            *corners,
            Tag {
                entity: Some(1),
                ..Tag::level(contents, 0)
            },
        );
    }
    (level.build(), shape)
}

/// A run of the player's box along X at `y`, its soles `soles` over the
/// floor, from x = -3 to 3: where its middle stopped, and what it hit.
fn run_x(level: &collision::Level, y: f32, soles: f32) -> collision::Trace {
    let box_ = player();
    let z = soles - box_.mins[2];
    level.trace([-3.0, y, z], [3.0, y, z], &box_, Contents::PLAYER_SOLID)
}

/// A footlocker-sized box prop (1.2 m by 0.6 m, 0.4 m high, lower than a
/// step) is solid and `NONWALK` where it is drawn, with no wall round it:
/// a point dropped on it rests on its top; a box walking at it, its soles
/// on the floor or halfway up the prop, is stopped by its side (a box the
/// sim lifts a step clears the top, and the sim refuses to set it down on
/// a placeable's top); a box at a jump's height (soles 1.2 m up) and one at
/// 2.2 m pass over it.
fn box_prop() -> Result<String, String> {
    let (level, shape) = prop_level(cuboid([-0.6, -0.3, 0.0], [0.6, 0.3, 0.4]));
    let mut wrong = Vec::new();
    if shape.left_out > 0 || shape.solid.iter().any(|(_, _, base)| *base) {
        wrong.push(format!(
            "{} triangles left out, {} kept as floor",
            shape.left_out,
            shape.solid.iter().filter(|(_, _, base)| *base).count()
        ));
    }
    let drop = level.trace(
        [0.0, 0.0, 2.0],
        [0.0, 0.0, -1.0],
        &Extents::POINT,
        Contents::PLAYER_SOLID,
    );
    if !(near(drop.end[2], 0.4, 0.01)
        && drop.contents.intersects(Contents::NONWALK)
        && drop.entity == Some(1))
    {
        wrong.push(format!("a dropped point rests at {:.2} m", drop.end[2]));
    }
    let side = -0.6 - player().maxs[0];
    for (what, soles) in [("from the floor", 0.01), ("halfway up its side", 0.2)] {
        let run = run_x(&level, 0.0, soles);
        if !(near(run.end[0], side, 0.02) && run.entity == Some(1)) {
            wrong.push(format!("a walk {what} stopped at x {:.2}", run.end[0]));
        }
    }
    for soles in [1.2, 2.2] {
        let run = run_x(&level, 0.0, soles);
        if run.fraction < 1.0 {
            wrong.push(format!("a box {soles} m up stopped at x {:.2}", run.end[0]));
        }
    }
    if wrong.is_empty() {
        Ok("a point rests on the top, walks are stopped by the side, boxes at 1.2 m and 2.2 m pass over".into())
    } else {
        Err(wrong.join("; "))
    }
}

/// Low parts of a placeable (`crate::placeable_shape`). A pile of small
/// pieces (cubes 0.2 m across and 0.3 m high, a pipe 0.6 m high), each
/// covering less than half of the player's box, is left out: a box walks
/// across it on the floor. A cage's foot (a base 1.6 m square and 0.2 m
/// high, a ridge 0.05 m higher along one rim, touching it, and a post 2 m
/// high standing on the far corner) keeps its base and ridge as floor: a box walking from the floor is stopped by the ridge,
/// which is no `NONWALK`, so the sim steps it up; lifted a step it crosses
/// the whole base and off the far side. The post stays solid.
fn low_parts() -> Result<String, String> {
    let mut wrong = Vec::new();
    let pile: Vec<_> = [[-0.5, -0.5], [0.3, -0.4], [-0.2, 0.4], [0.5, 0.5]]
        .into_iter()
        .flat_map(|[x, y]| cuboid([x - 0.1, y - 0.1, 0.0], [x + 0.1, y + 0.1, 0.3]))
        .chain(cuboid([-0.05, -0.05, 0.0], [0.05, 0.05, 0.6]))
        .collect();
    let (level, shape) = prop_level(pile);
    if !shape.solid.is_empty() {
        wrong.push(format!("{} triangles of the pile kept", shape.solid.len()));
    }
    for y in [-0.5, 0.0, 0.4] {
        let run = run_x(&level, y, 0.01);
        if run.fraction < 1.0 {
            wrong.push(format!(
                "a walk across the pile at y {y} stopped at x {:.2}",
                run.end[0]
            ));
        }
    }
    // The base, a ridge on its near rim sharing the base's top corners,
    // and a post on its far corner.
    let h = 0.8;
    let mut cage: Vec<_> = cuboid([-h, -h, 0.0], [h, h, 0.2]);
    cage.extend(cuboid([-h, -h, 0.2], [-h + 0.1, h, 0.25]));
    cage.extend(cuboid([0.6, 0.6, 0.2], [0.75, 0.75, 2.0]));
    let posts = 12;
    let (level, shape) = prop_level(cage);
    let floor = shape.solid.iter().filter(|(_, _, base)| *base).count();
    let solid = shape.solid.len() - floor;
    if solid != posts || shape.left_out > 0 {
        wrong.push(format!(
            "the cage kept {floor} triangles as floor, {solid} solid, left out {}",
            shape.left_out
        ));
    }
    let edge = -h - player().maxs[0];
    let walk = run_x(&level, 0.0, 0.01);
    if !(near(walk.end[0], edge, 0.02) && !walk.contents.intersects(Contents::NONWALK)) {
        wrong.push(format!(
            "a walk at the cage stopped at x {:.2}",
            walk.end[0]
        ));
    }
    let step = collision::player::STEP_HEIGHT * collision::UNIT;
    let lifted = run_x(&level, 0.0, step);
    if lifted.fraction < 1.0 {
        wrong.push(format!(
            "a walk lifted a step over the cage stopped at x {:.2}",
            lifted.end[0]
        ));
    }
    if wrong.is_empty() {
        Ok("the pile is left out and walked across; the cage's base and ridge are floor, stepped onto and crossed; its post is solid".into())
    } else {
        Err(wrong.join("; "))
    }
}

/// Each walkable `surfacemat.2da` row steps on the ground its `sound`
/// column names (dirt, grass, stone, wood, water, carpet as rug, metal,
/// leaves as grass; mud as JA's mud), and Taris's Undercity floors
/// (`lts_un…`, marked dirt, grass, stone and metal) step as their material,
/// not as metal for being Taris's (#268); Tatooine's dirt is sand.
fn floor_grounds() -> Result<String, String> {
    use collision::Ground;
    const CASES: [(u32, &str, Ground); 17] = [
        (1, "", Ground::Dirt),
        (3, "", Ground::Grass),
        (4, "", Ground::Stone),
        (5, "", Ground::Wood),
        (6, "", Ground::Water),
        (9, "", Ground::Rug),
        (10, "", Ground::Metal),
        (11, "", Ground::Water),
        (12, "", Ground::Water),
        (13, "", Ground::Mud),
        (14, "", Ground::Grass),
        (1, "lts_unflr06", Ground::Dirt),
        (3, "lts_unflr06", Ground::Grass),
        (4, "lts_unwal02", Ground::Stone),
        (10, "lts_unflr06", Ground::Metal),
        (10, "lts_floor01", Ground::Metal),
        (1, "lta_flr01a", Ground::Sand),
    ];
    let wrong: Vec<String> = CASES
        .iter()
        .filter_map(|&(material, texture, want)| {
            let got = crate::ground::of(material, texture);
            (got != want).then(|| format!("{material} {texture:?}: {got:?}, not {want:?}"))
        })
        .collect();
    if wrong.is_empty() {
        Ok(format!("{} floors", CASES.len()))
    } else {
        Err(wrong.join("; "))
    }
}

/// Drawn triangles low on the floor are left to the walkmesh
/// (`crate::floor_clutter`), as KOTOR's walker walks through them: on a
/// made-up walkmesh, a 4 m floor with a 1 m hole (a console's), a pipe's
/// top and side, a skirt sloping off the console onto the floor and its
/// side with a corner over the hole a step up are clutter; the console's
/// top, a side rising a metre over the hole, a crate's side 0.6 m up and
/// floor drawn flat at the floor's height are kept.
fn floor_clutter() -> Result<String, String> {
    use collision::{LevelBuilder, Tag};
    let quad = |[x0, y0, x1, y1]: [f32; 4]| -> [[[f32; 3]; 3]; 2] {
        [
            [[x0, y0, 0.0], [x1, y0, 0.0], [x1, y1, 0.0]],
            [[x0, y0, 0.0], [x1, y1, 0.0], [x0, y1, 0.0]],
        ]
    };
    let mut walkmesh = LevelBuilder::new();
    for rect in [
        [0.0, 0.0, 4.0, 1.0],
        [0.0, 2.0, 4.0, 4.0],
        [0.0, 1.0, 1.0, 2.0],
        [2.0, 1.0, 4.0, 2.0],
    ] {
        for corners in quad(rect) {
            walkmesh.triangle(corners, Tag::level(Contents::SOLID, 1));
        }
    }
    let walkmesh = walkmesh.build();
    let cases: [(&str, [[f32; 3]; 3], bool); 8] = [
        (
            "pipe top",
            [[3.0, 0.2, 0.12], [3.5, 0.2, 0.12], [3.5, 0.8, 0.15]],
            true,
        ),
        (
            "pipe side",
            [[3.0, 0.2, 0.0], [3.0, 0.8, 0.0], [3.0, 0.8, 0.15]],
            true,
        ),
        (
            "skirt slope",
            [[1.2, 0.9, 0.0], [1.8, 0.9, 0.0], [1.5, 1.1, 0.2]],
            true,
        ),
        (
            "skirt side",
            [[1.2, 0.9, 0.0], [1.2, 1.1, 0.2], [1.2, 1.3, 0.4]],
            true,
        ),
        (
            "console top",
            [[1.1, 1.1, 0.4], [1.9, 1.1, 0.4], [1.5, 1.9, 0.4]],
            false,
        ),
        (
            "console side",
            [[1.2, 0.95, 0.0], [1.8, 0.95, 0.0], [1.5, 1.4, 1.0]],
            false,
        ),
        (
            "crate side",
            [[3.0, 3.0, 0.0], [3.5, 3.0, 0.0], [3.2, 3.0, 0.6]],
            false,
        ),
        (
            "floor drawn flat",
            [[0.5, 0.5, 0.0], [1.5, 0.5, 0.0], [1.5, 1.5, 0.0]],
            false,
        ),
    ];
    let surfaces = test_surfaces();
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(_, corners, clutter)| {
            crate::floor_clutter(&walkmesh, &surfaces, corners) != *clutter
        })
        .map(|(name, _, clutter)| format!("{name} {}", if *clutter { "kept" } else { "left out" }))
        .collect();
    if wrong.is_empty() {
        Ok(format!("{} drawn triangles told apart", cases.len()))
    } else {
        Err(wrong.join(", "))
    }
}

/// A room mesh whose texture blends additively is drawn, never met
/// (`Loader::additive`, read by `build_area`): Korriban's secret tomb hangs
/// such a cloud of light (`korfx_clouds`) along the minefield of Dxun's
/// vision. One with its own blending, or with none, is met.
fn additive_texture() -> Result<String, String> {
    let files = asset_odyssey::made::Files(
        [
            ("cloud.txi", "blending additive\n"),
            ("leaves.txi", "blending punchthrough\n"),
            ("wall.txi", "decal 0\n"),
        ]
        .map(|(name, text)| (name.to_string(), text.as_bytes().to_vec()))
        .into(),
    );
    let loader = crate::Loader { source: &files };
    let seen = ["cloud", "leaves", "wall", "none"].map(|name| loader.additive(name));
    let what = format!("{seen:?}");
    if seen == [true, false, false, false] {
        Ok(what)
    } else {
        Err(what)
    }
}

/// A room of two meshes, one of them with one corner 1e9 m out, as a
/// damaged file's: the whole of that mesh is left out of the level, its two
/// good-looking triangles with it, and the other mesh is met.
fn damaged_mesh() -> Result<String, String> {
    use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
    let mesh = |far: f32| MeshIr {
        node: 0,
        positions: [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [far, 1.0, 1.0]].to_vec(),
        normals: Vec::new(),
        uv1: Vec::new(),
        uv2: Vec::new(),
        indices: vec![0, 1, 2, 0, 2, 1, 1, 2, 3],
        texture: None,
        lightmap: None,
        transparency_hint: 0,
        skinned: false,
        shadow: false,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: None,
        dangly: None,
        referenced: false,
    };
    let room = ModelIr {
        id: 0,
        name: "room".into(),
        supermodel: None,
        nodes: vec![NodeIr {
            name: "room".into(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: false,
        }],
        meshes: vec![mesh(1.0), mesh(1.0e9)],
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    };
    let files = asset_odyssey::made::Files([].into());
    let mut skipped = Default::default();
    let met = crate::model_triangles(
        &crate::Loader { source: &files },
        &room,
        |p| p,
        crate::ROOM_SEE_THROUGH_HINT,
        &mut Default::default(),
        &mut skipped,
    );
    let what = format!("{} triangles met, left out {skipped:?}", met.len());
    if met.len() == 3 && skipped.get("damaged mesh") == Some(&3) {
        Ok(what)
    } else {
        Err(what)
    }
}

/// Surfaces with row 1 walkable, for made-up walkmeshes.
fn test_surfaces() -> Surfaces {
    Surfaces {
        rows: [false, true]
            .map(|walk| crate::SurfaceMat {
                label: String::new(),
                walk,
                walk_check: true,
                line_of_sight: true,
                grass: false,
            })
            .to_vec(),
    }
}

/// A level of the edge walls of `walkable` (material 1 faces at any
/// height), 10 m high.
fn walls_of(walkable: &[([[f32; 3]; 3], u32)]) -> collision::Level {
    use collision::{LevelBuilder, Tag};
    let mut floor = LevelBuilder::new();
    for (corners, material) in walkable {
        floor.triangle(*corners, Tag::level(Contents::SOLID, *material as u16));
    }
    let floor = floor.build();
    let options = crate::EdgeWalls { height: 10.0 };
    let mut level = LevelBuilder::new();
    for wall in crate::edges::walls(walkable, &floor, None, &test_surfaces(), &options) {
        wall.add_to(&mut level, Tag::level(Contents::WALK_CLIP, 0));
    }
    level.build()
}

/// A box's low and high corners.
type Corners = ([f32; 3], [f32; 3]);

/// A floor with an open edge along y = 0 and, behind the edge, a piece of
/// furniture `furniture` (a box's corners), under a roof 4 m up or the
/// sky, before a wall up to the roof 1.2 m behind the edge or open ground: how far a player's box gets from the floor over the edge at x = 2,
/// walking (lifted a step, as a step up lifts it), at the height of a jump
/// (its soles 1.2 m up) and of a Force jump (3.7 m up), and at a jump's
/// height beside the furniture (x = 0.2). Each run is 1.6 m long, from a
/// metre before the edge.
fn over_furniture(furniture: Corners, roofed: bool, walled: bool) -> [f32; 4] {
    let mut solids = vec![furniture];
    if roofed {
        solids.push(([-10.0, -10.0, 4.0], [10.0, 10.0, 4.1]));
    }
    if walled {
        solids.push(([-10.0, 1.2, 0.0], [10.0, 1.3, 4.0]));
    }
    let floor = rect([0.0, -4.0], [4.0, 0.0]);
    let [walk, jump, flight] = edge_runs(&floor, &solids, 2.0);
    let [_, beside, _] = edge_runs(&floor, &solids, 0.2);
    [walk, jump, flight, beside]
}

/// Walkable faces with their materials.
type Floor = [([[f32; 3]; 3], u32)];

/// A walkable rectangle from `low` to `high` (x, y) at height 0, as two
/// faces.
fn rect(low: [f32; 2], high: [f32; 2]) -> Vec<([[f32; 3]; 3], u32)> {
    let [a, b, c, d] = [
        [low[0], high[1], 0.0],
        [high[0], high[1], 0.0],
        [high[0], low[1], 0.0],
        [low[0], low[1], 0.0f32],
    ];
    vec![([a, b, c], 1), ([a, c, d], 1)]
}

/// The edge walls of `walkable` with the rooms' solid `solids` (boxes)
/// behind them, indoors by the rooms' roof over each face: how far a
/// player's box gets from y = -1 to y = 0.6 at `x`, lifted a step, with
/// its soles 1.2 m up (a jump), and 3.7 m up (a Force jump).
fn edge_runs(walkable: &Floor, solids: &[Corners], x: f32) -> [f32; 3] {
    runs_over(walkable, &[], solids, x)
}

/// [`edge_runs`] with `nonwalk` faces (material 0) in the walkmesh too.
fn runs_over(walkable: &Floor, nonwalk: &Floor, solids: &[Corners], x: f32) -> [f32; 3] {
    runs_over_with(walkable, nonwalk, x, |rooms| {
        for (low, high) in solids {
            rooms.aabb(*low, *high, collision::Tag::level(Contents::SOLID, 0));
        }
    })
    .0
}

/// [`runs_over`] with the solid added by `fill`, and the number of
/// islands whose walls the rule lowered.
fn runs_over_with(
    walkable: &Floor,
    nonwalk: &Floor,
    x: f32,
    fill: impl FnOnce(&mut collision::LevelBuilder),
) -> ([f32; 3], usize) {
    use collision::{LevelBuilder, Tag};
    let mut floor = LevelBuilder::new();
    let mut rooms = LevelBuilder::new();
    for (corners, material) in walkable.iter().chain(nonwalk) {
        let tag = Tag::level(Contents::SOLID, *material as u16);
        floor.triangle(*corners, tag);
        rooms.triangle(*corners, tag);
    }
    fill(&mut rooms);
    let (floor, rooms) = (floor.build(), rooms.build());
    let options = crate::EdgeWalls { height: 10.0 };
    let mut level = LevelBuilder::new();
    let indoors: Vec<bool> = walkable
        .iter()
        .map(|(corners, _)| crate::edges::roofed(&rooms, corners))
        .collect();
    let furniture = crate::edges::Furniture {
        rooms: &rooms,
        placed: &rooms,
        indoors: &indoors,
        room: &vec![0; walkable.len()],
    };
    let (walls, islands) = crate::edges::walls_and_islands(
        walkable,
        &floor,
        Some(furniture),
        &test_surfaces(),
        &options,
    );
    for wall in walls {
        wall.add_to(&mut level, Tag::level(Contents::WALK_CLIP, 0));
    }
    let level = level.build();
    let box_ = player();
    let run = |soles: f32| {
        let z = soles - box_.mins[2];
        let hit = level.trace([x, -1.0, z], [x, 0.6, z], &box_, Contents::PLAYER_SOLID);
        hit.fraction * 1.6
    };
    let step = collision::player::STEP_HEIGHT * collision::UNIT;
    ([run(step), run(1.2), run(3.7)], islands.len())
}

/// A clip file's `leave` box (`crate::left_out`) leaves out a walkmesh face
/// only when it is non-walkable, steep (a wall's) and has all three corners
/// in the box: an upright face inside is left out; the same face walkable,
/// a flat non-walkable face inside, and an upright face with a corner
/// outside are kept.
fn leave_steep_faces() -> Result<String, String> {
    let clip = collision::clip_file::ClipFile::parse("leave corner 0 0 0 4 4 7")
        .map_err(|error| error.to_string())?;
    let upright = [[1.0, 1.0, 0.0], [3.0, 3.0, 0.0], [3.0, 3.0, 6.0f32]];
    let flat = [[1.0, 1.0, 0.0], [3.0, 1.0, 0.0], [3.0, 3.0, 0.0f32]];
    let tall = [[1.0, 1.0, 0.0], [3.0, 3.0, 0.0], [3.0, 3.0, 8.0f32]];
    let cases = [
        ("an upright non-walkable face inside", upright, false, true),
        ("the same face walkable", upright, true, false),
        ("a flat non-walkable face inside", flat, false, false),
        (
            "an upright face reaching out of the box",
            tall,
            false,
            false,
        ),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(_, corners, walkable, left)| crate::left_out(&clip, corners, *walkable) != *left)
        .map(|(name, _, _, left)| format!("{name}: left out {}", !left))
        .collect();
    if wrong.is_empty() {
        Ok("an upright non-walkable face in the box is left out; walkable, flat or reaching out, a face is kept".into())
    } else {
        Err(wrong.join("; "))
    }
}

/// The rules of the playtest of 2026-11-13 in the Sith base on Taris (K1
/// tar_m09aa), each with a case where the wall ends at the furniture's top
/// (a jump 1.2 m up passes, a walker lifted a step is stopped) and one
/// where it stays whole (both are stopped).
/// - A crate a metre high in a hole of the floor, with floor on every side,
///   under a canopy over the crate alone: the room is not indoors (the
///   reception desk). Its wall ends at the top. The same crate at the
///   floor's outer edge keeps its wall.
/// - A crate behind a strip of floor with nothing on it, its front 0.9 m
///   behind the edge (the barracks table behind floor lights and benches).
///   Its wall ends at the top. 1.4 m behind the edge, or 1.4 m high (more
///   than a plain jump reaches), it keeps its wall.
/// - A crate before a lower console that runs on 4 m with no wall or floor
///   behind it (a panel across a console along a corridor). Its wall ends
///   at the top. With nothing behind the crate, a drop, it keeps its wall.
fn furniture_rules() -> Result<String, String> {
    let stopped = |run: f32| (run - 1.0).abs() < 0.02;
    let passed = |run: f32| run > 1.59;
    let roof = ([-10.0, -10.0, 4.0], [14.0, 10.0, 4.1]);
    let canopy = ([2.1, -0.1, 4.0], [3.5, 1.3, 4.1]);
    let edge_canopy = ([0.9, -0.1, 4.0], [3.1, 1.3, 4.1]);
    // A 3 by 3 grid of 1.2 m squares from (1, -1.2), the middle one left
    // out for the hole, and the floor of `over_furniture` for the edge.
    let mut holed = Vec::new();
    for i in 0..3 {
        for j in 0..3 {
            if (i, j) != (1, 1) {
                let low = [1.0 + i as f32 * 1.2, -1.0 + j as f32 * 1.2 - 0.2];
                holed.extend(rect(low, [low[0] + 1.2, low[1] + 1.2]));
            }
        }
    }
    let edge = rect([0.0, -4.0], [4.0, 0.0]);
    let hole_crate = ([2.2, 0.0, 0.0], [3.4, 1.2, 1.0]);
    let cases: [(&str, &Floor, Vec<Corners>, f32, bool); 8] = [
        (
            "a crate in a hole under a canopy",
            &holed,
            vec![hole_crate, canopy],
            2.8,
            true,
        ),
        (
            "a crate at the floor's edge under a canopy",
            &edge,
            vec![([1.0, 0.0, 0.0], [3.0, 1.2, 1.0]), edge_canopy],
            2.0,
            false,
        ),
        (
            "a crate 0.9 m behind the edge",
            &edge,
            vec![
                ([-10.0, 0.9, 0.0], [14.0, 2.1, 1.0]),
                ([-10.0, 2.1, 0.0], [14.0, 2.2, 4.0]),
                roof,
            ],
            2.0,
            true,
        ),
        (
            "a crate 1.4 m behind the edge",
            &edge,
            vec![
                ([-10.0, 1.4, 0.0], [14.0, 2.6, 1.0]),
                ([-10.0, 2.6, 0.0], [14.0, 2.7, 4.0]),
                roof,
            ],
            2.0,
            false,
        ),
        (
            "a crate 1.4 m high 0.9 m behind the edge",
            &edge,
            vec![
                ([-10.0, 0.9, 0.0], [14.0, 2.1, 1.4]),
                ([-10.0, 2.1, 0.0], [14.0, 2.2, 4.0]),
                roof,
            ],
            2.0,
            false,
        ),
        (
            "a crate before a lower console",
            &edge,
            vec![
                ([-10.0, 0.0, 0.0], [14.0, 1.2, 1.0]),
                ([-10.0, 1.2, 0.0], [14.0, 5.5, 0.8]),
                roof,
            ],
            2.0,
            true,
        ),
        (
            "a crate before a drop",
            &edge,
            vec![([-10.0, 0.0, 0.0], [14.0, 1.2, 1.0]), roof],
            2.0,
            false,
        ),
        (
            "a crate in a hole under the sky",
            &holed,
            vec![hole_crate],
            2.8,
            false,
        ),
    ];
    let mut wrong = Vec::new();
    for (name, floor, solids, x, open) in cases {
        let [walk, jump, _] = edge_runs(floor, &solids, x);
        let right = stopped(walk) && if open { passed(jump) } else { stopped(jump) };
        if !right {
            wrong.push(format!(
                "{name}: a walk got {walk:.2} m, a jump {jump:.2} m"
            ));
        }
    }
    if wrong.is_empty() {
        Ok("a jump passes the wall at a crate in a hole under a canopy, behind a strip 0.9 m deep and before a lower console; at the floor's edge, behind a deeper strip, taller than a plain jump, before a drop and in a hole under the sky, the wall stops a walk and a jump".into())
    } else {
        Err(wrong.join("; "))
    }
}

/// Two benches 0.36 m high and 0.4 m wide stand side by side on a strip
/// of floor 1.25 m wide that is not walkable, with walkable floor on both
/// sides, under a roof (TSL 202tel on Telos, issue 442). The walls on both
/// sides of the strip end just over a step: a walker lifted a step is
/// stopped, and a jump 1.2 m up crosses the strip. The wall stays whole,
/// stopping both, when the benches stand under the sky, at the floor's
/// outer edge before a room's wall, over a drop with no floor beyond, or
/// when the strip has no benches on it.
fn low_benches() -> Result<String, String> {
    let stopped = |run: f32| (run - 1.0).abs() < 0.02;
    let passed = |run: f32| run > 1.59;
    let roof = ([-10.0, -10.0, 4.0], [14.0, 10.0, 4.1]);
    let strip = ([-10.0, 0.0, -0.1], [14.0, 1.25, 0.0]);
    let benches = [
        ([0.0, 0.1, 0.0], [4.0, 0.5, 0.36]),
        ([0.0, 0.75, 0.0], [4.0, 1.15, 0.36]),
    ];
    let wall = ([-10.0, 1.25, 0.0], [14.0, 1.35, 4.0]);
    let near = rect([0.0, -4.0], [4.0, 0.0]);
    let mut both = near.clone();
    both.extend(rect([0.0, 1.25], [4.0, 5.0]));
    let with =
        |extra: &[Corners]| -> Vec<Corners> { benches.iter().chain(extra).copied().collect() };
    let cases: [(&str, &Floor, Vec<Corners>, bool); 5] = [
        (
            "benches between two floors",
            &both,
            with(&[strip, roof]),
            true,
        ),
        ("benches under the sky", &both, with(&[strip]), false),
        (
            "benches before a room's wall",
            &near,
            with(&[strip, wall, roof]),
            false,
        ),
        ("benches over a drop", &near, with(&[roof]), false),
        ("a strip with no benches", &both, vec![strip, roof], false),
    ];
    let mut wrong = Vec::new();
    for (name, floor, solids, open) in cases {
        let [walk, jump, _] = edge_runs(floor, &solids, 2.0);
        let right = stopped(walk) && if open { passed(jump) } else { stopped(jump) };
        if !right {
            wrong.push(format!(
                "{name}: a walk got {walk:.2} m, a jump {jump:.2} m"
            ));
        }
    }
    if wrong.is_empty() {
        Ok("a jump crosses low benches between two floors; under the sky, before a wall, over a drop and on a bare strip, the wall stops a walk and a jump".into())
    } else {
        Err(wrong.join("; "))
    }
}

/// K1's Taris undercity (issue 863): the arm of the hook-shaped island
/// west of the three metal boxes, 1.7 m wide, with the north grass at 2.25 m
/// and the south grass at 1.5 m. A player runs south over it at x = 228.9,
/// from y = 187.5 to y = 183.5. Lifted a step he is stopped by the north
/// wall. At the height of a jump over the north grass he passes both walls.
/// At the height of a Force jump he is stopped, because the wall goes on
/// above the room a jump takes.
fn island_arm(probes: &mut Probes, level: &collision::Level, player: &Extents) {
    let run = |soles: f32| {
        let z = soles - player.mins[2];
        level.trace(
            [228.9, 187.5, z],
            [228.9, 183.5, z],
            player,
            Contents::PLAYER_SOLID,
        )
    };
    let north = 2.25;
    let step = collision::player::STEP_HEIGHT * collision::UNIT;
    let walk = run(north + step);
    let jump = run(north + 0.75);
    let flight = run(north + 3.7);
    probes.check(
        "island arm in tar_m04aa",
        "a player lifted a step is stopped at the north wall of the island's arm. A player at the height of a jump over the north grass crosses the arm. A player at a Force jump's height is stopped.",
        Some(jump),
        walk.fraction < 0.6 && jump.fraction >= 1.0 && flight.fraction < 0.6,
    );
}

/// The walls round an island (issue 863): non-walkable faces with walkable
/// floor all round them, in the open. In Taris's undercity (K1 tar_m04aa) a
/// low bump of grass-coloured rock stood in the middle of the grass, and
/// the walls round it rose to the sky, so no jump crossed it. The 1.2 m
/// wide hole of a 3 by 3 grid of floor holds the island, with its solid a
/// given height over the floor. A walker lifted a step is stopped, a jump
/// 1.2 m up passes a bump 0.1 m high, and a Force jump 3.7 m up is stopped
/// (the wall goes on above the room a jump takes). The walls stay whole for
/// a bump 1.6 m high (more than a plain jump reaches), for a bump on a
/// strip of non-walkable floor at the floor's edge with no floor beyond it,
/// and for a hole with no walkmesh face in it (a pit).
fn island_jump() -> Result<String, String> {
    let stopped = |run: f32| (run - 1.0).abs() < 0.02;
    let passed = |run: f32| run > 1.59;
    let mut grid = Vec::new();
    for i in 0..3 {
        for j in 0..3 {
            if (i, j) != (1, 1) {
                let low = [1.0 + i as f32 * 1.2, -1.0 + j as f32 * 1.2 - 0.2];
                grid.extend(rect(low, [low[0] + 1.2, low[1] + 1.2]));
            }
        }
    }
    let hole = |material: u32| -> Vec<([[f32; 3]; 3], u32)> {
        rect([2.2, 0.0], [3.4, 1.2])
            .into_iter()
            .map(|(corners, _)| (corners, material))
            .collect()
    };
    let bump = |height: f32| ([2.2, 0.0, -0.1], [3.4, 1.2, height]);
    let edge = rect([0.0, -4.0], [4.0, 0.0]);
    let strip: Vec<([[f32; 3]; 3], u32)> = rect([0.0, 0.0], [4.0, 1.2])
        .into_iter()
        .map(|(corners, _)| (corners, 0))
        .collect();
    type Case<'a> = (
        &'a str,
        &'a Floor,
        Vec<([[f32; 3]; 3], u32)>,
        Vec<Corners>,
        bool,
    );
    let cases: [Case; 4] = [
        ("a low island", &grid, hole(0), vec![bump(0.1)], true),
        ("a high island", &grid, hole(0), vec![bump(1.6)], false),
        (
            "a strip at the floor's edge",
            &edge,
            strip,
            vec![([0.0, 0.0, -0.1], [4.0, 1.2, 0.3])],
            false,
        ),
        ("a pit", &grid, Vec::new(), vec![], false),
    ];
    let mut wrong = Vec::new();
    for (name, floor, nonwalk, solids, open) in cases {
        let [walk, jump, flight] = runs_over(floor, &nonwalk, &solids, 2.8);
        let right =
            stopped(walk) && stopped(flight) && (passed(jump) == open) && (open || stopped(jump));
        if !right {
            wrong.push(format!(
                "{name}: a walk got {walk:.2} m, a jump {jump:.2} m, a Force jump {flight:.2} m"
            ));
        }
    }
    if wrong.is_empty() {
        Ok("a jump crosses a low island in the open, and a walk and a Force jump are stopped. A high island, a strip at the floor's edge and a pit keep their whole wall.".into())
    } else {
        Err(wrong.join("; "))
    }
}

/// What keeps an island's wall whole (issue 863), in the setting of
/// [`island_jump`]: the hole holds non-walkable floor, and each case adds
/// solid to it. A drawn shape (contents `SHAPE`) 1.6 m high on the island, a
/// hollow pillar 2.5 m high (its faces are thin shells, with air
/// inside). In those two cases the wall stays whole, and no island is
/// lowered. A low bump drawn as a shape, the third case, lowers its island.
/// A roof 4 m over a low bump is no island ([`crate::edges::island_top`]).
fn island_refusals() -> Result<String, String> {
    use collision::Tag;
    let mut grid = Vec::new();
    for i in 0..3 {
        for j in 0..3 {
            if (i, j) != (1, 1) {
                let low = [1.0 + i as f32 * 1.2, -1.0 + j as f32 * 1.2 - 0.2];
                grid.extend(rect(low, [low[0] + 1.2, low[1] + 1.2]));
            }
        }
    }
    let hole: Vec<([[f32; 3]; 3], u32)> = rect([2.2, 0.0], [3.4, 1.2])
        .into_iter()
        .map(|(corners, _)| (corners, 0))
        .collect();
    type Fill = fn(&mut collision::LevelBuilder);
    let cases: [(&str, Fill, bool); 3] = [
        (
            "a drawn shape 1.6 m high",
            |rooms| {
                rooms.aabb(
                    [2.2, 0.0, -0.1],
                    [3.4, 1.2, 1.6],
                    Tag::level(Contents::SHAPE | Contents::NONWALK, 0),
                );
            },
            false,
        ),
        (
            "a hollow pillar 2.5 m high",
            |rooms| {
                for (corners, _) in cuboid([2.55, 0.55, -0.1], [3.15, 1.15, 2.5]) {
                    rooms.triangle(corners, Tag::level(Contents::SOLID, 0));
                }
            },
            false,
        ),
        (
            "a low bump drawn as a shape",
            |rooms| {
                rooms.aabb(
                    [2.2, 0.0, -0.1],
                    [3.4, 1.2, 0.1],
                    Tag::level(Contents::SHAPE | Contents::NONWALK, 0),
                );
            },
            true,
        ),
    ];
    let mut wrong = Vec::new();
    for (name, fill, open) in cases {
        let (runs, lowered) = runs_over_with(&grid, &hole, 2.8, fill);
        let [walk, jump, flight] = runs;
        let right = (jump > 1.59) == open && (lowered == 1) == open && walk < 1.02 && flight < 1.02;
        if !right {
            wrong.push(format!(
                "{name}: a walk got {walk:.2} m, a jump {jump:.2} m, a Force jump {flight:.2} m, {lowered} islands lowered"
            ));
        }
    }
    // A roof 4 m over a low bump, read by `island_top` alone: the indoor
    // rule for furniture lowers the wall under a roof whatever the island
    // rule says, so the walls do not show it.
    let island_top = |roof: bool| {
        use collision::LevelBuilder;
        let mut walkmesh = LevelBuilder::new();
        let mut solid = LevelBuilder::new();
        for (corners, material) in &hole {
            let tag = Tag::level(Contents::SOLID, *material as u16);
            walkmesh.triangle(*corners, tag);
            solid.triangle(*corners, tag);
        }
        solid.aabb(
            [2.2, 0.0, -0.1],
            [3.4, 1.2, 0.1],
            Tag::level(Contents::SOLID, 0),
        );
        if roof {
            solid.aabb(
                [2.2, 0.0, 4.0],
                [3.4, 1.2, 4.1],
                Tag::level(Contents::SOLID, 0),
            );
        }
        let ring = [
            [2.2, 0.0, 0.0],
            [3.4, 0.0, 0.0],
            [3.4, 1.2, 0.0],
            [2.2, 1.2, 0.0],
        ];
        crate::edges::island_top(&solid.build(), &walkmesh.build(), &test_surfaces(), &ring)
    };
    if island_top(false).is_none() || island_top(true).is_some() {
        wrong.push(format!(
            "a roof 4 m over a low bump: the island's top is {:?} without the roof and {:?} with it",
            island_top(false),
            island_top(true)
        ));
    }
    if wrong.is_empty() {
        Ok("a drawn shape and a hollow pillar taller than a jump keep the wall whole and lower no island, and a roof over the island refuses it. A low bump drawn as a shape lowers it.".into())
    } else {
        Err(wrong.join("; "))
    }
}

/// An edge wall ends at the top of furniture standing in it indoors (the
/// Sith base's table and crates on Taris, K1 tar_m09aa, which no jump
/// reached: the walls in front of them rose to the sky). Behind an edge, a
/// crate a metre high under a roof: a walker lifted a step is stopped at
/// the wall, a jump 1.2 m up passes over it onto the crate, a Force jump
/// 3.7 m up is stopped (the wall goes on above the room a jump takes, and
/// a flight over the crate and the room's wall behind it left the level),
/// and beside the crate the plain jump is stopped. The wall stays whole
/// where the crate stands under the sky or before open ground (out of
/// doors it may be a way out of the level), is lower than a step (a walker
/// would step onto it), is a rail short of the wall's line, or is a
/// parapet with a drop behind it; and it is as tall as a block taller than
/// the jump.
fn furniture_tops() -> Result<String, String> {
    // The wall's near face is the player's half width behind the edge, so
    // a box stopped by it has its middle at the edge, a metre along a run.
    let stopped = |run: f32| (run - 1.0).abs() < 0.02;
    let passed = |run: f32| run > 1.59;
    let crate_ = ([1.0, 0.0, 0.0], [3.0, 1.2, 1.0f32]);
    let mut wrong = Vec::new();
    let [walk, jump, flight, beside] = over_furniture(crate_, true, true);
    if !(stopped(walk) && passed(jump) && stopped(flight) && stopped(beside)) {
        wrong.push(format!(
            "a crate under a roof: a walk got {walk:.2} m, a jump {jump:.2} m, a Force jump {flight:.2} m, a jump beside it {beside:.2} m"
        ));
    }
    let whole: [(&str, Corners, bool, bool); 6] = [
        ("a crate under the sky", crate_, false, true),
        ("a crate before open ground", crate_, true, false),
        (
            "a slab lower than a step",
            ([1.0, 0.0, 0.0], [3.0, 1.2, 0.3]),
            true,
            true,
        ),
        (
            "a block taller than the jump",
            ([1.0, 0.0, 0.0], [3.0, 1.2, 1.6]),
            true,
            true,
        ),
        ("a rail", ([1.0, 0.0, 0.0], [3.0, 0.1, 1.0]), true, true),
        (
            "a parapet with a drop behind",
            ([1.0, 0.3, 0.0], [3.0, 0.6, 1.0]),
            true,
            true,
        ),
    ];
    for (name, furniture, roofed, walled) in whole {
        let [walk, jump, ..] = over_furniture(furniture, roofed, walled);
        if !(stopped(walk) && stopped(jump)) {
            wrong.push(format!(
                "{name}: a walk got {walk:.2} m, a jump {jump:.2} m"
            ));
        }
    }
    // A thin rail over a shallow 0.8 m channel with a wall behind it (like the
    // Taris sewer catwalk railings): the rail drops more than a step behind its
    // top with no walkable floor straight behind, so the edge wall stays whole.
    let rail_solids = [
        ([1.0, 0.32, 0.0], [3.0, 0.53, 1.0f32]),
        ([-10.0, 0.0, -0.8], [10.0, 2.0, -0.7]),
        ([-10.0, 1.2, -0.8], [10.0, 1.3, 4.0]),
        ([-10.0, -10.0, 4.0], [10.0, 10.0, 4.1]),
    ];
    let rail_floor = rect([0.0, -4.0], [4.0, 0.0]);
    let [rail_walk, rail_jump, ..] = edge_runs(&rail_floor, &rail_solids, 2.0);
    if !(stopped(rail_walk) && stopped(rail_jump)) {
        wrong.push(format!(
            "thin rail over shallow channel: a walk got {rail_walk:.2} m, a jump {rail_jump:.2} m"
        ));
    }
    // A thin half-wall with walkable floor straight behind it (e.g. a jumpable
    // cantina counter): walkable floor lies straight behind, so a jump passes.
    let mut half_wall_floor = rect([0.0, -4.0], [4.0, 0.0]);
    half_wall_floor.extend(rect([0.0, 0.85], [4.0, 3.0]));
    let half_wall_solids = [
        ([1.0, 0.32, 0.0], [3.0, 0.53, 1.0f32]),
        ([-10.0, 0.0, -0.1], [10.0, 3.0, 0.0]),
        ([-10.0, -10.0, 4.0], [10.0, 10.0, 4.1]),
    ];
    let [hw_walk, hw_jump, hw_flight] = edge_runs(&half_wall_floor, &half_wall_solids, 2.0);
    if !(stopped(hw_walk) && passed(hw_jump) && stopped(hw_flight)) {
        wrong.push(format!(
            "thin half-wall before floor: a walk got {hw_walk:.2} m, a jump {hw_jump:.2} m, a Force jump {hw_flight:.2} m"
        ));
    }
    // A thin rail with walkable floor straight behind it but an open drop to
    // one side must still keep its edge wall whole (never loosening the side
    // checks).
    let mut ledge_floor = rect([0.0, -4.0], [4.0, 0.0]);
    ledge_floor.extend(rect([1.8, 0.85], [4.0, 3.0]));
    let ledge_solids = [
        ([1.0, 0.32, 0.0], [3.0, 0.53, 1.0f32]),
        ([1.8, 0.0, -0.1], [4.0, 3.0, 0.0]),
        ([-10.0, -10.0, 4.0], [10.0, 10.0, 4.1]),
    ];
    let [ledge_walk, ledge_jump, ..] = edge_runs(&ledge_floor, &ledge_solids, 2.0);
    if !(stopped(ledge_walk) && stopped(ledge_jump)) {
        wrong.push(format!(
            "thin rail before floor with open side drop: a walk got {ledge_walk:.2} m, a jump {ledge_jump:.2} m"
        ));
    }
    if wrong.is_empty() {
        Ok(
            "a jump passes the wall in a crate under a roof; a walk and a Force jump do not; under the sky, before open ground, lower than a step, taller than the jump, a rail or a parapet, the wall stops a walk and a jump"
                .into(),
        )
    } else {
        Err(wrong.join("; "))
    }
}

/// A corner's end set back by the tangent of half its turn, from straight
/// on to straight back (a sliver face's corners in a line): 0 for none, 1
/// for a right angle and on, straight back too, never under 0 nor over 1.
/// Straight back gave -2.3e7 in f32, a wall's end 9,860 km off across K1's
/// Korriban academy.
fn turn_back() -> Result<String, String> {
    let into = [1.0f32, 0.0];
    let turns: Vec<(f32, f32)> = [0.0f32, 45.0, 90.0, 135.0, 179.9, 180.0]
        .into_iter()
        .map(|degrees| {
            let r = degrees.to_radians();
            (degrees, crate::edges::half_turn(into, [r.cos(), r.sin()]))
        })
        .collect();
    let detail = turns
        .iter()
        .map(|(degrees, t)| format!("{degrees}: {t:.3}"))
        .collect::<Vec<_>>()
        .join(", ");
    let right = |degrees: f32, t: f32| {
        (0.0..=1.0).contains(&t) && (degrees < 90.0 || (t - 1.0).abs() < 1e-3)
    };
    if turns[0].1.abs() < 1e-6 && turns.iter().all(|&(d, t)| right(d, t)) {
        Ok(detail)
    } else {
        Err(detail)
    }
}

/// A floor whose open edge turns 45 degrees out round a corner (TSL
/// 710kor's path at 200.9, 138.6): a player walks along the second edge
/// past the corner, the first edge's wall ending where the two walls meet.
/// Run on by a flat half width, it reached into the floor there and walks
/// stuck on it.
fn wide_turn() -> Result<String, String> {
    let [a, b, c] = [[4.0, 0.0, 0.0], [0.0, 0.0, 0.0], [-3.0, 3.0, 0.0f32]];
    let [f, d] = [[-3.0, -4.0, 0.0], [4.0, -4.0, 0.0f32]];
    let walkable = vec![([a, b, d], 1), ([b, f, d], 1), ([b, c, f], 1)];
    let level = walls_of(&walkable);
    let box_ = player();
    let z = -box_.mins[2] + 0.05;
    // Along B to C, 0.2 m in from it (the square box's corner reaches out
    // to the wall there, its sides then clear of it).
    let along = [
        -std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ];
    let inward = [0.2 * along[0], -0.2 * along[1]];
    let start = [0.3 * along[0] + inward[0], 0.3 * along[1] + inward[1], z];
    let end = [start[0] + 1.5 * along[0], start[1] + 1.5 * along[1], z];
    let run = level.trace(start, end, &box_, Contents::PLAYER_SOLID);
    let detail = format!(
        "a walk along the turned edge from its corner gets {:.2} of 1.5 m (start solid {})",
        run.fraction * 1.5,
        run.start_solid
    );
    if run.fraction >= 1.0 && !run.start_solid {
        Ok(detail)
    } else {
        Err(detail)
    }
}

/// A floor whose open edge bends a little at a corner (heading down 9
/// degrees, a 0.11 m edge, then straight on: TSL 601dan's outline at
/// 252.7, 124.7): the walls of the edges meet, so a player run at the
/// corner from the floor is stopped by one. Read as corners the floor
/// wraps round, the walls had stopped half a box short of them and left a
/// gap a player walked through.
fn slight_bend() -> Result<String, String> {
    // The outline's open side is +Y: A to B heads down, B to B' and B' to
    // C go on.
    let [a, b, b2, c] = [
        [1.38, 4.88, 0.0],
        [2.69, 4.68, 0.0],
        [2.8, 4.67, 0.0],
        [23.31, 4.63, 0.0],
    ];
    let [d, e] = [[23.31, 0.0, 0.0], [1.38, 0.0, 0.0f32]];
    let walkable = vec![
        ([a, b, e], 1),
        ([b, b2, e], 1),
        ([b2, d, e], 1),
        ([b2, c, d], 1),
    ];
    let level = walls_of(&walkable);
    let box_ = player();
    let z = -box_.mins[2] + 0.05;
    // Runs north from the floor across the bend, a few centimetres apart.
    let mut through = Vec::new();
    for k in 0..=40 {
        let x = 2.0 + k as f32 * 0.04;
        let run = level.trace([x, 3.0, z], [x, 8.0, z], &box_, Contents::PLAYER_SOLID);
        if run.fraction >= 1.0 || run.end[1] > 4.9 {
            through.push(format!("x {x:.2} to y {:.2}", run.end[1]));
        }
    }
    if through.is_empty() {
        Ok("41 runs north over the bend each stop at a wall by the edge".into())
    } else {
        Err(format!("runs got past the edge: {}", through.join(", ")))
    }
}

/// Made-up placeable footprints flat on the floor (`footprints`): a 2 m
/// square, a 4 m spike a metre wide at its base (a swoop bike's nose) and
/// a 0.3 m square (a jar's). A player's box run at each from every side
/// stops, its centre at the outline as KOTOR's point would be, within a
/// few centimetres; at the spike's side, where it is narrower than a box,
/// up to a fifth of a metre out (its walls set back cross there); at the
/// small square, a box out from its middle. A body walked along a 0.15 m
/// arm a hand clear of it passes (its walls set back would stand out
/// beside it: Manaan's broken droid boxed the player into the pocket
/// between two).
fn footprint_walls() -> Result<String, String> {
    use collision::{LevelBuilder, Tag};
    let square = |x: f32, y: f32, half: f32| {
        let [a, b, c, d] = [
            [x - half, y - half],
            [x + half, y - half],
            [x + half, y + half],
            [x - half, y + half],
        ]
        .map(|[x, y]| [x, y, 0.0f32]);
        vec![[a, b, c], [a, c, d]]
    };
    let spike = vec![[[10.0, -0.5, 0.0], [14.0, 0.0, 0.0], [10.0, 0.5, 0.0f32]]];
    let floor = LevelBuilder::new().build();
    let options = crate::EdgeWalls { height: 10.0 };
    let mut level = LevelBuilder::new();
    // A 1.5 m arm 0.15 m wide (a broken droid's).
    let arm = {
        let [a, b, c, d] = [[20.0, -0.075], [21.5, -0.075], [21.5, 0.075], [20.0, 0.075]]
            .map(|[x, y]| [x, y, 0.0f32]);
        vec![[a, b, c], [a, c, d]]
    };
    for faces in [square(0.0, 0.0, 1.0), spike, square(-10.0, 0.0, 0.15), arm] {
        for wall in crate::footprints::walls(&faces, &floor, &test_surfaces(), &options) {
            wall.add_to(&mut level, Tag::level(Contents::WALK_CLIP, 0));
        }
    }
    let level = level.build();
    let box_ = player();
    let z = -box_.mins[2] + 0.05;
    // Each run: from, to, and where along it the centre should stop, with
    // how far short of that it may.
    let runs: [([f32; 2], [f32; 2], f32, f32); 7] = [
        ([-3.0, 0.3], [3.0, 0.3], -1.0, 0.06),
        ([0.4, 3.0], [0.4, -3.0], 1.0, 0.06),
        ([3.0, -0.7], [-3.0, -0.7], 1.0, 0.06),
        ([-0.9, -3.0], [-0.9, 3.0], -1.0, 0.06),
        ([17.0, 0.0], [11.0, 0.0], 14.0, 0.06),
        ([12.0, 3.0], [12.0, -3.0], 0.25, 0.2),
        ([-13.0, 0.0], [-7.0, 0.0], -10.15, 0.45),
    ];
    let mut wrong = Vec::new();
    // Along the arm, a hand clear of it: no wall stands out beside it.
    let beside = 0.075 + box_.maxs[1] + 0.07;
    let along = level.trace(
        [19.0, beside, z],
        [22.5, beside, z],
        &box_,
        Contents::PLAYER_SOLID,
    );
    if along.fraction < 1.0 || along.start_solid {
        wrong.push(format!(
            "along the arm {beside:.2} m out stopped at {:.2}",
            along.end[0]
        ));
    }
    for (from, to, stop, slack) in runs {
        let run = level.trace(
            [from[0], from[1], z],
            [to[0], to[1], z],
            &box_,
            Contents::PLAYER_SOLID,
        );
        let axis = usize::from(from[0] == to[0]);
        let ahead = (to[axis] - from[axis]).signum();
        let short = (stop - run.end[axis]) * ahead;
        if run.start_solid || run.fraction >= 1.0 || !(-0.01..=slack).contains(&short) {
            wrong.push(format!(
                "{from:?} to {to:?} stopped {short:.2} m short of {stop}"
            ));
        }
    }
    if wrong.is_empty() {
        Ok("7 runs at three footprints each stop with the centre at the outline; a walk beside an arm passes".into())
    } else {
        Err(wrong.join("; "))
    }
}

/// The navigation mesh over a placeable's footprint
/// (`footprints::cut`, `collision::nav::NavMesh::mark`): a 2 m by 5 m
/// footprint standing on part of a 12 m street's floor face. The street is
/// not shut (Taris's lower city, where a junked swoop's walls had shut the
/// street: its face carried the placeable), and a route across it goes
/// round the footprint, never over it (Manaan's Sith base, where a route
/// ran straight over a broken droid's footprint into its walls).
fn footprint_nav_marks() -> Result<String, String> {
    use collision::{LevelBuilder, Tag};
    let square = |x0: f32, y0: f32, x1: f32, y1: f32| {
        let [a, b, c, d] = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| [x, y, 0.0f32]);
        vec![[a, b, c], [a, c, d]]
    };
    let street = square(0.0, 0.0, 12.0, 12.0);
    let print = square(5.0, 3.0, 7.0, 8.0);
    let mut floor = LevelBuilder::new();
    let mut level = LevelBuilder::new();
    for corners in &street {
        floor.triangle(*corners, Tag::level(Contents::SOLID, 1));
        level.triangle(*corners, Tag::level(Contents::SOLID, 1));
    }
    let floor = floor.build();
    let tag = |contents| Tag {
        contents,
        surface: collision::Surface {
            material: 0,
            ..Default::default()
        },
        entity: Some(1),
        states: 1,
    };
    for corners in &print {
        level.triangle(*corners, tag(Contents::SOLID | Contents::NONWALK));
    }
    let options = crate::EdgeWalls { height: 10.0 };
    for wall in crate::footprints::walls(&print, &floor, &test_surfaces(), &options) {
        wall.add_to(&mut level, tag(Contents::WALK_CLIP));
    }
    let level = level.build();
    let faces = crate::footprints::cut(&street, &print);
    let mut nav = collision::nav::NavMesh::build(&faces, 0.5);
    nav.mark(&level);
    let shut = nav
        .faces
        .iter()
        .filter(|face| face.entity.is_some())
        .count();
    let route = nav.route_round(
        [6.0, 1.0, 0.0],
        [6.0, 11.0, 0.0],
        false,
        &|_| false,
        &|_| false,
    );
    let Some(route) = route else {
        return Err(format!(
            "{} faces, {shut} under the footprint: no way across the street",
            faces.len()
        ));
    };
    // Each leg sampled every 5 cm: none inside the footprint.
    let mut points = vec![[6.0, 1.0, 0.0f32]];
    points.extend(&route);
    let over = points.windows(2).any(|leg| {
        (0..=200).any(|k| {
            let t = k as f32 / 200.0;
            let p: [f32; 2] = std::array::from_fn(|i| leg[0][i] + (leg[1][i] - leg[0][i]) * t);
            p[0] > 5.01 && p[0] < 6.99 && p[1] > 3.01 && p[1] < 7.99
        })
    });
    let detail = format!(
        "{} faces, {shut} under the footprint; the way across by {} corners",
        faces.len(),
        route.len()
    );
    if shut > 0 && !over {
        Ok(detail)
    } else {
        Err(format!("{detail} crosses the footprint"))
    }
}

/// The navigation mesh over a sliver (`collision::nav::NavMesh::mark`): a
/// west room (x 0 to 4 m) and an east one (x 4 to 8 m, y 4 to 8 m, a rock
/// wall below it) whose floors meet only through a face 3 mm wide between
/// them, running along the wall's face, as TSL's Peragus mining tunnels
/// join the hallway past the damaged droid to the cave. The column the
/// furniture check looks over each point of the sliver with meets the wall
/// along its edge; the sliver is still open, so a way leads from one room
/// to the other.
fn sliver_nav_open() -> Result<String, String> {
    use collision::{LevelBuilder, Tag};
    let at = |x: f32, y: f32| [x, y, 0.0f32];
    let (p, q, r) = (at(4.0, 0.0), at(4.0, 8.0), at(4.003, 4.0));
    let faces = vec![
        // The west room, its east edge the sliver's long one.
        [at(0.0, 0.0), p, q],
        [at(0.0, 0.0), q, at(0.0, 8.0)],
        // The sliver.
        [p, r, q],
        // The east room, its west edge the sliver's upper short one.
        [r, at(8.0, 4.0), at(8.0, 8.0)],
        [r, at(8.0, 8.0), q],
    ];
    let mut level = LevelBuilder::new();
    for corners in &faces {
        level.triangle(*corners, Tag::level(Contents::SOLID, 1));
    }
    // The rock beside the sliver's lower short edge.
    level.aabb(
        [4.0, 0.0, 0.0],
        [8.0, 4.0, 4.0],
        Tag::level(Contents::SOLID, 0),
    );
    let level = level.build();
    let mut nav = collision::nav::NavMesh::build(&faces, 0.5);
    nav.mark(&level);
    let covered = nav.faces.iter().filter(|face| face.covered).count();
    let route = nav.route([1.0, 4.0, 0.0], [6.0, 6.5, 0.0], false, &|_| false);
    let detail = format!("{} faces, {covered} covered", nav.faces.len());
    match route {
        Some(route) if covered == 0 => Ok(format!(
            "{detail}; the way from room to room by {} corners",
            route.len()
        )),
        _ => Err(format!("{detail}: no way from room to room")),
    }
}

/// The navigation mesh over a wide face with furniture on part of it
/// (`collision::nav::NavMesh::mark`): one floor triangle 12 m across, the
/// only way between a face south of it and one east of it, a table a metre
/// high over its middle (5 m by 5 m, a third of its area) under all four of
/// the points a face's furniture check looks at. Looked over across its
/// area, it is not covered, and a way leads round the table, as Nar
/// Shaddaa's swoop gallery (301NAR), one 15 m face from east to west with
/// the bar's pazaak table on it, leads to C9-T9's cage.
fn wide_face_nav_open() -> Result<String, String> {
    use collision::{LevelBuilder, Tag};
    let at = |x: f32, y: f32| [x, y, 0.0f32];
    let (a, b, c) = (at(0.0, 0.0), at(12.0, 0.0), at(6.0, 12.0));
    let faces = vec![[a, b, c], [a, at(6.0, -3.0), b], [b, at(12.0, 12.0), c]];
    let mut level = LevelBuilder::new();
    for corners in &faces {
        level.triangle(*corners, Tag::level(Contents::SOLID, 1));
    }
    level.aabb(
        [3.5, 2.0, 0.0],
        [8.5, 7.0, 1.0],
        Tag::level(Contents::SOLID, 0),
    );
    let level = level.build();
    let mut nav = collision::nav::NavMesh::build(&faces, 0.5);
    nav.mark(&level);
    let covered = nav.faces.iter().filter(|face| face.covered).count();
    let route = nav.route([6.0, -1.5, 0.0], [10.5, 8.0, 0.0], false, &|_| false);
    let detail = format!("{} faces, {covered} covered", nav.faces.len());
    match route {
        Some(route) if covered == 0 => Ok(format!(
            "{detail}; the way round the table by {} corners",
            route.len()
        )),
        _ => Err(format!("{detail}: no way past the table")),
    }
}

/// The navigation mesh over a swoop track's floor (`NavMesh::mark`): one
/// open floor triangle 8 km along, and one beside it under a solid block a
/// metre high. TSL's Telos race (211TEL) has ten floor faces 2 km along,
/// and K1's Manaan race (MANM26MG) has one of 4.6 km. The mark finishes
/// within a second, the open face is not covered, and the one under the
/// block is. Looked over with points half a metre apart, each 2 km face
/// was some 16 million looks, and the race's module never finished loading.
fn track_face_nav_marked() -> Result<String, String> {
    use collision::{LevelBuilder, Tag};
    const LENGTH: f32 = 8000.0;
    let at = |x: f32, y: f32| [x, y, 0.0f32];
    let open = [at(0.0, 0.0), at(LENGTH, 0.0), at(0.0, 20.0)];
    let under = [at(0.0, 30.0), at(LENGTH, 30.0), at(0.0, 50.0)];
    let faces = vec![open, under];
    let mut level = LevelBuilder::new();
    for corners in &faces {
        level.triangle(*corners, Tag::level(Contents::SOLID, 1));
    }
    level.aabb(
        [-1.0, 29.0, 0.0],
        [LENGTH + 1.0, 51.0, 1.0],
        Tag::level(Contents::SOLID, 0),
    );
    let level = level.build();
    let mut nav = collision::nav::NavMesh::build(&faces, 0.5);
    let started = std::time::Instant::now();
    nav.mark(&level);
    let seconds = started.elapsed().as_secs_f64();
    let covered: Vec<bool> = nav.faces.iter().map(|face| face.covered).collect();
    let detail = format!("marked in {seconds:.3} s, covered {covered:?}");
    if seconds < 1.0 && covered == [false, true] {
        Ok(detail)
    } else {
        Err(detail)
    }
}

/// The navigation mesh of a turret area's floor (`NavMesh`'s grid of
/// faces): the two faces 3.9 km across that make the walkmesh of K1's
/// turret area after Taris (M12AB). The mesh bakes and is marked within a
/// second, and it takes less than a megabyte in memory and in the store.
/// It reads back as it was, and a look at a point over each face finds
/// that face. In one grid of 2 m cells, the two faces filled 3.9 million
/// cells. On an 8-core Colab VM (2026-12-21), the mesh then took 0.83 s to
/// bake, planning the area used about 490 MB more memory, and the grid
/// took 78 MB in the area's stored bake, or 20 MB after compression.
fn turret_face_nav_grid() -> Result<String, String> {
    let at = |x: f32, y: f32| [x, y, -0.7f32];
    let (west, south, east, north) = (-1572.3, -1959.2, 2364.7, 1977.8);
    // Over the diagonal from the south-west corner to the north-east one
    // lies the first face, under it the second.
    wide_floor_nav(
        &[
            [at(west, north), at(west, south), at(east, north)],
            [at(east, south), at(east, north), at(west, south)],
        ],
        &[
            ([-1000.0, 1000.0], Some(0)),
            ([-1570.0, 1975.0], Some(0)),
            ([2000.0, -1500.0], Some(1)),
            ([2364.0, -1959.0], Some(1)),
            ([0.0, -390.0], Some(1)),
            ([2400.0, 0.0], None),
        ],
    )
}

/// The navigation mesh of a floor whose four outer edges run diagonally,
/// each 5.5 km long: a square 7.8 km across turned by 45 degrees, made of
/// two faces. As `turret_face_nav_grid`, it bakes and is marked within a
/// second, takes less than a megabyte, reads back as it was, and finds the
/// face under points. The grids of edges that the bake steps portals off
/// and measures clearance with once kept each edge in every cell of its
/// box: 3.8 million cells an edge, filled nine times in one bake.
fn diagonal_edge_nav() -> Result<String, String> {
    let at = |x: f32, y: f32| [x, y, 0.0f32];
    let far = 3900.0;
    wide_floor_nav(
        &[
            [at(-far, 0.0), at(0.0, -far), at(far, 0.0)],
            [at(far, 0.0), at(0.0, far), at(-far, 0.0)],
        ],
        &[
            ([0.0, -100.0], Some(0)),
            ([1900.0, -1900.0], Some(0)),
            ([0.0, 3800.0], Some(1)),
            ([-1900.0, 1900.0], Some(1)),
            ([1960.0, 1960.0], None),
        ],
    )
}

/// A navigation mesh of `faces` (a floor kilometres wide) baked, marked
/// over the faces as solid ground and measured, as an area's bake does:
/// within a second, in less than a megabyte in memory and in the store,
/// read back as it was, and each of `looks` (a point and the face over it)
/// found. The same bytes marked as the format before (6) are refused, so
/// a mesh stored before is built again.
fn wide_floor_nav(
    faces: &[[[f32; 3]; 3]],
    looks: &[([f32; 2], Option<u32>)],
) -> Result<String, String> {
    use collision::{LevelBuilder, Tag};
    let mut level = LevelBuilder::new();
    for corners in faces {
        level.triangle(*corners, Tag::level(Contents::SOLID, 1));
    }
    let level = level.build();
    let started = Instant::now();
    let mut nav = collision::nav::NavMesh::build(faces, 0.5);
    nav.mark(&level);
    nav.compute_clearance(&|_| false);
    let seconds = started.elapsed().as_secs_f64();
    let memory = nav.memory_bytes();
    let bytes = nav.encode();
    let same = collision::nav::NavMesh::decode(&bytes).is_ok_and(|read| read == nav);
    let mut older = bytes.clone();
    older[4..8].copy_from_slice(&6u32.to_le_bytes());
    let same = same && collision::nav::NavMesh::decode(&older).is_err();
    let height = faces[0][0][2];
    let wrong: Vec<String> = looks
        .iter()
        .filter_map(|&([x, y], face)| {
            let found = nav.locate([x, y, height], 0.5, 0.5);
            (found != face).then(|| format!("({x}, {y}) found {found:?}"))
        })
        .collect();
    let detail = format!(
        "baked in {seconds:.3} s, {:.1} KB in memory, {:.1} KB stored, read back the same and format 6 refused: {same}",
        memory as f64 / 1024.0,
        bytes.len() as f64 / 1024.0
    );
    if seconds < 1.0 && memory < 1 << 20 && bytes.len() < 1 << 20 && same && wrong.is_empty() {
        Ok(detail)
    } else {
        Err(format!("{detail}; wrong looks {wrong:?}"))
    }
}

/// The floor of TSL's Peragus hangar bay start room (106PER) before the
/// lower door, as the bake makes it: a fan of long faces between two
/// blocks' corners, the portals' ends stepped off the walls as the bake
/// steps them. A walk from a spot on the portal between the two corners,
/// past its stepped gate and two metres and more from either corner, goes
/// straight to the doorway: stepped off along the corners' bisectors, the
/// ends lay behind the walker, and the funnel sent it back round one and
/// then the other, (4.07, 71.91), (4.08, 71.30), (-3.11, 68.33), and the
/// walk turned back and forth between the two ways.
fn nav_past_gate_between_corners() -> Result<String, String> {
    let faces: Vec<[[f32; 3]; 3]> = vec![
        [
            [-2.250001, 65.36038, 9.344971],
            [-2.254681, 64.38335, 9.34506],
            [2.254674, 64.38335, 9.34506],
        ],
        [
            [-3.622631, 67.79607, 9.344871],
            [-3.584011, 65.34815, 9.34496],
            [-2.250001, 65.36038, 9.344971],
        ],
        [
            [2.251145, 65.374664, 9.344971],
            [4.724559, 66.06493, 9.34496],
            [4.599969, 71.394905, 9.344871],
        ],
        [
            [4.599969, 71.394905, 9.344871],
            [-3.622631, 67.79607, 9.344871],
            [2.251145, 65.374664, 9.344971],
        ],
        [
            [2.251145, 65.374664, 9.344971],
            [-3.622631, 67.79607, 9.344871],
            [-2.250001, 65.36038, 9.344971],
        ],
        [
            [-2.250001, 65.36038, 9.344971],
            [2.254674, 64.38335, 9.34506],
            [2.251145, 65.374664, 9.344971],
        ],
        [
            [-4.301151, 69.52805, 9.346041],
            [-4.713741, 67.77001, 9.34463],
            [4.599969, 71.394905, 9.344871],
        ],
        [
            [-4.713741, 67.77001, 9.34463],
            [-4.301151, 69.52805, 9.346041],
            [-4.717761, 68.55516, 9.34576],
        ],
        [
            [-3.622631, 67.79607, 9.344871],
            [4.599969, 71.394905, 9.344871],
            [-4.713741, 67.77001, 9.34463],
        ],
        [
            [-4.8982615, 71.29964, 9.349582],
            [4.149571, 71.300446, 9.34493],
            [4.599969, 71.394905, 9.344871],
        ],
        [
            [-4.898169, 70.207726, 9.347589],
            [-4.301151, 69.52805, 9.346041],
            [4.149571, 71.300446, 9.34493],
        ],
        [
            [-4.898169, 70.207726, 9.347589],
            [4.149571, 71.300446, 9.34493],
            [-4.8982615, 71.29964, 9.349582],
        ],
        [
            [-4.8982615, 71.29964, 9.349582],
            [4.599969, 71.394905, 9.344871],
            [-4.898306, 71.82357, 9.350538],
        ],
        [
            [-0.07020235, 71.605675, 9.347657],
            [4.599969, 71.394905, 9.344871],
            [1.4687049, 73.09409, 9.34805],
        ],
        // Stand-ins for the hall north and east of the east block.
        [
            [4.599969, 71.394905, 9.344871],
            [9.0, 71.4, 9.345],
            [4.6, 75.0, 9.345],
        ],
        [
            [4.599969, 71.394905, 9.344871],
            [4.6, 75.0, 9.345],
            [1.4687049, 73.09409, 9.34805],
        ],
    ];
    // Where the whole room's bake steps each wall corner (its walls reach
    // past these faces).
    let stepped: [([f32; 2], [f32; 2]); 10] = [
        ([-2.250001, 65.36038], [-1.7348809, 65.87776]),
        ([-2.254681, 64.38335], [-1.7442496, 64.382965]),
        ([-3.622631, 67.79607], [-3.110983, 68.328415]),
        ([-4.301151, 69.52805], [-3.4207606, 69.823044]),
        ([-4.713741, 67.77001], [-4.1964784, 68.30249]),
        ([-4.898169, 70.207726], [-4.6997395, 70.55463]),
        ([2.251145, 65.374664], [1.6235957, 65.849304]),
        ([2.254674, 64.38335], [1.7448657, 64.38328]),
        ([4.599969, 71.394905], [4.0679455, 71.914635]),
        ([4.149571, 71.300446], [4.0823383, 71.298874]),
    ];
    let step = |p: [f32; 3]| {
        stepped
            .iter()
            .find(|(bare, _)| bare[0] == p[0] && bare[1] == p[1])
            .map_or(p, |(_, to)| [to[0], to[1], p[2]])
    };
    let mut nav = collision::nav::NavMesh::build(&faces, 0.508);
    for face in &mut nav.faces {
        for portal in &mut face.portals {
            portal.a_round = step(portal.a);
            portal.b_round = step(portal.b);
        }
    }
    let to = [0.0, 64.6, 9.35];
    let route = nav.route([-1.58, 68.70, 9.35], to, false, &|_| true);
    match route {
        Some(route) if route == [to] => Ok("straight to the doorway".into()),
        other => Err(format!("the way turned back: {other:?}")),
    }
}

/// An open door walkmesh made only of vertical faces—even with two sheets
/// separated across XY like TSL's `dor_nar071.dwk` (`dx = 0.613 m`,
/// `dy = 0.523 m`)—is a placeholder (`crate::placeholder`). One with
/// horizontal faces across a real open door leaf stays solid.
fn door_placeholder_vertical_sheets() -> Result<String, String> {
    use fmt_odyssey::bwm::{WalkFace, Walkmesh};
    let face = |vertices: [u32; 3]| WalkFace {
        vertices,
        material: 7,
        normal: [0.0; 3],
        distance: 0.0,
    };
    let vertical_sheets = Walkmesh {
        area: false,
        use_positions: [[0.0; 3]; 4],
        position: [0.0; 3],
        vertices: vec![
            [-0.619, -0.26, -1.6],
            [-0.619, 0.26, -1.6],
            [-0.619, 0.26, 1.6],
            [-0.619, -0.26, 1.6],
            [-0.006, -0.26, -1.6],
            [-0.006, 0.26, -1.6],
            [-0.006, 0.26, 1.6],
            [-0.006, -0.26, 1.6],
        ],
        faces: vec![
            face([0, 1, 2]),
            face([0, 2, 3]),
            face([4, 6, 5]),
            face([4, 7, 6]),
        ],
        aabb: Vec::new(),
        adjacency: Vec::new(),
        edges: Vec::new(),
        perimeters: Vec::new(),
        aabb_word: 0,
    };
    let real_open_leaf = Walkmesh {
        area: false,
        use_positions: [[0.0; 3]; 4],
        position: [0.0; 3],
        vertices: vec![
            [0.0, 0.0, 0.0],
            [0.4, 0.0, 0.0],
            [0.4, 1.5, 0.0],
            [0.0, 1.5, 0.0],
            [0.0, 0.0, 2.5],
            [0.4, 0.0, 2.5],
            [0.4, 1.5, 2.5],
            [0.0, 1.5, 2.5],
        ],
        faces: vec![
            face([0, 2, 1]),
            face([0, 3, 2]),
            face([4, 5, 6]),
            face([4, 6, 7]),
            face([0, 1, 5]),
            face([0, 5, 4]),
        ],
        aabb: Vec::new(),
        adjacency: Vec::new(),
        edges: Vec::new(),
        perimeters: Vec::new(),
        aabb_word: 0,
    };
    let sheets = crate::placeholder(&vertical_sheets);
    let leaf = crate::placeholder(&real_open_leaf);
    if sheets && !leaf {
        Ok("vertical sheets ignored as placeholder; 3D open leaf kept".into())
    } else {
        Err(format!("vertical sheets={sheets}, real leaf={leaf}"))
    }
}

/// Low wide corpse-like placeables (`<= STEP_HEIGHT`) with no PWK
/// footprint walls drop their base clutter triangles while non-base tall
/// props or footprinted platforms keep theirs (`crate::drop_footprintless_base`).
fn footprintless_corpse_base_dropped() -> Result<String, String> {
    use collision::{LevelBuilder, Tag};

    let mut walkmesh = LevelBuilder::new();
    for corners in [
        [[-3.0, -3.0, 0.0], [3.0, -3.0, 0.0], [3.0, 3.0, 0.0]],
        [[-3.0, -3.0, 0.0], [3.0, 3.0, 0.0], [-3.0, 3.0, 0.0]],
    ] {
        walkmesh.triangle(corners, Tag::level(Contents::SOLID, 1));
    }
    let walkmesh = walkmesh.build();
    let corpse_tris = cuboid([-0.6, -0.45, 0.0], [0.6, 0.45, 0.12]);
    let mut no_footprint =
        crate::placeable_shape(corpse_tris.clone(), &walkmesh, &test_surfaces(), (0.0, 1.0));
    let initial_solid = no_footprint.solid.len();
    crate::drop_footprintless_base(true, &mut no_footprint);

    let mut with_footprint =
        crate::placeable_shape(corpse_tris, &walkmesh, &test_surfaces(), (0.0, 1.0));
    crate::drop_footprintless_base(false, &mut with_footprint);

    let crate_tris = cuboid([-0.6, -0.45, 0.0], [0.6, 0.45, 1.0]);
    let mut tall = crate::placeable_shape(crate_tris, &walkmesh, &test_surfaces(), (0.0, 1.0));
    crate::drop_footprintless_base(true, &mut tall);

    // Overhanging low corpse (some triangles extend off the walkmesh edge, making
    // their `base == false`, while still rising <= STEP_HEIGHT): cleared too.
    let overhanging_tris = cuboid([2.4, -0.45, 0.0], [3.6, 0.45, 0.12]);
    let mut overhanging =
        crate::placeable_shape(overhanging_tris, &walkmesh, &test_surfaces(), (0.0, 1.0));
    crate::drop_footprintless_base(true, &mut overhanging);

    if initial_solid > 0
        && no_footprint.solid.is_empty()
        && overhanging.solid.is_empty()
        && !with_footprint.solid.is_empty()
        && !tall.solid.is_empty()
    {
        Ok(format!(
            "corpse base {initial_solid} tris cleared when footprintless; footprinted {} & tall {} kept",
            with_footprint.solid.len(),
            tall.solid.len()
        ))
    } else {
        Err(format!(
            "initial={initial_solid}, corpse_left={}, footprinted={}, tall={}",
            no_footprint.solid.len(),
            with_footprint.solid.len(),
            tall.solid.len()
        ))
    }
}
