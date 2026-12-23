//! The shape of the land beyond an area (`distance_file::Land`), worked out
//! while the area loads. All places are in game space.
//!
//! The land is one grid of rings around the area's middle. Its rings lie
//! farther apart the farther away they are, so a triangle covers about the
//! same part of the screen everywhere. It starts under the area's own ground,
//! takes that ground's height where it ends, and turns into the shapes of the
//! file from there.

use bevy::math::{Vec2, Vec3};
use distance::area::Area;
use distance::ground::{Grid, Ground, Kind};
use kjk_game::distance_file::{Distance, Land, Shape, ShapeKind, Shared};

/// The columns of the grid all the way round, and the pieces it is cut
/// into, so that those behind the camera are not drawn.
const COLUMNS: usize = 960;
const PIECES: usize = 16;
/// Where the land's outer belt begins, which has twice the columns, as the
/// cliffs of the rock need them.
const BELT_FROM_M: f32 = 1900.0;
/// How much wider each ring is than the one inside it, by how far away it is.
const RINGS_GROW: [(f32, f32); 4] = [
    (450.0, 1.018),
    (BELT_FROM_M, 1.011),
    (4200.0, 1.0055),
    (f32::MAX, 1.020),
];
/// The metres between two places that the land takes a height from.
const ANCHOR_STEP_M: f32 = 3.0;
/// The land lies under the lowest ground within so many metres, because its
/// triangles are larger than the ground's.
const UNDER_M: f32 = 4.0;

#[derive(Default)]
pub struct Piece {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// Stored levels, and how much of the place is rock.
    pub colours: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    /// How much of the haze it takes, for a landmark.
    pub haze: Option<f32>,
    /// How much of each sun and of the sky a corner sees, for what is built.
    pub seen: Vec<[f32; 3]>,
}

pub struct Shaped {
    pub pieces: Vec<Piece>,
}

/// A place where the land has a given height.
struct Anchor {
    at: Vec2,
    z: f32,
}

pub struct Shaper<'a> {
    land: &'a Land,
    middle: Vec2,
    /// How far the edge stands from the middle.
    edge_m: f32,
    shared: Option<Shared>,
    hills: Vec<Hill>,
}

/// A flat hill of rock under a landmark.
struct Hill {
    at: Vec2,
    z: f32,
    half_m: f32,
    colour: [f32; 3],
}

/// The land around `area`. `more` is ground beyond the area's own, which the
/// land joins as well.
pub fn shape(
    area: &Area,
    ground: &Ground,
    file: &Distance,
    wind: Option<Vec2>,
    more: &[[Vec3; 3]],
) -> Option<Shaped> {
    let land = file.land.as_ref()?;
    let shaper = Shaper::new(land, ground, file);
    let drawn = joined(raised(ground, wind), more);
    let middle = ground.middle();
    let anchors = anchors(area, ground, &drawn, file);
    let under = lowest(&drawn, UNDER_M);
    let overlap = file.edge.overlap_m;
    let first = (anchors.iter())
        .map(|anchor| anchor.at.distance(middle))
        .fold(f32::MAX, f32::min);
    let first = (first - overlap * 1.5).max(20.0);
    let mut radii = vec![first];
    while let Some(last) = radii.last().copied().filter(|last| *last < land.reach_m) {
        let grows = RINGS_GROW
            .iter()
            .find(|(to, _)| last < *to)
            .map_or(1.02, |(_, grows)| *grows);
        radii.push(last * (1.0 + (grows - 1.0) / land.fine));
    }
    let split = (radii.iter().position(|r| *r >= BELT_FROM_M)).unwrap_or(radii.len() - 1);
    let place = |p: Vec2| one(&shaper, &under, &anchors, file, p);
    // A whole number of columns for each piece, and an even one.
    let columns = ((COLUMNS as f32 * land.fine) as usize / (PIECES * 2)).max(1) * PIECES * 2;
    let mut pieces = belt(&radii[..=split], columns, middle, false, &place);
    pieces.extend(belt(&radii[split..], columns * 2, middle, true, &place));
    Some(Shaped { pieces })
}

