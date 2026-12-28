//! The prints of creatures that a mod describes (`creature_file`), in an
//! area whose sand is traced (`sand_relief`).
//!
//! A foot has landed when it stops over the ground at its own lowest height
//! ([`Track`]). Its sole is then pressed into the sand ([`Shape`]): the walls
//! fall in to the slope at which loose sand stands, and a part of the sand that
//! was in the hole makes a rim.
//!
//! The prints lie in square tiles over the area ([`PrintMap`]), which exist
//! only where a creature walked. A texel holds how far the sand is moved and
//! how much of the wind's ripples is gone. The shaders read the tiles
//! (`sand_relief.wesl`), and the feet of characters stand on the same ones.
//! The walkmesh stays flat.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, OnceLock};

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResource;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy::tasks::{ComputeTaskPool, TaskPool};

use crate::creature_file::{CreatureFile, Foot, Step};
use crate::ground_stamps::half_pair;

/// The tiles' texels, and the number of the tile at each place over the area.
pub const PRINT_TILES: Handle<Image> = uuid_handle!("5d0f3c1a-7b52-4c86-9f3e-2f9f52b1c701");
pub const PRINT_INDEX: Handle<Image> = uuid_handle!("5d0f3c1a-7b52-4c86-9f3e-2f9f52b1c702");

/// A tile's side in metres and in texels, and the texels of its neighbours
/// that it repeats on each side. `sand_relief.wesl` has the same numbers.
pub const TILE_M: f32 = 4.0;
pub const TILE_SIDE: usize = 256;
pub const TILE_EDGE: usize = 2;
/// How many tiles the picture of them holds along a side.
pub const TILES_ACROSS: usize = 12;
/// The index's cells along a side. It repeats past them.
pub const INDEX_SIDE: usize = 256;
const TILES: usize = TILES_ACROSS * TILES_ACROSS;
const TEXEL_M: f32 = TILE_M / (TILE_SIDE - 2 * TILE_EDGE) as f32;

/// The rise over run at which the walls of a fresh print stand, about 40
/// degrees. Trodden sand holds a little more than loose sand.
const REPOSE: f32 = 0.84;
/// The share of the sand from the hole that ends up in the rim. The rest is
/// pressed together.
const RIM_SHARE: f32 = 0.35;
/// How far apart in depth two prints of one foot may be and share a shape, as
/// a share of the depth.
const DEPTH_STEP: f32 = 0.12;
/// The different edges that the prints of one foot take in turn.
const VARIANTS: u32 = 5;
/// How much more of a print the wind has filled when it is drawn again.
const FILL_STEP: f32 = 0.004;
/// How many prints are drawn again in one frame, at most.
const FILLS_A_FRAME: usize = 4;
/// The rise over run of the sand that the wind drops into a hole.
const DRIFT_SLOPE: f32 = 0.55;

fn smooth(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn soft_min(a: f32, b: f32, width: f32) -> f32 {
    let t = (width - (a - b).abs()).max(0.0);
    a.min(b) - 0.25 * t * t / width
}

fn soft_max(a: f32, b: f32, width: f32) -> f32 {
    -soft_min(-a, -b, width)
}

/// Smooth noise from 0 to 1.
fn noise(p: Vec2, seed: u32) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let u = f * f * (3.0 - 2.0 * f);
    let hash = |x: i32, y: i32| {
        let mut v = (x as u32).wrapping_mul(1597334677)
            ^ (y as u32).wrapping_mul(3812015801)
            ^ seed.wrapping_mul(2654435761);
        v = (v ^ (v >> 16)).wrapping_mul(2246822519);
        v = (v ^ (v >> 13)).wrapping_mul(3266489917);
        (v ^ (v >> 16)) as f32 / u32::MAX as f32
    };
    let (x, y) = (cell.x as i32, cell.y as i32);
    let low = hash(x, y) * (1.0 - u.x) + hash(x + 1, y) * u.x;
    let top = hash(x, y + 1) * (1.0 - u.x) + hash(x + 1, y + 1) * u.x;
    low * (1.0 - u.y) + top * u.y
}

/// One sole pressed into loose sand, seen from above, its middle at 0 and its
/// front toward +Y.
pub struct Shape {
    side: usize,
    half_m: f32,
    texel_m: f32,
    /// For each texel: the surface of the hole in metres over the resting
    /// sand, which goes on rising outside it, the height of the rim, and how
    /// much of the ripples is gone.
    texels: Vec<[f32; 3]>,
    pub deepest_m: f32,
}

