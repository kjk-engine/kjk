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
use kjk_game::distance_file::{Distance, Land, Shape, ShapeKind};

/// The columns of the grid all the way round, and the pieces it is cut
/// into, so that those behind the camera are not drawn.
const COLUMNS: usize = 960;
const PIECES: usize = 16;
/// How much wider each ring is than the one inside it.
const RING_GROWS: f32 = 1.018;
/// The same where the rock begins, whose cliffs need finer rings.
const ROCK_RING_GROWS: f32 = 1.007;
const ROCK_RINGS_M: [f32; 2] = [2300.0, 4300.0];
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
}

pub struct Shaped {
    pub pieces: Vec<Piece>,
    pub middle: Vec2,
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
    hills: Vec<Hill>,
}

/// A flat hill of rock under a landmark.
struct Hill {
    at: Vec2,
    z: f32,
    half_m: f32,
    colour: [f32; 3],
}

pub fn shape(area: &Area, ground: &Ground, file: &Distance, wind: Option<Vec2>) -> Option<Shaped> {
    let land = file.land.as_ref()?;
    let shaper = Shaper::new(land, ground, file);
    let drawn = raised(ground, wind);
    let anchors = anchors(area, ground, &drawn, file);
    let under = lowest(&drawn, UNDER_M);
    let overlap = file.edge.overlap_m;
    let first = (anchors.iter())
        .map(|anchor| anchor.at.distance(shaper.middle))
        .fold(f32::MAX, f32::min);
    let first = (first - overlap * 1.5).max(20.0);
    let mut radii = vec![first];
    while let Some(last) = radii.last().copied().filter(|last| *last < land.reach_m) {
        let rock = (ROCK_RINGS_M[0]..ROCK_RINGS_M[1]).contains(&last);
        radii.push(last * if rock { ROCK_RING_GROWS } else { RING_GROWS });
    }
    let rings = radii.len();
    let at = |ring: usize, column: usize| {
        let turn = column as f32 / COLUMNS as f32 * std::f32::consts::TAU;
        shaper.middle + Vec2::from_angle(turn) * radii[ring]
    };
    // A place's height and colour, and whether it is part of the land.
    let mut places: Vec<(Vec3, [f32; 4], bool)> =
        vec![(Vec3::ZERO, [0.0; 4], false); rings * COLUMNS];
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    let rows = rings.div_ceil(threads) * COLUMNS;
    std::thread::scope(|scope| {
        for (n, part) in places.chunks_mut(rows).enumerate() {
            let (shaper, under, anchors, at) = (&shaper, &under, &anchors, &at);
            scope.spawn(move || {
                for (i, place) in part.iter_mut().enumerate() {
                    let i = n * rows + i;
                    let p = at(i / COLUMNS, i % COLUMNS);
                    *place = one(shaper, under, anchors, file, p);
                }
            });
        }
    });
    let normal = |ring: usize, column: usize| {
        let get = |r: usize, c: usize| places[r * COLUMNS + c % COLUMNS].0;
        let along = get(ring, column + 1) - get(ring, column + COLUMNS - 1);
        let out = get((ring + 1).min(rings - 1), column) - get(ring.saturating_sub(1), column);
        let up = out.cross(along).normalize_or(Vec3::Z);
        if up.z < 0.0 { -up } else { up }
    };
    // A hollow sees less of the sky than a crest does.
    let open = |ring: usize, column: usize| {
        const BESIDE: usize = 4;
        let get = |r: usize, c: usize| places[r * COLUMNS + c % COLUMNS].0;
        let here = get(ring, column);
        let beside = [
            get((ring + BESIDE).min(rings - 1), column),
            get(ring.saturating_sub(BESIDE), column),
            get(ring, column + BESIDE),
            get(ring, column + COLUMNS - BESIDE),
        ];
        let away = beside.iter().map(|b| b.distance(here)).sum::<f32>() / 4.0;
        let above = beside.iter().map(|b| b.z - here.z).sum::<f32>() / 4.0;
        1.0 - (above / away.max(1.0) * 1.6).clamp(-0.06, 0.30)
    };
    let wide = COLUMNS / PIECES;
    let pieces = (0..PIECES)
        .map(|piece| {
            let mut made = Piece::default();
            for ring in 0..rings {
                for column in 0..=wide {
                    let column = piece * wide + column;
                    let (at, colour, _) = places[ring * COLUMNS + column % COLUMNS];
                    made.positions.push(at);
                    made.normals.push(normal(ring, column));
                    let [r, g, b, rock] = colour;
                    let open = open(ring, column);
                    made.colours.push([r * open, g * open, b * open, rock]);
                }
            }
            let part = |ring: usize, column: usize| {
                places[ring * COLUMNS + (piece * wide + column) % COLUMNS].2
            };
            for ring in 0..rings - 1 {
                for column in 0..wide {
                    let corners = [
                        (ring, column),
                        (ring + 1, column),
                        (ring + 1, column + 1),
                        (ring, column + 1),
                    ];
                    if corners.iter().all(|(r, c)| part(*r, *c)) {
                        let i = |(r, c): (usize, usize)| (r * (wide + 1) + c) as u32;
                        let [a, b, c, d] = corners.map(i);
                        made.indices.extend([a, b, c, a, c, d]);
                    }
                }
            }
            made
        })
        .collect();
    Some(Shaped {
        pieces,
        middle: shaper.middle,
    })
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
    for i in ground.rim_cells() {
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
        let middle = ground.middle();
        let sum: f32 = ground
            .rim
            .iter()
            .map(|rim| rim.truncate().distance(middle))
            .sum();
        Shaper {
            land,
            middle,
            edge_m: sum / ground.rim.len().max(1) as f32,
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

    /// The land's height and colour where nothing holds it.
    pub fn at(&self, p: Vec2) -> (f32, [f32; 4]) {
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
        let mut stone_here = 0.0_f32;
        for (n, shape) in self.land.shapes.iter().enumerate() {
            let [from, to] = shape.from_m;
            let grow = ((to - from) * 0.15).min(400.0);
            let here =
                smooth((from_edge - from) / grow.max(1.0) + if from <= 0.0 { 1.0 } else { 0.0 })
                    * smooth(
                        (to - from_edge) / grow.max(1.0)
                            + if to >= self.land.reach_m { 1.0 } else { 0.0 },
                    )
                    * shape.arc.map_or(1.0, |arc| in_arc(arc, bearing));
            if here <= 0.0 {
                continue;
            }
            let seed = seed.wrapping_add(17 * (n as u32 + 1));
            let (share, stone) = match shape.kind {
                ShapeKind::Dunes => {
                    let (height, sand) = dunes(shape, p, seed);
                    z += here * height;
                    (sand * here, 0.0)
                }
                ShapeKind::Flats => {
                    let length = (shape.length_m[0] + shape.length_m[1]) * 0.5;
                    let flat = covered(shape.cover, p / length, seed) * here;
                    z += (self.land.base_m - z) * flat * 0.9;
                    (flat, 0.0)
                }
                ShapeKind::Ridges => {
                    let (height, rock) = ridges(shape, p, seed, here);
                    z += height;
                    (rock, rock)
                }
            };
            stone_here = stone_here.max(stone);
            if let Some(own) = shape.colour {
                colour = std::array::from_fn(|i| colour[i] + (own[i] - colour[i]) * share);
            }
        }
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

/// How far inside an arc `bearing` lies, from 0 outside it to 1.
fn in_arc([from, to]: [f32; 2], bearing: f32) -> f32 {
    let wide = (to - from).rem_euclid(360.0);
    let into = (bearing - from).rem_euclid(360.0);
    if into > wide {
        return 0.0;
    }
    smooth(into.min(wide - into) / 5.0)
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

/// Flat-topped rock, and how much of the place is bare rock. From the plain
/// up it has a slope that rain once cut into gullies, with sand in them, and
/// then a cliff of harder rock at the rim.
fn ridges(shape: &Shape, p: Vec2, seed: u32, here: f32) -> (f32, f32) {
    let length = (shape.length_m[0] + shape.length_m[1]) * 0.5;
    let wide = noise(p / length, seed) * 0.66
        + noise(p / (length * 0.37), seed + 1) * 0.26
        + noise(p / (length * 0.13), seed + 2) * 0.08;
    // Canyons that cut back into the rock from its rim.
    let canyon = (noise(p / (length * 0.42), seed + 7) - 0.5).abs() * 2.0;
    let wide = wide - 0.30 * (1.0 - smooth(canyon / 0.16));
    // Where the shape begins or ends, only its highest parts stand.
    let start = 0.74 - 0.52 * shape.cover + 0.45 * (1.0 - here);
    let gully = |across: f32, seed: u32| (noise(p / across, seed) - 0.5).abs() * 2.0;
    let cut = 0.65 * gully(length * 0.085, seed + 4) + 0.35 * gully(length * 0.036, seed + 5);
    // 0 at the foot, 1 at the rim. A gully bites deepest halfway up.
    let side = (wide - start) / 0.15;
    if side <= 0.0 {
        return (0.0, 0.0);
    }
    let bite = 0.34
        * (1.0 - smooth(cut / 0.45))
        * smooth(side / 0.25)
        * (1.0 - smooth((side - 0.8) / 0.5));
    let side = (side - bite).max(0.0);
    let slope = 0.68 * (side / 0.86).min(1.0).powf(1.35);
    let cliff = 0.32 * smooth((side - 0.86) / 0.07);
    // The tops lie on two levels, and each is nearly flat.
    let level = smooth((noise(p / (length * 1.2), seed + 3) - 0.42) / 0.012);
    let top = level * 0.95 + 0.05 * noise(p / (length * 0.2), seed + 6);
    let height = shape.height_m[0] + (shape.height_m[1] - shape.height_m[0]) * top;
    let sand = smooth((bite - 0.10) / 0.16) * 0.85;
    (height * (slope + cliff), smooth(side / 0.16) * (1.0 - sand))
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