/// `drawn` with the triangles of `more` laid in where it has nothing.
fn joined(drawn: Grid, more: &[[Vec3; 3]]) -> Grid {
    if more.is_empty() {
        return drawn;
    }
    let corners = || more.iter().flatten().map(|corner| corner.truncate());
    let far = drawn.low + Vec2::new(drawn.wide as f32, drawn.high as f32) * drawn.cell;
    // A whole number of cells to the old corner keeps the old cells whole.
    let out = ((drawn.low - corners().fold(drawn.low, Vec2::min)) / drawn.cell).ceil() + 1.0;
    let mut all = Grid::new(
        drawn.low - out * drawn.cell,
        corners().fold(far, Vec2::max) + drawn.cell,
        drawn.cell,
    );
    for triangle in more {
        all.lay(*triangle);
    }
    for (i, z) in drawn.values.iter().enumerate().filter(|(_, z)| !z.is_nan()) {
        if let Some(there) = all.index(drawn.middle(i)) {
            all.values[there] = *z;
        }
    }
    all
}

/// A place's height and colour, and whether it is part of the land.
type Place = (Vec3, [f32; 4], bool);

/// The rings `radii` of the land, cut into pieces. With `joins`, the first
/// ring belongs to a belt with half the columns, whose edges it follows.
fn belt(
    radii: &[f32],
    columns: usize,
    middle: Vec2,
    joins: bool,
    place: &(impl Fn(Vec2) -> Place + Sync),
) -> Vec<Piece> {
    let rings = radii.len();
    let at = |ring: usize, column: usize| {
        let turn = column as f32 / columns as f32 * std::f32::consts::TAU;
        middle + Vec2::from_angle(turn) * radii[ring]
    };
    let mut places: Vec<Place> = vec![(Vec3::ZERO, [0.0; 4], false); rings * columns];
    let threads = (std::thread::available_parallelism())
        .map_or(4, |n| n.get())
        .min(8);
    // Short runs of rings, as those with rock take longest.
    let next = std::sync::Mutex::new(places.chunks_mut(columns * 4).enumerate());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some((n, part)) = next.lock().ok().and_then(|mut next| next.next()) {
                    for (i, there) in part.iter_mut().enumerate() {
                        let i = n * columns * 4 + i;
                        *there = place(at(i / columns, i % columns));
                    }
                }
            });
        }
    });
    if joins {
        for column in (1..columns).step_by(2) {
            let (a, b) = (places[column - 1], places[(column + 1) % columns]);
            places[column].0 = a.0.midpoint(b.0);
        }
    }
    let get = |ring: usize, column: usize| places[ring * columns + column % columns].0;
    let normal = |ring: usize, column: usize| {
        let along = get(ring, column + 1) - get(ring, column + columns - 1);
        let out = get((ring + 1).min(rings - 1), column) - get(ring.saturating_sub(1), column);
        let up = out.cross(along).normalize_or(Vec3::Z);
        if up.z < 0.0 { -up } else { up }
    };
    // A hollow sees less of the sky than a crest does.
    let open = |ring: usize, column: usize| {
        let beside = (columns / 240).max(1);
        let here = get(ring, column);
        let all = [
            get((ring + 4).min(rings - 1), column),
            get(ring.saturating_sub(4), column),
            get(ring, column + beside),
            get(ring, column + columns - beside),
        ];
        let away = all.iter().map(|b| b.distance(here)).sum::<f32>() / 4.0;
        let above = all.iter().map(|b| b.z - here.z).sum::<f32>() / 4.0;
        1.0 - (above / away.max(1.0) * 1.6).clamp(-0.06, 0.34)
    };
    let wide = columns / PIECES;
    (0..PIECES)
        .map(|piece| {
            let mut made = Piece::default();
            for ring in 0..rings {
                for column in 0..=wide {
                    let column = piece * wide + column;
                    let (at, [r, g, b, rock], _) = places[ring * columns + column % columns];
                    let open = open(ring, column);
                    made.positions.push(at);
                    made.normals.push(normal(ring, column));
                    made.colours.push([r * open, g * open, b * open, rock]);
                }
            }
            let part = |(ring, column): (usize, usize)| {
                places[ring * columns + (piece * wide + column) % columns].2
            };
            for ring in 0..rings - 1 {
                for column in 0..wide {
                    let corners = [
                        (ring, column),
                        (ring + 1, column),
                        (ring + 1, column + 1),
                        (ring, column + 1),
                    ];
                    if corners.iter().all(|corner| part(*corner)) {
                        let i = |(r, c): (usize, usize)| (r * (wide + 1) + c) as u32;
                        let [a, b, c, d] = corners.map(i);
                        made.indices.extend([a, b, c, a, c, d]);
                    }
                }
            }
            made
        })
        .collect()
}