impl Shape {
    pub fn press(foot: &Foot, depth_m: f32, seed: u32) -> Shape {
        let width_m = (1.2 * depth_m).clamp(0.02, 0.35);
        let half_m = 0.5 * foot.size_m + depth_m / REPOSE * 1.6 + 2.6 * width_m;
        let texel_m = TEXEL_M.min(foot.size_m / 24.0);
        let side = (2.0 * half_m / texel_m).ceil() as usize + 1;
        let place =
            |i: usize| Vec2::new((i % side) as f32, (i / side) as f32) * texel_m - Vec2::splat(half_m);
        let wide = 2.0 / foot.size_m.max(0.2);
        // The floor of the hole, then its walls: every point lies at most as
        // high over its neighbours as loose sand stands.
        let mut pit: Vec<f32> = (0..side * side)
            .map(|i| {
                let mut at = place(i) / (0.5 * foot.size_m);
                if foot.mirror {
                    at.x = -at.x;
                }
                let press = foot.sole.at(at);
                if press < 0.04 { f32::MAX } else { -depth_m * press }
            })
            .collect();
        let steep: Vec<f32> = (0..side * side)
            .map(|i| {
                let p = place(i);
                // Here and there the wall gave way and ran out into the hole.
                let slid = smooth(0.58, 0.76, noise(p * wide * 1.6, seed ^ 21));
                let steep = 0.76 + 0.24 * noise(p * wide, seed) + 0.10 * noise(p * wide * 4.0, seed ^ 7);
                REPOSE * steep * (1.0 - 0.48 * slid)
            })
            .collect();
        const AROUND: [(i32, i32); 8] = [
            (-1, 0),
            (-1, -1),
            (0, -1),
            (1, -1),
            (-2, -1),
            (-1, -2),
            (1, -2),
            (2, -1),
        ];
        for _ in 0..2 {
            for back in [false, true] {
                for n in 0..side * side {
                    let i = if back { side * side - 1 - n } else { n };
                    let (x, y) = ((i % side) as i32, (i / side) as i32);
                    let mut low = pit[i];
                    for (dx, dy) in AROUND {
                        let (dx, dy) = if back { (-dx, -dy) } else { (dx, dy) };
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0 || ny < 0 || nx >= side as i32 || ny >= side as i32 {
                            continue;
                        }
                        let from = pit[ny as usize * side + nx as usize];
                        let run = ((dx * dx + dy * dy) as f32).sqrt() * texel_m;
                        low = low.min(from + run * steep[i]);
                    }
                    pit[i] = low;
                }
            }
        }
        // Loose sand keeps no sharp edge at the foot of a wall.
        let mut row = vec![0.0; side];
        for _ in 0..2 {
            for y in 0..side {
                row.copy_from_slice(&pit[y * side..(y + 1) * side]);
                for x in 1..side - 1 {
                    pit[y * side + x] = 0.25 * (row[x - 1] + 2.0 * row[x] + row[x + 1]);
                }
            }
            for x in 0..side {
                for y in 0..side {
                    row[y] = pit[y * side + x];
                }
                for y in 1..side - 1 {
                    pit[y * side + x] = 0.25 * (row[y - 1] + 2.0 * row[y] + row[y + 1]);
                }
            }
        }
        let cell = texel_m * texel_m;
        let dug: f32 = pit.iter().map(|&z| (-z).max(0.0) * cell).sum();
        let edge = (0..side * side - side)
            .filter(|&i| (pit[i] < 0.0) != (pit[i + 1] < 0.0) || (pit[i] < 0.0) != (pit[i + side] < 0.0))
            .count() as f32
            * texel_m;
        let high = (RIM_SHARE * dug / edge.max(texel_m) / (0.886 * width_m))
            .min(0.35 * depth_m)
            .min(0.8 * REPOSE * width_m);
        let texels = pit
            .iter()
            .enumerate()
            .map(|(i, &z)| {
                let p = place(i);
                let rough = noise(p * wide * 1.3, seed ^ 31);
                let out = z / REPOSE;
                let bank = (out / width_m).max(0.0);
                let fresh = 1.0 - smooth(0.9, 2.3, bank + 1.1 * (rough - 0.5));
                let lumps = (noise(p * 6.0 / (10.0 * depth_m).clamp(0.3, 1.5), seed ^ 5) - 0.5)
                    + 0.4 * (noise(p * 17.0 / (10.0 * depth_m).clamp(0.3, 1.5), seed ^ 9) - 0.5);
                let lumps = 0.09 * depth_m * lumps * fresh;
                // The foot pushes most of the sand ahead of it, in heaps.
                let ahead = smooth(-0.3, 0.7, p.y / (0.5 * foot.size_m));
                let heap = 0.1 + 1.9 * smooth(0.2, 0.85, rough);
                let rim = high * heap * (0.6 + 0.9 * ahead) * (-bank * bank).exp();
                // The rim ends before the picture of the print does.
                let ends = 1.0 - smooth(0.9, 0.99, p.length() / half_m);
                [z + 0.6 * lumps, (rim + lumps) * ends, fresh * ends]
            })
            .collect();
        Shape {
            side,
            half_m,
            texel_m,
            texels,
            deepest_m: depth_m,
        }
    }

    /// The three numbers at `p`, metres to the right and ahead of the middle.
    fn at(&self, p: Vec2) -> Option<[f32; 3]> {
        let at = (p + Vec2::splat(self.half_m)) / self.texel_m;
        let c = at.floor();
        let most = (self.side - 2) as f32;
        if c.x < 0.0 || c.y < 0.0 || c.x > most || c.y > most {
            return None;
        }
        let f = at - c;
        let i = c.y as usize * self.side + c.x as usize;
        let [a, b, d, e] = [i, i + 1, i + self.side, i + self.side + 1].map(|i| self.texels[i]);
        Some(std::array::from_fn(|k| {
            (a[k] * (1.0 - f.x) + b[k] * f.x) * (1.0 - f.y) + (d[k] * (1.0 - f.x) + e[k] * f.x) * f.y
        }))
    }
}

