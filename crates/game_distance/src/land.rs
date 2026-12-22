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
const RING_GROWS: f32 = 1.015;
/// The metres between two places that the land takes a height from.
const ANCHOR_STEP_M: f32 = 3.0;

#[derive(Default)]
pub struct Piece {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// Stored levels.
    pub colours: Vec<[f32; 3]>,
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
}

pub fn shape(area: &Area, ground: &Ground, file: &Distance, wind: Option<Vec2>) -> Option<Shaped> {
    let land = file.land.as_ref()?;
    let shaper = Shaper::new(land, ground);
    let drawn = raised(ground, wind);
    let anchors = anchors(area, ground, &drawn, file);
    let overlap = file.edge.overlap_m;
    let first = (anchors.iter())
        .map(|anchor| anchor.at.distance(shaper.middle))
        .fold(f32::MAX, f32::min);
    let first = (first - overlap * 1.5).max(20.0);
    let rings = ((land.reach_m / first).ln() / RING_GROWS.ln()).ceil() as usize + 1;
    let at = |ring: usize, column: usize| {
        let turn = column as f32 / COLUMNS as f32 * std::f32::consts::TAU;
        shaper.middle + Vec2::from_angle(turn) * first * RING_GROWS.powi(ring as i32)
    };
    // A place's height and colour, and whether it is part of the land.
    let mut places: Vec<(Vec3, [f32; 3], bool)> =
        vec![(Vec3::ZERO, [0.0; 3], false); rings * COLUMNS];
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    let rows = rings.div_ceil(threads) * COLUMNS;
    std::thread::scope(|scope| {
        for (n, part) in places.chunks_mut(rows).enumerate() {
            let (shaper, drawn, anchors, at) = (&shaper, &drawn, &anchors, &at);
            scope.spawn(move || {
                for (i, place) in part.iter_mut().enumerate() {
                    let i = n * rows + i;
                    let p = at(i / COLUMNS, i % COLUMNS);
                    *place = one(shaper, drawn, anchors, file, p);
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
                    made.colours.push(colour);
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
    drawn: &Grid,
    anchors: &[Anchor],
    file: &Distance,
    p: Vec2,
) -> (Vec3, [f32; 3], bool) {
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
    if let Some(z) = drawn.at(p) {
        // Under the area's own ground, deeper the farther inside.
        let z = z - 0.25 - 0.08 * near;
        return (p.extend(z), shaper.land.colour, near < file.edge.overlap_m);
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
        for (i, value) in values.iter_mut().enumerate() {
            let at = drawn.middle(i);
            let beside = [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::NEG_X, Vec2::NEG_Y];
            let walked = (beside.iter()).any(|way| ground.walk_grid.at(at + *way * 5.0).is_some());
            if !walked {
                *value += kjk_game::dunes::plain_rise(flow, at);
            }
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
    pub fn new(land: &'a Land, ground: &Ground) -> Shaper<'a> {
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
        }
    }

    /// The land's height and colour where nothing holds it.
    pub fn at(&self, p: Vec2) -> (f32, [f32; 3]) {
        let from_edge = p.distance(self.middle) - self.edge_m;
        let seed = self.land.seed;
        // The plain itself rolls a little.
        let mut z = self.land.base_m + 6.0 * (noise(p / 900.0, seed) - 0.5);
        let mut colour = self.land.colour;
        for (n, shape) in self.land.shapes.iter().enumerate() {
            let [from, to] = shape.from_m;
            let grow = (to - from) * 0.15;
            let here =
                smooth((from_edge - from) / grow.max(1.0) + if from <= 0.0 { 1.0 } else { 0.0 })
                    * smooth(
                        (to - from_edge) / grow.max(1.0)
                            + if to >= self.land.reach_m { 1.0 } else { 0.0 },
                    );
            if here <= 0.0 {
                continue;
            }
            let seed = seed.wrapping_add(17 * (n as u32 + 1));
            match shape.kind {
                ShapeKind::Dunes => z += here * dunes(shape, p, seed),
                ShapeKind::Ridges => {
                    let (height, rock) = ridges(shape, p, seed);
                    z += here * height;
                    if let Some(stone) = shape.colour {
                        let rock = rock * here;
                        colour = std::array::from_fn(|i| colour[i] + (stone[i] - colour[i]) * rock);
                    }
                }
            }
        }
        (z, colour)
    }
}

/// Long dunes across the wind: a gentle back, a sharp crest that wanders,
/// and a steep lee face. No two stand equally high.
fn dunes(shape: &Shape, p: Vec2, seed: u32) -> f32 {
    let flow = Vec2::from_array(shape.wind).normalize_or(Vec2::X);
    let length = shape.length_m[0] + (shape.length_m[1] - shape.length_m[0]) * 0.5;
    let uneven = (shape.length_m[1] - shape.length_m[0]) / length;
    let across = flow.perp_dot(p);
    let run = flow.dot(p)
        + length * (0.35 + 0.6 * uneven) * (noise(p / (length * 2.3), seed) - 0.5) * 2.0
        + length * 0.16 * (noise(p / (length * 0.75), seed + 1) - 0.5) * 2.0;
    let row = (run / length).floor();
    let phase = run / length - row;
    const CREST: f32 = 0.80;
    let ridge = if phase < CREST {
        let t = phase / CREST;
        t * t * (1.6 - 0.6 * t)
    } else {
        (1.0 - phase) / (1.0 - CREST)
    };
    // A row's height rises and falls along it, so its crest breaks up into
    // single dunes. Both rows beside a trough reach 0 there.
    let along = noise(Vec2::new(across / (length * 1.7), row * 7.31), seed + 2);
    let along = smooth((along - 0.18) / 0.6);
    let tall = noise(p / (length * 3.1), seed + 3);
    let height = shape.height_m[0] + (shape.height_m[1] - shape.height_m[0]) * tall;
    height * ridge * (0.12 + 0.88 * along)
}

/// Low rock with steep sides and a broken top, and how much of the place is
/// rock.
fn ridges(shape: &Shape, p: Vec2, seed: u32) -> (f32, f32) {
    let length = (shape.length_m[0] + shape.length_m[1]) * 0.5;
    let wide = noise(p / length, seed) * 0.6
        + noise(p / (length * 0.37), seed + 1) * 0.28
        + noise(p / (length * 0.13), seed + 2) * 0.12;
    let step = smooth((wide - 0.40) / 0.10);
    let top = noise(p / (length * 0.5), seed + 3);
    let height = shape.height_m[0] + (shape.height_m[1] - shape.height_m[0]) * top;
    (height * step, smooth((wide - 0.38) / 0.06))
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