fn one(
    shaper: &Shaper,
    under: &Grid,
    anchors: &[Anchor],
    file: &Distance,
    p: Vec2,
) -> (Vec3, [f32; 4], bool) {
    let mut near = f32::MAX;
    let (mut sum, mut weights) = (0.0, 0.0);
    for anchor in anchors {
        let d2 = anchor.at.distance_squared(p).max(0.01);
        near = near.min(d2);
        let weight = 1.0 / (d2 * d2);
        sum += anchor.z * weight;
        weights += weight;
    }
    let near = near.sqrt();
    let held = sum / weights;
    if let Some(z) = under.at(p) {
        // Under the area's own ground, deeper the farther inside.
        let z = z - 0.25 - 0.08 * near;
        let [r, g, b] = shaper.land.colour;
        return (p.extend(z), [r, g, b, 0.0], near < file.edge.overlap_m);
    }
    let (free, colour) = shaper.at(p);
    let t = smooth(near / file.edge.blend_m.max(1.0));
    (p.extend(held + (free - held) * t), colour, true)
}

/// The drawn ground, with the sand raised as the spawner raises it.
fn raised(ground: &Ground, wind: Option<Vec2>) -> Grid {
    let drawn = &ground.drawn;
    let mut values = drawn.values.clone();
    if let Some(flow) = wind.map(Vec2::normalize_or_zero) {
        let away = from_walk(ground);
        for (i, value) in values.iter_mut().enumerate() {
            let t = ((away[i] - 2.5) / 3.5).clamp(0.0, 1.0);
            *value += kjk_game::dunes::plain_rise(flow, drawn.middle(i)) * t * t * (3.0 - 2.0 * t);
        }
    }
    Grid {
        low: drawn.low,
        cell: drawn.cell,
        wide: drawn.wide,
        high: drawn.high,
        values,
    }
}

/// The metres from each cell of the drawn ground to anything walkable.
fn from_walk(ground: &Ground) -> Vec<f32> {
    let drawn = &ground.drawn;
    let (wide, high) = (drawn.wide, drawn.high);
    let mut away: Vec<f32> = (0..drawn.values.len())
        .map(|i| {
            if ground.walk_grid.at(drawn.middle(i)).is_some() {
                0.0
            } else {
                f32::MAX
            }
        })
        .collect();
    let (straight, slant) = (drawn.cell, drawn.cell * std::f32::consts::SQRT_2);
    for back in [false, true] {
        for n in 0..away.len() {
            let i = if back { away.len() - 1 - n } else { n };
            let (x, y) = (i % wide, i / wide);
            let mut take = |dx: i32, dy: i32, step: f32| {
                let (dx, dy) = if back { (-dx, -dy) } else { (dx, dy) };
                let (x, y) = (x as i32 + dx, y as i32 + dy);
                if x >= 0 && y >= 0 && (x as usize) < wide && (y as usize) < high {
                    away[i] = away[i].min(away[y as usize * wide + x as usize] + step);
                }
            };
            take(-1, 0, straight);
            take(0, -1, straight);
            take(-1, -1, slant);
            take(1, -1, slant);
        }
    }
    away
}

/// The lowest height of `grid` within `reach` metres of each cell that has
/// one.
fn lowest(grid: &Grid, reach: f32) -> Grid {
    let reach = (reach / grid.cell).ceil() as usize;
    let (wide, high) = (grid.wide, grid.high);
    let pass = |from: &[f32], along_x: bool| -> Vec<f32> {
        (0..from.len())
            .map(|i| {
                let (x, y) = (i % wide, i / wide);
                let (at, end) = if along_x { (x, wide) } else { (y, high) };
                (at.saturating_sub(reach)..(at + reach + 1).min(end))
                    .map(|n| {
                        if along_x {
                            from[y * wide + n]
                        } else {
                            from[n * wide + x]
                        }
                    })
                    .fold(f32::NAN, f32::min)
            })
            .collect()
    };
    let low = pass(&pass(&grid.values, true), false);
    let values =
        (low.iter().zip(&grid.values)).map(|(low, own)| if own.is_nan() { *own } else { *low });
    Grid {
        low: grid.low,
        cell: grid.cell,
        wide,
        high,
        values: values.collect(),
    }
}