/// A print in the ground.
struct Print {
    at: Vec2,
    forward: Vec2,
    shape: Arc<Shape>,
    /// How far the wind has filled it, as it counts and as it is drawn.
    filled: f32,
    drawn: f32,
    /// How the wind's sand crosses it, once the wind has begun.
    drifts: OnceLock<Drifts>,
    /// The seconds in which the wind fills it, or infinite.
    lasts_s: f32,
}

impl Print {
    /// The tiles it touches.
    fn cells(&self) -> impl Iterator<Item = IVec2> + use<> {
        let reach = self.shape.half_m * std::f32::consts::SQRT_2 + TEXEL_M * TILE_EDGE as f32;
        let lo = ((self.at - reach) / TILE_M).floor().as_ivec2();
        let hi = ((self.at + reach) / TILE_M).floor().as_ivec2();
        (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| IVec2::new(x, y)))
    }
}

/// How the wind's sand crosses the holes of one print. Every toe is a hole of
/// its own: the sand slides down its wall on the side that the wind comes
/// from, and its bank then creeps over to the far wall.
struct Drifts {
    side: usize,
    half_m: f32,
    cell_m: f32,
    /// For each cell: how far it lies from the hole's wall up the wind, and
    /// how long the hole is there along the wind, in metres.
    cells: Vec<[f32; 2]>,
}

impl Drifts {
    /// `wind` is of length 1, to the print's right and ahead.
    fn new(shape: &Shape, wind: Vec2) -> Drifts {
        let cell_m = 3.0 * shape.texel_m;
        let side = (2.0 * shape.half_m / cell_m).ceil() as usize + 1;
        let place = |x: usize, y: usize| Vec2::new(x as f32, y as f32) * cell_m - shape.half_m;
        let is_hole = |p: Vec2| shape.at(p).is_some_and(|[pit, ..]| pit < -0.06 * shape.deepest_m);
        let to_wall = |p: Vec2, way: Vec2| {
            let steps = (1..2 * side).take_while(|&n| is_hole(p + way * (n as f32 * cell_m)));
            (steps.count() as f32 + 0.5) * cell_m
        };
        let mut cells: Vec<Option<[f32; 2]>> = (0..side * side)
            .map(|i| {
                let p = place(i % side, i / side);
                is_hole(p).then(|| {
                    let up = to_wall(p, -wind);
                    [up, up + to_wall(p, wind)]
                })
            })
            .collect();
        // Neighbouring lines of one hole differ in length. The bank's edge
        // runs smoothly over them, and a little past the walls.
        for _ in 0..3 {
            let old = cells.clone();
            for (i, cell) in cells.iter_mut().enumerate() {
                let (x, y) = (i % side, i / side);
                let (mut sum, mut count) = ([0.0; 2], 0.0);
                for ny in y.saturating_sub(1)..=(y + 1).min(side - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(side - 1) {
                        if let Some(near) = old[ny * side + nx] {
                            sum = [sum[0] + near[0], sum[1] + near[1]];
                            count += 1.0;
                        }
                    }
                }
                *cell = (count > 0.0).then(|| sum.map(|v| v / count));
            }
        }
        Drifts {
            side,
            half_m: shape.half_m,
            cell_m,
            cells: cells.into_iter().map(|cell| cell.unwrap_or([0.0, cell_m])).collect(),
        }
    }

    /// The height of the wind's sand at `p` once `filled` of the way is done,
    /// over the resting sand. `deepest_m` is the hole's depth.
    fn height(&self, p: Vec2, filled: f32, deepest_m: f32) -> f32 {
        let at = ((p + self.half_m) / self.cell_m).clamp(Vec2::ZERO, Vec2::splat(self.side as f32 - 1.001));
        let (c, f) = (at.floor(), at.fract());
        let i = c.y as usize * self.side + c.x as usize;
        let [a, b, d, e] = [i, i + 1, i + self.side, i + self.side + 1].map(|i| self.cells[i]);
        let [up, long] = [0, 1].map(|k| {
            (a[k] * (1.0 - f.x) + b[k] * f.x) * (1.0 - f.y) + (d[k] * (1.0 - f.x) + e[k] * f.x) * f.y
        });
        // The bank's face reaches this far ahead of its edge.
        let face = deepest_m / DRIFT_SLOPE;
        let edge = (long + face) * filled - face;
        DRIFT_SLOPE * (edge - up)
    }
}

#[derive(Clone)]
struct Tile {
    cell: IVec2,
    /// How far the sand is moved, in metres, and how much of the ripples is
    /// gone.
    texels: Vec<[f32; 2]>,
}

impl Tile {
    fn place(&self, x: usize, y: usize) -> Vec2 {
        self.cell.as_vec2() * TILE_M
            + (Vec2::new(x as f32, y as f32) + 0.5 - TILE_EDGE as f32) * TEXEL_M
    }

    /// Draws `print`, which the wind that blows to `wind` fills (`Drifts`).
    fn draw(&mut self, print: &Print, wind: Vec2) {
        let reach = print.shape.half_m * std::f32::consts::SQRT_2;
        let corner = self.place(0, 0);
        let bound = |v: f32| (v / TEXEL_M).clamp(0.0, TILE_SIDE as f32 - 1.0) as usize;
        let lo = print.at - reach - corner;
        let hi = print.at + reach - corner + TEXEL_M;
        if hi.min_element() < 0.0 || lo.max_element() > TILE_SIDE as f32 * TEXEL_M {
            return;
        }
        let right = -print.forward.perp();
        let drifts = (print.drawn > 0.0).then(|| {
            let wind = Vec2::new(wind.dot(right), wind.dot(print.forward));
            print.drifts.get_or_init(|| Drifts::new(&print.shape, wind))
        });
        // The wind wears the rim down all the while. New ripples cross the
        // print once its holes are nearly full.
        let rims = 1.0 - smooth(0.0, 0.9, print.drawn);
        let bare = 1.0 - smooth(0.7, 1.0, print.drawn);
        let width = (0.2 * print.shape.deepest_m).clamp(0.004, 0.04);
        for y in bound(lo.y)..=bound(hi.y) {
            for x in bound(lo.x)..=bound(hi.x) {
                let delta = self.place(x, y) - print.at;
                let local = Vec2::new(delta.dot(right), delta.dot(print.forward));
                let Some([pit, rim, fresh]) = print.shape.at(local) else {
                    continue;
                };
                if fresh <= 0.0 {
                    continue;
                }
                let texel = &mut self.texels[y * TILE_SIDE + x];
                // The sand of a full hole ends `width` over the resting sand,
                // where `soft_min` below meets it without a step.
                let pit = drifts.map_or(pit, |drifts| {
                    let sand = drifts.height(local, print.drawn, print.shape.deepest_m);
                    soft_max(pit, sand.min(width), 0.02)
                });
                // The foot levels what lay under it, also an older hole.
                let moved = soft_min(texel[0] + rim * rims, pit, width);
                let moved = moved + (pit - moved) * smooth(0.0, 0.25 * print.shape.deepest_m, -pit);
                texel[0] += (moved - texel[0]) * smooth(0.0, 0.15, fresh) * bare;
                texel[1] = texel[1].max(fresh * bare);
            }
        }
    }

    fn packed(&self) -> Vec<u8> {
        (self.texels.iter())
            .flat_map(|t| half_pair(t[0], t[1]).to_le_bytes())
            .collect()
    }
}

/// The prints of an area's creatures as they lie in the ground.
#[derive(Clone, Default)]
pub struct PrintMap {
    tiles: Vec<Arc<Tile>>,
    slots: BTreeMap<(i32, i32), usize>,
}

impl std::fmt::Debug for PrintMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PrintMap({} tiles)", self.tiles.len())
    }
}

impl PrintMap {
    /// How far a print moves the sand at `at` (game X and Y), in metres, and
    /// how much of the ripples is gone there.
    pub fn at(&self, at: Vec2) -> Option<[f32; 2]> {
        let cell = (at / TILE_M).floor();
        let tile = &self.tiles[*self.slots.get(&(cell.x as i32, cell.y as i32))?];
        let p = (at - cell * TILE_M) / TEXEL_M + TILE_EDGE as f32 - 0.5;
        let c = p.floor();
        let f = p - c;
        let i = c.y as usize * TILE_SIDE + c.x as usize;
        let [a, b, d, e] = [i, i + 1, i + TILE_SIDE, i + TILE_SIDE + 1].map(|i| tile.texels[i]);
        Some(std::array::from_fn(|k| {
            (a[k] * (1.0 - f.x) + b[k] * f.x) * (1.0 - f.y) + (d[k] * (1.0 - f.x) + e[k] * f.x) * f.y
        }))
    }
}

/// What the graphics card has to change this frame.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct PrintUploads {
    /// The index's cells that changed, with the number of their tile in the
    /// low 8 bits and over it the height of its floor (`floor_bits`).
    pub index: Vec<([u32; 2], u32)>,
    /// The tiles that changed, by their number less one.
    pub tiles: Vec<(usize, Arc<Vec<u8>>)>,
    /// Counts the frames that changed something.
    pub frame: u32,
    /// Counts up each time the area changes and the index starts empty.
    pub area: u32,
}

/// The prints of creatures as they lie now, for the feet to stand in, and the
/// places where a foot has just come down, which end the boots' prints there.
#[derive(Resource, Clone, Default)]
pub struct CreaturePrintsNow {
    pub map: Option<Arc<PrintMap>>,
    pub crushed: Vec<(Vec2, f32)>,
}

/// A foot's shapes by the foot's address, its depth's step and its edge.
type Shapes = BTreeMap<(usize, i32, u32), Arc<Shape>>;

/// Every print in the area and the tiles they lie in.
#[derive(Default)]
pub struct Prints {
    map: Arc<PrintMap>,
    /// Each tile's prints, oldest first, by number.
    inside: Vec<Vec<u64>>,
    /// The tiles in the order in which they were last stepped in.
    order: VecDeque<usize>,
    prints: BTreeMap<u64, Print>,
    next: u64,
    shapes: Shapes,
    /// The way the wind blows, of length 1.
    wind: Vec2,
}

/// The height `z` of a tile's floor in the index, in steps of 0.1 m from 1000 m
/// under zero. `deep_tile` in `sand_relief.wesl` reads it.
fn floor_bits(z: f32) -> u32 {
    ((z + 1000.0) * 10.0).round().clamp(0.0, 65535.0) as u32
}

fn index_of(cell: IVec2) -> [u32; 2] {
    let side = INDEX_SIDE as i32;
    [cell.x.rem_euclid(side) as u32, cell.y.rem_euclid(side) as u32]
}

impl Prints {
    pub fn map(&self) -> Option<Arc<PrintMap>> {
        (!self.map.tiles.is_empty()).then(|| self.map.clone())
    }