/// The end of the area's ground, and the ground under the kept models.
fn anchors(area: &Area, ground: &Ground, drawn: &Grid, file: &Distance) -> Vec<Anchor> {
    let mut kept = Grid::new(
        drawn.low,
        drawn.low + Vec2::new(drawn.wide as f32, drawn.high as f32) * drawn.cell,
        drawn.cell,
    );
    for (room, kinds) in area.rooms.iter().zip(&ground.kinds) {
        let Some(keep) = file
            .keep
            .iter()
            .find(|k| k.room.eq_ignore_ascii_case(&room.name))
        else {
            continue;
        };
        for (mesh, _) in (room.meshes.iter().zip(kinds)).filter(|(_, kind)| **kind == Kind::Thing) {
            for triangle in &mesh.triangles {
                for corner in triangle.map(|c| c.with_z(keep.ground_m)) {
                    if let Some(i) = kept.index(corner.truncate()) {
                        kept.values[i] = corner.z;
                    }
                }
                kept.lay(triangle.map(|corner| corner.with_z(keep.ground_m)));
            }
        }
    }
    let mut anchors: Vec<Anchor> = Vec::new();
    let mut taken = std::collections::HashSet::new();
    let mut add = |at: Vec2, z: f32| {
        let cell = (at / ANCHOR_STEP_M).floor().as_ivec2();
        if taken.insert(cell) {
            anchors.push(Anchor { at, z });
        }
    };
    for i in drawn.rim_cells() {
        add(drawn.middle(i), drawn.values[i]);
    }
    for (i, z) in kept.values.iter().enumerate() {
        if !z.is_nan() && drawn.values[i].is_nan() {
            add(kept.middle(i), *z);
        }
    }
    anchors
}