    /// Presses `foot` of `file` at `at` on the floor at the height `z`,
    /// pointing to `forward`, into sand of the softness `soft`. The depth in metres.
    #[allow(clippy::too_many_arguments)]
    pub fn press(
        &mut self,
        file: &CreatureFile,
        foot: &Foot,
        step: Step,
        at: Vec2,
        z: f32,
        forward: Vec2,
        soft: f32,
        lasts_s: f32,
        uploads: &mut PrintUploads,
    ) -> f32 {
        let depth = (file.depth_m(foot, step) * soft).min(0.40);
        if depth < 0.004 {
            return 0.0;
        }
        self.next += 1;
        let level = (depth.ln() / DEPTH_STEP).round() as i32;
        let variant = (self.next % u64::from(VARIANTS)) as u32;
        let key = (std::ptr::from_ref(foot) as usize, level, variant);
        let shape = self
            .shapes
            .entry(key)
            .or_insert_with(|| {
                let depth = (level as f32 * DEPTH_STEP).exp();
                Arc::new(Shape::press(foot, depth, variant * 977 + 13))
            })
            .clone();
        let print = Print {
            at,
            forward,
            shape,
            filled: 0.0,
            drawn: 0.0,
            drifts: OnceLock::new(),
            lasts_s,
        };
        let mut changed = Vec::new();
        for cell in print.cells() {
            let slot = self.tile(cell, z, uploads);
            self.order.retain(|&s| s != slot);
            self.order.push_back(slot);
            Arc::make_mut(&mut Arc::make_mut(&mut self.map).tiles[slot]).draw(&print, self.wind);
            self.inside[slot].push(self.next);
            changed.push(slot);
        }
        self.prints.insert(self.next, print);
        for slot in changed {
            self.send(slot, uploads);
        }
        depth
    }

    /// The number less one of the tile at `cell`. When none is free, the one
    /// that was not stepped in for the longest time gives way.
    fn tile(&mut self, cell: IVec2, z: f32, uploads: &mut PrintUploads) -> usize {
        let map = Arc::make_mut(&mut self.map);
        if let Some(&slot) = map.slots.get(&(cell.x, cell.y)) {
            return slot;
        }
        let tile = Arc::new(Tile {
            cell,
            texels: vec![[0.0; 2]; TILE_SIDE * TILE_SIDE],
        });
        let slot = if map.tiles.len() < TILES {
            map.tiles.push(tile);
            self.inside.push(Vec::new());
            map.tiles.len() - 1
        } else {
            let slot = self.order.pop_front().expect("every tile is in the order");
            let old = map.tiles[slot].cell;
            map.slots.remove(&(old.x, old.y));
            uploads.index.push((index_of(old), 0));
            map.tiles[slot] = tile;
            let left = std::mem::take(&mut self.inside[slot]);
            for id in left {
                if !self.inside.iter().any(|ids| ids.contains(&id)) {
                    self.prints.remove(&id);
                }
            }
            slot
        };
        map.slots.insert((cell.x, cell.y), slot);
        uploads.index.push((index_of(cell), (slot as u32 + 1) | (floor_bits(z) << 8)));
        slot
    }

    fn send(&self, slot: usize, uploads: &mut PrintUploads) {
        let texels = Arc::new(self.map.tiles[slot].packed());
        uploads.tiles.retain(|(s, _)| *s != slot);
        uploads.tiles.push((slot, texels));
    }

    /// The wind, which blows to `wind`, fills the prints for `seconds`.
    /// `blows` is how hard it blows at a place against its mean. The prints
    /// that changed most as seen from `eye` are drawn again, each in all its
    /// tiles at once, so that no edge shows between them.
    pub fn fill(
        &mut self,
        seconds: f32,
        wind: Vec2,
        eye: Vec2,
        blows: impl Fn(Vec2) -> f32,
        uploads: &mut PrintUploads,
    ) {
        self.wind = wind.normalize_or(Vec2::X);
        let mut late = Vec::new();
        for (&id, print) in &mut self.prints {
            if print.lasts_s.is_infinite() {
                continue;
            }
            print.filled = (print.filled + seconds / print.lasts_s * blows(print.at)).min(1.0);
            let behind = print.filled - print.drawn;
            if behind >= FILL_STEP || print.filled >= 1.0 {
                late.push((behind.max(FILL_STEP) / (3.0 + print.at.distance(eye)), id));
            }
        }
        late.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut slots = BTreeSet::new();
        for (_, id) in late.into_iter().take(FILLS_A_FRAME) {
            let print = self.prints.get_mut(&id).expect("its number was just read");
            print.drawn = print.filled;
            slots.extend(print.cells().filter_map(|c| self.map.slots.get(&(c.x, c.y))));
            if print.filled >= 1.0 {
                self.prints.remove(&id);
                for ids in &mut self.inside {
                    ids.retain(|&i| i != id);
                }
            }
        }
        if slots.is_empty() {
            return;
        }
        let this = &*self;
        let drawn = ComputeTaskPool::get_or_init(TaskPool::default).scope(|scope| {
            for &slot in &slots {
                scope.spawn(async move { (slot, this.drawn(slot)) });
            }
        });
        let map = Arc::make_mut(&mut self.map);
        for (slot, tile) in drawn {
            map.tiles[slot] = Arc::new(tile);
        }
        for slot in slots {
            self.send(slot, uploads);
        }
    }

    /// The tile `slot` with its prints as they are now.
    fn drawn(&self, slot: usize) -> Tile {
        let mut tile = Tile {
            cell: self.map.tiles[slot].cell,
            texels: vec![[0.0; 2]; TILE_SIDE * TILE_SIDE],
        };
        for print in self.inside[slot].iter().filter_map(|id| self.prints.get(id)) {
            tile.draw(print, self.wind);
        }
        tile
    }
}

/// A described creature as one frame draws it.
pub struct Stepper {
    pub file: Arc<CreatureFile>,
    /// Where the body stands on the walkmesh, in game space.
    pub at: Vec3,
    pub grounded: bool,
    pub run: bool,
    /// Each foot, in the order of the file's bones: which table it is from,
    /// the middle of its sole and the way it points.
    pub feet: Vec<(usize, Vec3, Vec2)>,
}

/// A foot that has landed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landed {
    pub table: usize,
    pub at: Vec2,
    pub forward: Vec2,
    pub step: Step,
    /// Whether the foot already stood there when it was first seen.
    pub stood: bool,
}

/// One foot over time.
#[derive(Clone, Copy)]
struct Swing {
    last: Vec2,
    /// The lowest it has been over the ground, which slowly rises again so
    /// that another animation can set its own.
    low: f32,
    down: bool,
    /// Whether it was ever seen off the ground.
    lifted: bool,
    printed: Option<Vec2>,
}

/// A creature's feet over time.
#[derive(Default)]
pub struct Track {
    feet: Vec<Swing>,
    airborne: bool,
}

impl Track {
    /// The feet that landed in the last `seconds`.
    pub fn walk(&mut self, body: &Stepper, seconds: f32) -> Vec<Landed> {
        let mut landed = Vec::new();
        let fell = self.airborne && body.grounded;
        self.airborne = !body.grounded;
        if self.feet.len() != body.feet.len() {
            self.feet = (body.feet.iter())
                .map(|(_, at, _)| Swing {
                    last: at.truncate(),
                    low: at.z - body.at.z,
                    down: false,
                    lifted: false,
                    printed: None,
                })
                .collect();
            return landed;
        }
        for (swing, &(table, at, forward)) in self.feet.iter_mut().zip(&body.feet) {
            let size = body.file.feet[table].size_m;
            let height = at.z - body.at.z;
            let went = at.truncate().distance(swing.last);
            swing.last = at.truncate();
            if seconds <= 0.0 || !body.grounded {
                swing.down &= body.grounded;
                continue;
            }
            // A body that is put elsewhere takes no step.
            if went > 3.0 + size {
                swing.down = false;
                continue;
            }
            let speed = went / seconds;
            swing.low = (swing.low + 0.05 * size * seconds).min(height);
            let still = speed < 0.5 + 0.35 * size;
            let low = height < swing.low + 0.03 + 0.05 * size;
            if swing.down {
                // It lifts once it is clearly off the ground or on its way.
                swing.down = height < swing.low + 0.06 + 0.10 * size && speed < 1.0 + 0.9 * size;
                continue;
            }
            if !(still && low) {
                swing.lifted = true;
                continue;
            }
            swing.down = true;
            let near = swing.printed.is_some_and(|p| p.distance(at.truncate()) < 0.2 * size);
            if near && !fell {
                continue;
            }
            let stood = swing.printed.is_none() && !swing.lifted;
            swing.printed = Some(at.truncate());
            landed.push(Landed {
                table,
                at: at.truncate(),
                forward,
                stood,
                step: match (fell, body.run) {
                    (true, _) => Step::Landing,
                    (_, true) => Step::Run,
                    _ => Step::Walk,
                },
            });
        }
        landed
    }
}

/// Follows the feet of the described creatures that are drawn, and presses
/// their prints where the area has traced sand.
#[derive(Default)]
pub(crate) struct Area {
    of: crate::ground::Uploaded<crate::ground::AreaGround>,
    tracks: BTreeMap<sim::SimId, Track>,
    prints: Prints,
    wind: crate::area_wind::AreaWind,
}