impl<'a> Shaper<'a> {
    pub fn new(land: &'a Land, ground: &Ground, file: &Distance) -> Shaper<'a> {
        let shared = land.shared;
        let own = ground.middle();
        let sum: f32 = ground
            .rim
            .iter()
            .map(|rim| rim.truncate().distance(own))
            .sum();
        let middle = shared.map_or(own, |shared| Vec2::from_array(shared.middle));
        Shaper {
            land,
            middle,
            edge_m: shared.map_or(sum / ground.rim.len().max(1) as f32, |shared| shared.edge_m),
            shared,
            hills: (file.landmarks.iter())
                .filter_map(|mark| {
                    let [high, wide] = mark.hill_m?;
                    Some(Hill {
                        at: middle + Vec2::from_angle(mark.bearing.to_radians()) * mark.distance_m,
                        z: land.base_m + high,
                        half_m: wide * 0.5,
                        colour: mark.colour,
                    })
                })
                .collect(),
        }
    }

    /// The place of a landmark, and how far its area is turned (degrees).
    pub fn foot(&self, bearing: f32, distance_m: f32) -> (Vec2, f32) {
        let foot = self.middle + Vec2::from_angle(bearing.to_radians()) * distance_m;
        self.shared.map_or((foot, 0.0), |shared| {
            let [from, to] = [shared.from, shared.to].map(|p| Vec3::from_array(p).truncate());
            let turned = Vec2::from_angle(shared.turn.to_radians()).rotate(foot - from);
            (to + turned, shared.turn)
        })
    }

    /// The land's height and colour where nothing holds it.
    pub fn at(&self, p: Vec2) -> (f32, [f32; 4]) {
        // The shapes are those of the area that the land belongs to.
        let p = self.shared.map_or(p, |shared| {
            let [from, to] = [shared.from, shared.to].map(|p| Vec3::from_array(p).truncate());
            from + Vec2::from_angle(-shared.turn.to_radians()).rotate(p - to)
        });
        let from_edge = p.distance(self.middle) - self.edge_m;
        // No shape starts or ends on a circle.
        let from_edge = from_edge * (1.0 + 0.5 * (noise(p / 1300.0, self.land.seed + 57) - 0.5));
        let way = p - self.middle;
        let bearing =
            way.to_angle().to_degrees() + 7.0 * (noise(p / 420.0, self.land.seed + 58) - 0.5);
        let seed = self.land.seed;
        // The plain itself rolls a little.
        let mut z = self.land.base_m + 6.0 * (noise(p / 900.0, seed) - 0.5);
        let mut colour = self.land.colour;
        let (mut stone_here, mut rock) = (0.0_f32, 0.0_f32);
        for (n, shape) in self.land.shapes.iter().enumerate() {
            let [from, to] = shape.from_m;
            if matches!(shape.kind, ShapeKind::Ridges | ShapeKind::Buttes) {
                let mut inside = from_edge - from;
                if to < self.land.reach_m {
                    inside = inside.min(to - from_edge);
                }
                if let Some(arc) = shape.arc {
                    inside = inside.min(into_arc(arc, bearing).to_radians() * way.length());
                }
                for gap in &shape.gaps {
                    inside = inside.min(-into_arc(*gap, bearing).to_radians() * way.length());
                }
                let seed = seed.wrapping_add(17 * (n as u32 + 1));
                let (height, stone) = match shape.kind {
                    ShapeKind::Ridges => wall(shape, p, seed, inside),
                    _ => buttes(shape, p, seed, inside),
                };
                if height > rock {
                    rock = height;
                    stone_here = stone;
                    if let Some(own) = shape.colour {
                        colour = std::array::from_fn(|i| colour[i] + (own[i] - colour[i]) * stone);
                    }
                }
                continue;
            }
            let grow = ((to - from) * 0.15).min(400.0);
            let here =
                smooth((from_edge - from) / grow.max(1.0) + if from <= 0.0 { 1.0 } else { 0.0 })
                    * smooth(
                        (to - from_edge) / grow.max(1.0)
                            + if to >= self.land.reach_m { 1.0 } else { 0.0 },
                    )
                    * shape
                        .arc
                        .map_or(1.0, |arc| smooth(into_arc(arc, bearing) / 5.0));
            if here <= 0.0 {
                continue;
            }
            let seed = seed.wrapping_add(17 * (n as u32 + 1));
            let share = if shape.kind == ShapeKind::Dunes {
                let (height, sand) = dunes(shape, p, seed);
                z += here * height;
                sand * here
            } else {
                let length = (shape.length_m[0] + shape.length_m[1]) * 0.5;
                let flat = covered(shape.cover, p / length, seed) * here;
                z += (self.land.base_m - z) * flat * 0.9;
                flat
            };
            if let Some(own) = shape.colour {
                colour = std::array::from_fn(|i| colour[i] + (own[i] - colour[i]) * share);
            }
        }
        z += rock;
        for hill in &self.hills {
            let ragged = 0.8 + 0.4 * noise(p / (hill.half_m * 0.3), seed + 91);
            let on =
                smooth((hill.half_m * 1.5 * ragged - p.distance(hill.at)) / (hill.half_m * 0.4));
            z += (hill.z.max(z) - z) * on;
            stone_here = stone_here.max(on);
            colour = std::array::from_fn(|i| colour[i] + (hill.colour[i] - colour[i]) * on);
        }
        let [r, g, b] = colour;
        (z, [r, g, b, stone_here])
    }
}

/// The degrees from `bearing` to the nearer end of an arc, below 0 outside it.
fn into_arc([from, to]: [f32; 2], bearing: f32) -> f32 {
    let wide = (to - from).rem_euclid(360.0);
    let into = (bearing - from).rem_euclid(360.0);
    if into <= wide {
        into.min(wide - into)
    } else {
        -(into - wide).min(360.0 - into)
    }
}

/// Where a shape with `cover` stands, from 0 to 1.
fn covered(cover: f32, p: Vec2, seed: u32) -> f32 {
    if cover >= 1.0 {
        return 1.0;
    }
    // The noise keeps mostly to its middle, so its share of the land is
    // stretched to match `cover`.
    let field = noise(p, seed) * 0.7 + noise(p * 2.3, seed + 1) * 0.3;
    smooth((field - (0.76 - 0.52 * cover)) / 0.14)
}

/// Dunes across the wind: a gentle back, a sharp crest that wanders and
/// ends, and a steep lee face. No two stand equally high. Also how much of
/// the place is its sand.
fn dunes(shape: &Shape, p: Vec2, seed: u32) -> (f32, f32) {
    let flow = Vec2::from_array(shape.wind).normalize_or(Vec2::X);
    let length = (shape.length_m[0] + shape.length_m[1]) * 0.5;
    let uneven = (shape.length_m[1] - shape.length_m[0]) / length;
    let here = covered(shape.cover, p / (length * 4.5), seed + 5);
    if here <= 0.0 {
        return (0.0, 0.0);
    }
    let across = flow.perp_dot(p);
    let run = flow.dot(p)
        + length * (0.7 + 1.1 * uneven) * (noise(p / (length * 2.6), seed) - 0.5) * 2.0
        + length * 0.30 * (noise(p / (length * 0.9), seed + 1) - 0.5) * 2.0;
    let row = (run / length).floor();
    let phase = run / length - row;
    const CREST: f32 = 0.87;
    let ridge = if phase < CREST {
        let t = phase / CREST;
        t * t * (1.6 - 0.6 * t)
    } else {
        ((1.0 - phase) / (1.0 - CREST)).powf(1.15)
    };
    // A row's height rises and falls along it, so its crest breaks up into
    // single dunes. Both rows beside a trough reach 0 there.
    let along = noise(Vec2::new(across / (length * 1.3), row * 7.31), seed + 2);
    let along = smooth((along - 0.22) / 0.5);
    let tall = noise(p / (length * 3.1), seed + 3);
    let height = shape.height_m[0] + (shape.height_m[1] - shape.height_m[0]) * tall;
    let there = along * here;
    (
        height * ridge * there,
        smooth(ridge * 3.0) * smooth(there * 2.5),
    )
}

/// 0 along the lines of a net about `across` wide, up to 1 between them.
fn net(p: Vec2, across: f32, seed: u32) -> f32 {
    ((noise(p / across, seed) - 0.5).abs() * 3.2).min(1.0)
}

/// How far gullies cut back a rock's edge at `p`, in metres.
fn gullies(p: Vec2, seed: u32) -> f32 {
    let deep = |across: f32, seed: u32| (1.0 - net(p, across, seed)).powi(3);
    34.0 * deep(120.0, seed) + 17.0 * deep(56.0, seed + 1) + 7.0 * deep(27.0, seed + 2)
}

/// The height of flat-topped rock `into` metres from its foot, and how much
/// of the place is bare rock. First comes a slope of fallen rock, `slope_m`
/// wide, then a cliff, a ledge, and a second cliff up to the cap.
fn profile(p: Vec2, into: f32, slope_m: f32, high: f32, seed: u32) -> (f32, f32) {
    if into <= 0.0 {
        return (0.0, 0.0);
    }
    let fallen = 0.26 + 0.26 * noise(p / 260.0, seed);
    let ledge_at = 0.70 + 0.10 * noise(p / 190.0, seed + 1);
    let ledge_m = 6.0 + 26.0 * noise(p / 150.0, seed + 2);
    let up = into / slope_m;
    if up < 1.0 {
        let sand = noise(p / 74.0, seed + 3) * 0.45 + noise(p / 23.0, seed + 4) * 0.25;
        return (high * fallen * up.powf(1.3), smooth((up - sand) / 0.30));
    }
    let on = into - slope_m;
    let lower = (ledge_at - fallen) * smooth(on / 17.0);
    let upper = (1.0 - ledge_at) * smooth((on - 17.0 - ledge_m) / 12.0);
    (high * (fallen + lower + upper), 1.0)
}

/// The height of the cap: level as a whole, with steps and notches in it.
fn cap(shape: &Shape, p: Vec2, seed: u32) -> f32 {
    let [low, high] = shape.height_m;
    let step = |across: f32, from: f32, seed: u32| smooth((noise(p / across, seed) - from) / 0.03);
    let level = 0.35 * step(1500.0, 0.42, seed) + 0.65 * step(620.0, 0.36, seed + 1);
    low + (high - low) * level
        - 9.0 * step(230.0, 0.62, seed + 2)
        - 5.0 * step(96.0, 0.60, seed + 3)
        + 3.0 * (noise(p / 41.0, seed + 4) - 0.5)
}

/// A wall of rock from `inside` metres 0 on, that rain has cut into bays,
/// headlands and canyons.
fn wall(shape: &Shape, p: Vec2, seed: u32, inside: f32) -> (f32, f32) {
    if inside < -900.0 {
        return (0.0, 0.0);
    }
    let sway = |across: f32, most: f32, seed: u32| most * (noise(p / across, seed) - 0.5) * 2.0;
    let edge = inside
        + sway(1500.0, 480.0, seed)
        + sway(560.0, 250.0, seed + 1)
        + sway(210.0, 90.0, seed + 2)
        + sway(80.0, 26.0, seed + 3);
    // Canyons get narrower the farther they reach into the rock.
    let apart = (shape.length_m[0] + shape.length_m[1]) * 0.5;
    let open = 1.0 - shape.cover;
    let narrow = 1.0 - 0.65 * smooth(inside / 1900.0);
    let canyon = |across: f32, wide: f32, seed: u32| {
        (noise(p / across, seed) - 0.5).abs() * across * 1.5 - wide * narrow
    };
    let edge = edge
        .min(canyon(apart, 70.0 + 520.0 * open, seed + 4))
        .min(canyon(apart * 0.43, 26.0 + 190.0 * open, seed + 5));
    if edge <= 0.0 {
        return (0.0, 0.0);
    }
    let slope = 90.0 + 120.0 * noise(p / 430.0, seed + 6);
    profile(
        p,
        edge - gullies(p, seed + 7),
        slope,
        cap(shape, p, seed + 20),
        seed + 30,
    )
}

/// Single blocks and towers that have come loose from such a wall.
fn buttes(shape: &Shape, p: Vec2, seed: u32, inside: f32) -> (f32, f32) {
    if inside < 0.0 {
        return (0.0, 0.0);
    }
    let [narrow, wide] = shape.length_m;
    let cell_m = wide * 2.2;
    let cell = (p / cell_m).floor();
    let mut most = (0.0, 0.0);
    for i in 0..9 {
        let cell = cell + Vec2::new((i % 3) as f32 - 1.0, (i / 3) as f32 - 1.0);
        let any = |n: u32| noise(cell + 0.001, seed + 40 + n);
        if any(0) > shape.cover {
            continue;
        }
        let half = (narrow + (wide - narrow) * any(1).powi(2)) * 0.5;
        let way = p - (cell + 0.3 + 0.4 * Vec2::new(any(2), any(3))) * cell_m;
        let turned =
            Vec2::from_angle(any(4) * 3.1).rotate(way) * Vec2::new(1.0, 0.65 + 0.7 * any(5));
        let ragged = 0.62 + 0.76 * noise(p / (half * 0.8), seed + 50);
        let into = half * ragged - turned.length();
        if into <= 0.0 {
            continue;
        }
        let [low, high] = shape.height_m;
        let tall = low + (high - low) * any(6);
        let cut = gullies(p, seed + 7) * (half / 160.0).min(0.6);
        let made = profile(p, into - cut, half * 0.42, tall, seed + 60);
        if made.0 > most.0 {
            most = made;
        }
    }
    most
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A smooth field of random numbers from 0 to 1, one for each unit.
fn noise(p: Vec2, seed: u32) -> f32 {
    let cell = p.floor();
    let t = p - cell;
    let t = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (x, y) = (cell.x as i32, cell.y as i32);
    let at = |dx: i32, dy: i32| {
        let mut h = (x + dx) as u32;
        h = h.wrapping_mul(0x9e37_79b1) ^ ((y + dy) as u32).wrapping_mul(0x85eb_ca77);
        h ^= seed.wrapping_mul(0xc2b2_ae3d);
        h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
        (h ^ (h >> 15)) as f32 / u32::MAX as f32
    };
    let low = at(0, 0) + (at(1, 0) - at(0, 0)) * t.x;
    let high = at(0, 1) + (at(1, 1) - at(0, 1)) * t.x;
    low + (high - low) * t.y
}