#[allow(clippy::too_many_arguments)]
fn update(
    primary: crate::scene::PrimaryScene,
    view: Option<Res<crate::play_view::View>>,
    time: Res<Time>,
    gusts: Option<Res<crate::sand_gust::SandGustNow>>,
    eyes: Query<&GlobalTransform, crate::scene_view::SceneCamera>,
    mut area: Local<Area>,
    mut now: ResMut<CreaturePrintsNow>,
    mut uploads: ResMut<PrintUploads>,
    mut assets: ResMut<Assets<Image>>,
    (mut shakes, held): (
        ResMut<crate::ground_shake::GroundShakes>,
        Res<console::AnimationTime>,
    ),
) {
    let scene = primary.get();
    let ground = scene.and_then(|s| s.ground.as_ref());
    if area.of.renew(ground) || view.as_ref().is_some_and(|v| v.is_added()) {
        *area = Area {
            of: std::mem::take(&mut area.of),
            wind: scene.map_or_else(Default::default, crate::footprints::long_gusts),
            ..Default::default()
        };
        *now = CreaturePrintsNow::default();
        *uploads = PrintUploads {
            area: uploads.area.wrapping_add(1),
            ..Default::default()
        };
        let there = ground.is_some_and(|g| g.ground.sand.is_some())
            && scene.is_some_and(|s| !s.creature_files.is_empty());
        for (handle, image) in images(there) {
            crate::video_memory::replace_shared(&mut assets, &handle, image);
        }
    }
    if !now.crushed.is_empty() {
        now.crushed.clear();
    }
    let Some(view) = view else { return };
    let sand = ground.filter(|g| g.ground.sand.is_some());
    let steppers = &view.cast.steppers;
    if steppers.is_empty() && area.prints.prints.is_empty() {
        return;
    }
    let mut changes = PrintUploads::default();
    let area = &mut *area;
    let clock = crate::scene::animation_seconds(&time, &held);
    for (&id, body) in steppers {
        for foot in area.tracks.entry(id).or_default().walk(body, time.delta_secs()) {
            if !foot.stood {
                shakes.step(
                    foot.at.extend(body.at.z),
                    body.file.weight_kg,
                    body.file.step_shake,
                    foot.step.harder(),
                    clock,
                );
            }
            let Some(g) = sand else { continue };
            let place = |at| crate::ground_query::ground_at(g, at, 0.0);
            // A large foot may stand beside the walkable ground.
            let Some(here) = place(foot.at).or_else(|| place(body.at.truncate())) else {
                continue;
            };
            let lasts_s = match body.file.fill_minutes {
                Some(0.0) => f32::INFINITY,
                Some(minutes) => minutes * 60.0,
                None => crate::footprints::lasts_s(g, foot.at),
            };
            let table = &body.file.feet[foot.table];
            let depth = area.prints.press(
                &body.file, table, foot.step, foot.at, body.at.z, foot.forward, here.soft, lasts_s, &mut changes,
            );
            if depth > 0.0 {
                now.crushed.push((foot.at, 0.4 * table.size_m));
            }
            if std::env::var_os("KJK_TRACE_FOOTPRINTS").is_some() {
                info!(
                    "foot {} of {id:?} at {} facing {} {:?} depth {depth:.3}",
                    foot.table, foot.at, foot.forward, foot.step
                );
            }
        }
    }
    let seconds = time.elapsed_secs_wrapped();
    let gust = gusts.and_then(|gusts| gusts.0);
    let wind = area.wind;
    let eye = eyes.iter().next().map_or(Vec3::ZERO, |eye| eye.translation());
    area.prints.fill(
        time.delta_secs(),
        gust.map_or(wind.wind, |(gust, _)| gust.wind),
        Vec2::new(eye.x, -eye.z),
        |at| crate::footprints::fills(gust, &wind, at, seconds),
        &mut changes,
    );
    if !changes.index.is_empty() || !changes.tiles.is_empty() {
        now.map = area.prints.map();
        *uploads = PrintUploads {
            frame: uploads.frame.wrapping_add(1),
            area: uploads.area,
            ..changes
        };
    }
}

pub(crate) struct CreaturePrintsPlugin;

impl Plugin for CreaturePrintsPlugin {
    fn build(&self, app: &mut App) {
        for (handle, image) in images(false) {
            let _ = (app.world_mut().resource_mut::<Assets<Image>>()).insert(&handle, image);
        }
        app.init_resource::<CreaturePrintsNow>()
            .init_resource::<PrintUploads>()
            .add_systems(PostUpdate, update.before(crate::footprints::update));
    }
}

/// The tiles' picture and their index, empty. Without creatures each is one
/// texel, and the shaders look no further.
pub fn images(there: bool) -> [(Handle<Image>, Image); 2] {
    let image = |side: usize, format| {
        let side = if there { side as u32 } else { 1 };
        let size = Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        };
        let mut image = Image::new_fill(
            size,
            TextureDimension::D2,
            &[0; 4],
            format,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
        image
    };
    [
        (
            PRINT_TILES,
            image(TILES_ACROSS * TILE_SIDE, TextureFormat::Rg16Float),
        ),
        (PRINT_INDEX, image(INDEX_SIDE, TextureFormat::R32Uint)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creature_file::Sole;

    fn foot(size_m: f32) -> Foot {
        let side = 64;
        let press = (0..side * side)
            .map(|i| {
                let p = Vec2::new((i % side) as f32, (i / side) as f32) / 31.5 - 1.0;
                f32::from(u8::from(p.length() < 0.8))
            })
            .collect();
        Foot {
            bones: vec!["a".into(), "b".into(), "c".into(), "d".into()],
            sole: Arc::new(Sole { side, press }),
            size_m,
            mirror: false,
            turn_deg: 0.0,
            offset_m: Vec2::ZERO,
            with_body: true,
        }
    }

    fn file(size_m: f32) -> CreatureFile {
        CreatureFile {
            weight_kg: 3000.0,
            fill_minutes: None,
            depth: 1.0,
            feet: vec![foot(size_m)],
            step_shake: None,
        }
    }

    fn press(prints: &mut Prints, at: Vec2, uploads: &mut PrintUploads, lasts_s: f32) -> f32 {
        let file = file(1.0);
        prints.press(&file, &file.feet[0], Step::Walk, at, 0.0, Vec2::Y, 1.0, lasts_s, uploads)
    }

    #[test]
    fn no_wall_is_steeper_than_loose_sand() {
        let shape = Shape::press(&foot(1.0), 0.2, 3);
        let steepest = (0..shape.side * (shape.side - 1))
            .filter(|i| i % shape.side < shape.side - 1)
            .map(|i| (shape.texels[i + 1][0] - shape.texels[i][0]).abs() / shape.texel_m)
            .fold(0.0, f32::max);
        assert!(steepest < 1.0, "{steepest}");
        let middle = shape.at(Vec2::ZERO).unwrap();
        assert!((middle[0] + 0.2).abs() < 0.02, "{middle:?}");
    }

    #[test]
    fn a_print_across_two_tiles_has_no_seam() {
        let (mut prints, mut uploads) = (Prints::default(), PrintUploads::default());
        let depth = press(&mut prints, Vec2::new(8.0, 2.0), &mut uploads, f32::INFINITY);
        let map = prints.map().unwrap();
        for i in 0..200 {
            let y = 1.0 + 0.01 * i as f32;
            let [a, b] = [7.9999, 8.0001].map(|x| map.at(Vec2::new(x, y)).unwrap()[0]);
            assert!((a - b).abs() < 0.002, "{a} {b} at {y}");
        }
        assert!((map.at(Vec2::new(8.0, 2.0)).unwrap()[0] + depth).abs() < 0.02);
    }

    #[test]
    fn the_wind_fills_a_print_and_takes_it_away() {
        let (mut prints, mut uploads) = (Prints::default(), PrintUploads::default());
        press(&mut prints, Vec2::new(2.0, 2.0), &mut uploads, 10.0);
        for _ in 0..200 {
            prints.fill(0.1, Vec2::X, Vec2::ZERO, |_| 1.0, &mut uploads);
        }
        assert!(prints.prints.is_empty());
        assert_eq!(prints.map().unwrap().at(Vec2::new(2.0, 2.0)).unwrap(), [0.0; 2]);
    }

    /// Prints across the edges of tiles, in a wind that blows along X.
    #[test]
    fn the_wind_fills_prints_from_its_side_and_shows_no_seam() {
        let (mut prints, mut uploads) = (Prints::default(), PrintUploads::default());
        let at = |i: usize| Vec2::new(8.0 * i as f32 + 8.0, 2.0);
        for i in 0..6 {
            press(&mut prints, at(i), &mut uploads, 10.0);
        }
        let depth = |prints: &Prints, p: Vec2| prints.map().unwrap().at(p).unwrap()[0];
        let fresh = depth(&prints, at(5));
        let mut last = [fresh; 6];
        let [windward, lee] = [-0.25, 0.25].map(|x| Vec2::new(x, 0.0));
        for step in 0..600 {
            prints.fill(1.0 / 60.0, Vec2::X, Vec2::ZERO, |_| 1.0, &mut uploads);
            for (i, last) in last.iter_mut().enumerate() {
                let [a, b] = [-0.0001, 0.0001].map(|x| depth(&prints, at(i) + Vec2::new(x, 0.0)));
                assert!((a - b).abs() < 0.002, "print {i}: {a} {b}");
                // It creeps: no redraw changes the middle by a sixth of its depth.
                assert!((a - *last).abs() < fresh.abs() / 6.0, "print {i}: {last} {a}");
                *last = a;
                let [a, b] = [windward, lee].map(|p| depth(&prints, at(i) + p) / fresh);
                assert!(a < b + 0.05, "print {i} at step {step}: {a} {b}");
                if step == 300 {
                    assert!(a < 0.5 && b > 0.6, "print {i}: {a} {b}");
                }
            }
        }
    }

    #[test]
    fn the_oldest_tile_gives_way() {
        let (mut prints, mut uploads) = (Prints::default(), PrintUploads::default());
        for i in 0..TILES + 20 {
            let at = Vec2::new(i as f32 * TILE_M + 2.0, 2.0);
            press(&mut prints, at, &mut uploads, f32::INFINITY);
        }
        let map = prints.map().unwrap();
        assert!(map.at(Vec2::new(2.0, 2.0)).is_none());
        let last = Vec2::new((TILES + 19) as f32 * TILE_M + 2.0, 2.0);
        assert!(map.at(last).unwrap()[0] < -0.01);
        assert!(prints.prints.len() <= TILES);
    }

    /// Four feet that swing one after the other, each standing for three
    /// quarters of a cycle, over ground whose soles rest at other heights.
    #[test]
    fn every_foot_lands_once_in_a_cycle() {
        let file = Arc::new(file(0.5));
        let mut track = Track::default();
        let mut count = 0;
        let (dt, cycle, stride) = (1.0 / 60.0, 1.5, 1.8);
        for frame in 0..(6.0 * cycle / dt) as usize {
            let time = frame as f32 * dt;
            let feet = (0..4)
                .map(|i| {
                    let phase = time / cycle + 0.25 * i as f32;
                    let swing = ((phase.fract() - 0.75) / 0.25).max(0.0);
                    let x = (phase.floor() + smooth(0.0, 1.0, swing) - 0.25 * i as f32) * stride;
                    let z = 0.1 * i as f32 + 0.13 * (swing * std::f32::consts::PI).sin();
                    (0, Vec3::new(x, i as f32, z), Vec2::X)
                })
                .collect();
            let body = Stepper {
                file: file.clone(),
                at: Vec3::new(time / cycle * stride, 0.0, 0.0),
                grounded: true,
                run: false,
                feet,
            };
            count += track.walk(&body, dt).len();
        }
        assert!((23..=28).contains(&count), "{count} landings of 24");
    }
}
