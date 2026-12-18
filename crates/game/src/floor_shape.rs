//! Real relief on the floors a ground file takes over (`ground`), from 5 cm
//! to 1 m: a worn centre, ruts, trampled lumps, basins and a runnel down
//! the track. `kjk bake-floor` does it once for an area and writes the
//! result into a mod folder (`floor_bake`), which the game draws. The
//! texture's own relief under 5 cm stays the canvas's parallax.
//!
//! The walkmesh does not move, so what a character stands on stays where
//! it was. The drawn floor stands from `BELOW_M` under the walkmesh to
//! `ABOVE_M` over it on the trodden part, and up to `ABOVE_EDGE_M` within
//! `FloorShape::lip_reach` of an obstacle. A boot that sinks a centimetre
//! or two into mud looks right, while a boot that floats over a rut looks
//! wrong. So the worn centre is made by raising the edges, not by lowering
//! the middle, and the ruts are cut down from a base `FloorShape::base`
//! over the walkmesh.
//!
//! Neighbouring floor meshes must move alike, or cracks open between them.
//! As for the rock walls (`wall_shape`), everything is decided from places
//! in the game's space alone: the height is a function of the place, and
//! an edge is cut at its middle by its own length, so two triangles that
//! share an edge cut it alike. The simplification keeps every mesh's
//! border. Where the floor's textures meet another face, the relief fades
//! out over `OPEN_EDGE_M`, so no gap opens there either.
//!
//! The same height fills its basins with water by the priority-flood
//! method (`water`): each place gets the level its water reaches before it
//! spills.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use bevy::math::{Mat4, Vec2, Vec3};

/// The drawn floor never stands lower than this under the walkmesh.
pub const BELOW_M: f32 = 0.02;
/// Nor higher than this over it on the trodden part.
pub const ABOVE_M: f32 = 0.04;
/// Nor higher than this near an obstacle (`FloorShape::lip_reach`).
pub const ABOVE_EDGE_M: f32 = 0.06;
/// Over how many metres from a face of another texture the relief fades
/// in.
const OPEN_EDGE_M: f32 = 0.35;
/// The most times a triangle is cut, so a huge one cannot make millions of
/// pieces.
const MOST_SPLITS: u32 = 12;
/// How far from where the shaping put it a corner may move when the mesh
/// is simplified, in metres.
const SIMPLIFY_ERROR_M: f32 = 0.002;
/// How much a normal's change weighs against a corner's move there.
const SIMPLIFY_NORMAL_WEIGHT: f32 = 0.02;
/// Corners closer than this, in metres, are the same corner.
const WELD_M: f32 = 0.002;
/// The side of the water map's cells, in metres.
pub const WATER_CELL_M: f32 = 0.1;
/// How much of a hollow (`FloorField::shape_at`) a cell must be to hold
/// water rather than let it soak away.
const HOLD: f32 = 0.2;
/// How deep the trickle down the runnel's line is, in metres.
const TRICKLE_M: f32 = 0.01;
/// How far under the trodden centre a dam's top stands, in metres.
const DAM_UNDER_M: f32 = 0.025;

/// How the floor is shaped: a ground file's `[shape]` table. Every length
/// is in metres.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FloorShape {
    /// How high the trodden centre stands over the walkmesh.
    pub base: f32,
    /// How much higher the track's edges stand than its centre.
    pub rise: f32,
    /// From how far and to how far from the track's middle line the edges
    /// rise.
    pub rise_from: f32,
    pub rise_to: f32,
    /// How much higher still the floor stands near an obstacle, within
    /// `lip_reach` of it.
    pub lip: f32,
    pub lip_reach: f32,
    /// The two ruts: how deep, how far either side of the middle line, and
    /// how wide.
    pub rut_depth: f32,
    pub rut_apart: f32,
    pub rut_width: f32,
    /// The runnel down the middle line: how deep, and how wide.
    pub runnel_depth: f32,
    pub runnel_width: f32,
    /// The basins: how deep, how many metres across, and how much of the
    /// track they cover, from 0 to 1.
    pub basin_depth: f32,
    pub basin_size: f32,
    pub basin_share: f32,
    /// How high the berm of mud on a basin's downhill rim stands, on
    /// sloping ground, in metres.
    pub berm: f32,
    /// How many metres of height lie between two dams across the hollows
    /// on steep ground; 0 for none.
    pub dam_rise: f32,
    /// The trampled lumps: how high, and how many metres across.
    pub lumps: f32,
    pub lump_size: f32,
    /// How far from the track's middle line the floor is shaped. The
    /// relief fades out over the last half metre.
    pub reach: f32,
    /// The longest a piece's edge may be near the track, and far from it.
    pub step: f32,
    pub far_step: f32,
    /// How many metres the ruts' lines wander from `rut_apart`, so they do
    /// not run as two straight grooves. At its strongest the wander pulls
    /// both ruts into one on the middle line for a few metres. 0 keeps
    /// them straight.
    pub rut_wander: f32,
    /// How much the ruts' width and depth change along them, from 0 to 1.
    pub rut_vary: f32,
    /// How many metres the ruts' edges are frayed by, so their lips do not
    /// run as clean lines.
    pub rut_ragged: f32,
    /// From 0 to 1, how much a rut's flat bottom and steep walls turn into
    /// a rounded trough with sloping walls.
    pub rut_round: f32,
    /// How high the lumpy mud pushed out along a rut's sides stands, in
    /// metres.
    pub rut_lip: f32,
    /// From 0 to 1, how irregular the dams are: some are left out, and the
    /// rest change in place, width and height.
    pub dam_vary: f32,
    /// How many metres the basins' noise is pushed about by another noise,
    /// so their shores wind instead of following one smooth noise.
    pub basin_warp: f32,
    /// From 0 to 1, how much of the basins' share also lies on the open
    /// floor off the track, out to `reach`, away from the walls.
    pub basin_open: f32,
    /// The longest a piece's edge may be within a rut, a basin or a dam,
    /// in metres, so their slopes are cut finely; 0 for `step`.
    pub hollow_step: f32,
    /// How deep the trickle down the middle of the ruts and the runnel
    /// is, in metres; 0 for `TRICKLE_M`.
    pub trickle: f32,
    /// How far under the trodden centre a dam's top stands, in metres; 0
    /// for `DAM_UNDER_M`. A higher dam holds a deeper pool behind it.
    pub dam_under: f32,
    /// How much of a rut's width, from its middle line out, carries the
    /// trickle, as a share of the rut's width; 0 for 0.2 (the middle
    /// fifth either way).
    pub trickle_width: f32,
    /// How far from the track's middle line the floor's mesh is cut into
    /// pieces, in metres; 0 for `reach`. Beyond it, out to `reach`, the
    /// floor keeps its own triangles and only its water is baked, so wide
    /// open floors get their pools without a much larger bake.
    pub cut_reach: f32,
    /// 1 to shape the walkable floor beyond the reach too, as open floor at
    /// the reach's edge: basins, berms and lumps but no ruts, and no cut
    /// mesh beyond `cut_reach`. For wide clearings whose floor lies far
    /// from any track's middle line. 0 shapes only within the reach.
    pub open_floor: f32,
    /// How deep a sheet of running water stands at least over every hollow
    /// cut to hold water (the basins as well as the ruts and the runnel),
    /// in metres, where its water would otherwise run off down a slope. 0
    /// for none, the default.
    pub sheet: f32,
    /// Within how many metres of an obstacle (a wall or a rock) the relief
    /// fades to nothing, so the floor never pulls away from a wall's foot
    /// and shows a gap. 0 for no fade, the default.
    pub wall_fade: f32,
    /// How many metres the trickle's edge in a rut softens on either side,
    /// so a rut running across the water map's 10 cm cells bakes a smooth
    /// shore, not a staircase. 0 for the sharp edge, the default.
    pub shore_soft: f32,
}

impl Default for FloorShape {
    fn default() -> FloorShape {
        FloorShape {
            base: 0.02,
            rise: 0.015,
            rise_from: 0.3,
            rise_to: 1.2,
            lip: 0.015,
            lip_reach: 0.4,
            rut_depth: 0.02,
            rut_apart: 0.32,
            rut_width: 0.07,
            runnel_depth: 0.03,
            runnel_width: 0.09,
            basin_depth: 0.03,
            basin_size: 1.6,
            basin_share: 0.3,
            berm: 0.03,
            dam_rise: 0.15,
            lumps: 0.008,
            lump_size: 0.3,
            reach: 3.0,
            step: 0.06,
            far_step: 0.18,
            rut_wander: 0.0,
            rut_vary: 0.0,
            rut_ragged: 0.0,
            rut_round: 0.0,
            rut_lip: 0.0,
            dam_vary: 0.0,
            basin_warp: 0.0,
            basin_open: 0.0,
            hollow_step: 0.0,
            trickle: 0.0,
            dam_under: 0.0,
            trickle_width: 0.0,
            cut_reach: 0.0,
            open_floor: 0.0,
            sheet: 0.0,
            wall_fade: 0.0,
            shore_soft: 0.0,
        }
    }
}

impl FloorShape {
    /// Its numbers, for the bake's key. The keys added later join only
    /// when one of them is set, so a bake made before them stays valid.
    pub fn numbers(&self) -> Vec<f32> {
        let later = [
            self.rut_wander,
            self.rut_vary,
            self.rut_ragged,
            self.rut_round,
            self.rut_lip,
            self.dam_vary,
            self.basin_warp,
            self.basin_open,
            self.hollow_step,
            self.trickle,
            self.dam_under,
            self.trickle_width,
            self.cut_reach,
            self.open_floor,
            self.sheet,
            self.wall_fade,
            self.shore_soft,
        ];
        let mut numbers = vec![
            self.base,
            self.rise,
            self.rise_from,
            self.rise_to,
            self.lip,
            self.lip_reach,
            self.rut_depth,
            self.rut_apart,
            self.rut_width,
            self.runnel_depth,
            self.runnel_width,
            self.basin_depth,
            self.basin_size,
            self.basin_share,
            self.berm,
            self.dam_rise,
            self.lumps,
            self.lump_size,
            self.reach,
            self.step,
            self.far_step,
            WATER_CELL_M,
        ];
        if later.iter().any(|&n| n != 0.0) {
            numbers.extend(later);
        }
        numbers
    }
}

/// The walkmesh's measures on a grid seen from above: its height, how far
/// each place is from the track's middle line, and from the nearest
/// obstacle (`ground::shape_grid`). A cell no walkable face covers has a
/// height of NaN.
pub struct ShapeGrid {
    pub min: Vec2,
    pub cell: f32,
    pub width: usize,
    pub height: usize,
    pub z: Vec<f32>,
    pub track: Vec<f32>,
    pub obstacle: Vec<f32>,
    /// 0 where the cell's highest walkmesh face is walkable, and more
    /// where it is one no one walks on (the top of a rock, a steep bank),
    /// which is a covered cell too.
    pub walk: Vec<f32>,
}

impl ShapeGrid {
    /// `values` at `p`, blended between the four nearest covered cells, or
    /// none where no cell around is covered.
    fn sample(&self, values: &[f32], p: Vec2) -> Option<f32> {
        let g = (p - self.min) / self.cell - Vec2::splat(0.5);
        let base = g.floor();
        let f = g - base;
        let (bx, by) = (base.x as i64, base.y as i64);
        let mut sum = 0.0;
        let mut weight = 0.0;
        for (dx, dy, w) in [
            (0, 0, (1.0 - f.x) * (1.0 - f.y)),
            (1, 0, f.x * (1.0 - f.y)),
            (0, 1, (1.0 - f.x) * f.y),
            (1, 1, f.x * f.y),
        ] {
            let (x, y) = (bx + dx, by + dy);
            if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
                continue;
            }
            let i = y as usize * self.width + x as usize;
            if self.z[i].is_nan() {
                continue;
            }
            sum += values[i] * w;
            weight += w;
        }
        (weight > 1.0e-4).then(|| sum / weight)
    }
}

/// The edges of the floor's faces that no other floor face shares, where
/// the floor meets another face or ends, sorted into cells seen from
/// above.
struct OpenEdges {
    cells: HashMap<[i32; 2], Vec<[Vec2; 2]>>,
}

/// An edge by its two welded corners, lower first, and how many faces use
/// it, with its ends seen from above.
type EdgeUses = HashMap<([i32; 3], [i32; 3]), (u32, Vec2, Vec2)>;

impl OpenEdges {
    const CELL: f32 = 1.0;

    fn new(floor: &[[Vec3; 3]]) -> OpenEdges {
        let key = |p: Vec3| (p / WELD_M).round().as_ivec3().to_array();
        let mut count = EdgeUses::new();
        for t in floor {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let (ka, kb) = (key(a), key(b));
                let id = if ka < kb { (ka, kb) } else { (kb, ka) };
                count.entry(id).or_insert((0, a.truncate(), b.truncate())).0 += 1;
            }
        }
        let mut cells: HashMap<[i32; 2], Vec<[Vec2; 2]>> = HashMap::new();
        for (n, a, b) in count.into_values() {
            if n != 1 {
                continue;
            }
            let lo = (a.min(b) - Vec2::splat(OPEN_EDGE_M)) / Self::CELL;
            let hi = (a.max(b) + Vec2::splat(OPEN_EDGE_M)) / Self::CELL;
            for y in lo.y.floor() as i32..=hi.y.floor() as i32 {
                for x in lo.x.floor() as i32..=hi.x.floor() as i32 {
                    cells.entry([x, y]).or_default().push([a, b]);
                }
            }
        }
        OpenEdges { cells }
    }

    /// How far `p` is from the nearest open edge, up to `OPEN_EDGE_M`.
    fn distance(&self, p: Vec2) -> f32 {
        let cell = (p / Self::CELL).floor().as_ivec2().to_array();
        let Some(edges) = self.cells.get(&cell) else {
            return OPEN_EDGE_M;
        };
        let mut best = OPEN_EDGE_M;
        for [a, b] in edges {
            let ab = *b - *a;
            let t = ((p - *a).dot(ab) / ab.length_squared().max(1.0e-9)).clamp(0.0, 1.0);
            best = best.min(p.distance(*a + ab * t));
        }
        best
    }
}

/// The height the floor is shaped to over the whole area.
pub struct FloorField {
    pub shape: FloorShape,
    pub grid: ShapeGrid,
    open: OpenEdges,
    /// The basin noise's level that `basin_share` of the plane passes, and
    /// the level where a basin reaches its full depth.
    basin_from: f32,
    basin_full: f32,
    /// The roots and stones the bake placed (`floor_pieces`), once placed.
    pub pieces: Option<crate::floor_pieces::Pieces>,
}

impl FloorField {
    /// The field of `shape` over `grid`, whose floor faces (game space)
    /// are `floor`.
    pub fn new(shape: FloorShape, grid: ShapeGrid, floor: &[[Vec3; 3]]) -> FloorField {
        // The noise's levels, from a sample of it on a grid that does not
        // line up with its own cells.
        let mut sample: Vec<f32> = (0..64 * 64)
            .map(|i| fbm2(Vec2::new((i % 64) as f32, (i / 64) as f32) * 0.37 + Vec2::new(11.0, 3.0), 3))
            .collect();
        sample.sort_by(f32::total_cmp);
        let level = |share: f32| sample[((1.0 - share.clamp(0.0, 1.0)) * (sample.len() - 1) as f32) as usize];
        let basin_from = level(shape.basin_share);
        // Each basin dips to its full depth over its outer third.
        let basin_full = level(shape.basin_share * 0.66).max(basin_from + 1.0e-3);
        FloorField {
            shape,
            grid,
            open: OpenEdges::new(floor),
            basin_from,
            basin_full,
            pieces: None,
        }
    }

    fn track(&self, p: Vec2) -> f32 {
        self.grid.sample(&self.grid.track, p).map_or(f32::INFINITY, |t| self.open(t))
    }

    /// With `open_floor`, walkable floor beyond the reach, or with no track
    /// measure at all, counts as lying a metre inside the reach, so it takes
    /// the open floor's basins. `t` must be a walkable cell's measure:
    /// ground that no walkable face covers stays out.
    fn open(&self, t: f32) -> f32 {
        let s = &self.shape;
        if s.open_floor > 0.5 { t.min(s.reach - 1.0) } else { t }
    }

    /// How far over the walkmesh the floor stands at `p` (game space,
    /// seen from above), in metres.
    pub fn height(&self, p: Vec2) -> f32 {
        self.shape_at(p).0
    }

    /// The floor's height over the walkmesh at `p`; how much of it is a
    /// hollow cut to hold water (a basin, a rut or the runnel), from 0 to 1;
    /// and how near it is to the runnel's or a rut's line, from 0 to 1.
    fn shape_at(&self, p: Vec2) -> (f32, f32, f32) {
        let s = &self.shape;
        let t = self.track(p);
        if t >= s.reach {
            return (0.0, 0.0, 0.0);
        }
        let o = self
            .grid
            .sample(&self.grid.obstacle, p)
            .unwrap_or(f32::INFINITY);
        let near_obstacle = 1.0 - smooth(0.0, s.lip_reach, o);
        // The edges rise with a blurred distance from the middle line (0.25
        // m either way), so they do not fold where the line bends or ends.
        let blurred = [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y]
            .iter()
            .map(|d| self.track(p + *d * 0.25).min(s.reach))
            .sum::<f32>()
            * 0.125
            + 0.5 * t;
        let mut h = s.base + s.rise * smooth(s.rise_from, s.rise_to, blurred) + s.lip * near_obstacle;
        // The walkmesh's slope, as the change of its height per metre.
        let e = 0.05;
        let z_at = |q: Vec2| self.grid.sample(&self.grid.z, q);
        let slope = match (
            z_at(p - Vec2::X * e),
            z_at(p + Vec2::X * e),
            z_at(p - Vec2::Y * e),
            z_at(p + Vec2::Y * e),
        ) {
            (Some(x0), Some(x1), Some(y0), Some(y1)) => Vec2::new(x1 - x0, y1 - y0) / (2.0 * e),
            _ => Vec2::ZERO,
        };
        let steep = smooth(0.06, 0.1, slope.length());
        // Two flat-bottomed ruts either side of the middle line, broken into
        // lengths on level ground and unbroken where the ground is steep, so
        // they carry the water down.
        let along = value2(p / 1.7 + Vec2::new(31.0, 7.0));
        let ruts = self.ruts(p, t);
        let w = ruts.width;
        let profile = 1.0 - smooth(mix(0.5, 0.08, s.rut_round) * w, mix(1.2, 1.7, s.rut_round) * w, ruts.off);
        let rut = profile * (smooth(0.3, 0.6, along) + (1.0 - smooth(0.3, 0.6, along)) * steep);
        h -= ruts.depth * rut;
        // The mud the wheels and boots pushed out lies in lumps along the
        // ruts' sides, uneven along them.
        if s.rut_lip > 0.0 {
            let side = gauss((ruts.off - 1.9 * w) / (0.6 * w));
            let lumpy = smooth(0.35, 0.75, fbm2(p / 0.23 + Vec2::new(5.0, 83.0), 3));
            h += s.rut_lip * side * lumpy * (smooth(0.2, 0.5, along) + (1.0 - smooth(0.2, 0.5, along)) * steep);
        }
        // The runnel on the middle line: a chain of deeper lengths that hold
        // pools, joined by a shallow groove that carries a trickle down the
        // slope.
        let line = gauss(t / s.runnel_width.max(1.0e-3));
        let sill = 0.3 + 0.7 * smooth(0.35, 0.65, value2(p / 0.8 + Vec2::new(5.0, 17.0)));
        let runnel = line * sill;
        h -= s.runnel_depth * runnel;
        // Basins on the track.
        let basin_at = |q: Vec2| {
            let q = q + self.warp(q);
            fbm2(q / s.basin_size.max(0.1) + Vec2::new(11.0, 3.0), 3)
        };
        let blob = basin_at(p);
        // On the track, and where `basin_open` asks, on the open floor away
        // from the walls too.
        let open = s.basin_open * smooth(0.25, 0.8, o) * (1.0 - smooth(s.reach - 1.0, s.reach - 0.5, t));
        let on_track = (1.0 - smooth(0.5, 1.4, t)).max(open);
        // The basins keep 25 to 35 cm clear of the ruts' middle lines, at
        // least 14 cm from a rut's edge, so their pools stay apart.
        let clear = smooth(0.25, 0.35, ruts.off);
        let basin = smooth(self.basin_from, self.basin_full, blob) * on_track * clear;
        h -= s.basin_depth * basin;
        // On sloping ground a basin keeps its water behind a berm of mud
        // pushed up on its downhill rim: the side of the rim from which
        // the basin's middle lies uphill.
        let inward = Vec2::new(
            basin_at(p + Vec2::X * e) - basin_at(p - Vec2::X * e),
            basin_at(p + Vec2::Y * e) - basin_at(p - Vec2::Y * e),
        )
        .normalize_or_zero();
        let rim = smooth(self.basin_from - 0.6 * (self.basin_full - self.basin_from), self.basin_from, blob)
            * (1.0 - smooth(self.basin_from, self.basin_full, blob));
        let downhill = smooth(0.0, 0.6, inward.dot(slope.normalize_or_zero())) * smooth(0.01, 0.06, slope.length());
        h += s.berm * rim * downhill * on_track;
        // On sloping ground, from 1 in 40, dams of mud cross the ruts, the
        // runnel and the basins along the walkmesh's contour lines, every
        // `dam_rise` metres of height and at most 1.2 m apart, so their
        // water stands in a chain of short pools behind them. Each dam sits
        // up to a quarter of the spacing off its place and bows in plan, and
        // its rounded top stands `DAM_UNDER_M` under the trodden centre, so
        // the pools stay in the hollows.
        let hollow = rut.max(runnel).max(basin);
        let sloping = smooth(0.025, 0.05, slope.length());
        if s.dam_rise > 0.0 && sloping > 0.0 {
            let z = z_at(p).unwrap_or(0.0);
            let rise = s.dam_rise.min(1.2 * slope.length()).max(1.0e-3);
            let v = s.dam_vary;
            // With `dam_vary`, each dam winds on a finer noise as well, so
            // no dam crosses a hollow in a straight line.
            let phase = z / rise
                + 0.3 * (value2(p / 0.9 + Vec2::new(41.0, 13.0)) - 0.5)
                + 1.0 * v * (fbm2(p / 0.32 + Vec2::new(9.0, 47.0), 2) - 0.5)
                + 0.4 * v * (value2(p / 0.15 + Vec2::new(83.0, 11.0)) - 0.5);
            let k = phase.round();
            let off = phase - k + 0.5 * (hash2(k as i32, 7) - 0.5);
            let across = off.abs() * rise / slope.length().max(1.0e-3);
            // Some dams are left out, and each of the rest is wider or
            // narrower and stands higher or lower, and thins along its
            // length.
            let kept = 1.0 - smooth(1.0 - 0.3 * v, 1.0 - 0.3 * v + 0.05, hash2(k as i32, 23));
            let wide = 0.09 * (1.0 + v * (hash2(k as i32, 31) - 0.5)) * (1.0 + 0.6 * v * (value2(p / 0.4 + Vec2::new(2.0, 71.0)) - 0.5));
            let under = if s.dam_under > 0.0 { s.dam_under } else { DAM_UNDER_M } + 0.012 * v * (hash2(k as i32, 37) - 0.5);
            let dam = gauss(across / wide.max(0.02)) * sloping * hollow * kept;
            h += (s.base - under - h).max(0.0) * dam;
        }
        // Trampled lumps, stronger towards the edges.
        let lumps = (fbm2(p / s.lump_size.max(0.02) + Vec2::new(71.0, 29.0), 3) - 0.5) * 2.0;
        h += s.lumps * lumps * (0.5 + 0.5 * smooth(0.2, 1.0, t));
        // Roots' ridges and the beds of mud round stones (`floor_pieces`).
        // Their troughs are relief like any other; their rise is added
        // after the relief fades, so a root still climbs out of a wall's
        // foot where the relief keeps flat.
        let piece = self.pieces.as_ref().map_or(0.0, |pieces| pieces.height(p));
        h += piece.min(0.0);
        let top = ABOVE_M + (ABOVE_EDGE_M - ABOVE_M) * near_obstacle;
        let h = soft_clamp(h, -BELOW_M, top, 0.007);
        let edges = (1.0 - smooth(s.reach - 0.5, s.reach, t)) * smooth(0.02, OPEN_EDGE_M, self.open.distance(p));
        let mut fade = edges;
        if s.wall_fade > 0.0 {
            fade *= smooth(0.02, s.wall_fade, o);
        }
        // The trickle keeps to the middle of each rut and of the runnel.
        let k = if s.trickle_width > 0.0 { s.trickle_width } else { 0.2 };
        let soft = s.shore_soft.max(0.0);
        let rut_core = (1.0 - smooth(k * w - soft, (k + 0.3) * w + soft, ruts.off)) * smooth(0.3, 0.6, rut);
        let shaped = soft_clamp(h * fade + piece.max(0.0) * edges, -BELOW_M, top, 0.007);
        (shaped, hollow * fade, smooth(0.6, 0.9, line).max(rut_core) * fade)
    }

    /// The longest an edge whose middle is at `p` may stay uncut.
    fn step_at(&self, p: Vec2) -> f32 {
        let s = &self.shape;
        let t = self.track(p);
        if t >= s.reach + 0.5 || (s.cut_reach > 0.0 && t >= s.cut_reach + 0.5) {
            return f32::INFINITY;
        }
        let grow = smooth(1.2, if s.cut_reach > 0.0 { s.cut_reach.min(s.reach) } else { s.reach }, t);
        let finer = self.pieces.as_ref().map_or(f32::INFINITY, |pieces| pieces.step_at(p));
        let step = (s.step + (s.far_step - s.step) * grow).min(finer);
        if s.hollow_step > 0.0 && t < s.reach {
            // Finer within a rut's or a basin's slope, so its interpolated
            // normals do not zigzag where its wall is narrower than `step`
            // (the sawtooth rim, polish judge).
            let (_, hollow, _) = self.shape_at(p);
            if hollow > 0.03 && hollow < 0.97 {
                return step.min(s.hollow_step);
            }
        }
        step
    }

    /// Where the ruts are at `p`, whose distance from the track's middle
    /// line is `t`.
    fn ruts(&self, p: Vec2, t: f32) -> Ruts {
        let s = &self.shape;
        let w = s.rut_width.max(1.0e-3);
        let mut apart = s.rut_apart;
        let mut width = w;
        let mut depth = s.rut_depth;
        if s.rut_wander > 0.0 {
            // Each rut wanders on its own (the two lie 0.6 m apart, about
            // half the noise's cell), and here and there both run into one.
            // A slow wander, and a meander about 0.35 m long on top of it,
            // so no stretch of rut runs straight.
            let swing = (fbm2(p / 1.3 + Vec2::new(3.0, 61.0), 2) - 0.5) * 2.5
                + (value2(p / 0.35 + Vec2::new(47.0, 29.0)) - 0.5) * 1.2;
            let merge = smooth(0.66, 0.78, value2(p / 4.5 + Vec2::new(23.0, 5.0)));
            apart = ((apart + s.rut_wander * swing) * (1.0 - 0.9 * merge)).max(0.0);
        }
        if s.rut_vary > 0.0 {
            let v = s.rut_vary;
            width *= (1.0 + 1.2 * v * (value2(p / 0.9 + Vec2::new(13.0, 19.0)) - 0.5)).clamp(0.4, 1.8);
            depth *= (1.0 + 1.1 * v * (value2(p / 1.1 + Vec2::new(29.0, 37.0)) - 0.5)).clamp(0.3, 1.6);
        }
        let mut off = (t - apart).abs();
        if s.rut_ragged > 0.0 {
            off = (off + s.rut_ragged * (fbm2(p / 0.11 + Vec2::new(53.0, 7.0), 2) - 0.5) * 3.0).max(0.0);
        }
        Ruts { off, width, depth }
    }

    /// The basins' noise is read this far from `p`, with `basin_warp`.
    fn warp(&self, p: Vec2) -> Vec2 {
        let k = self.shape.basin_warp;
        if k <= 0.0 {
            return Vec2::ZERO;
        }
        Vec2::new(
            fbm2(p / 0.7 + Vec2::new(61.0, 2.0), 2) - 0.5,
            fbm2(p / 0.7 + Vec2::new(17.0, 89.0), 2) - 0.5,
        ) * (2.5 * k)
    }

    /// The floor's slope at `p`, as the change of its height per metre
    /// along the game's X and Y.
    fn slope(&self, p: Vec2) -> Vec2 {
        let e = 0.01;
        Vec2::new(
            self.height(p + Vec2::X * e) - self.height(p - Vec2::X * e),
            self.height(p + Vec2::Y * e) - self.height(p - Vec2::Y * e),
        ) / (2.0 * e)
    }
}

/// The ruts near a place: how far it is from the nearest rut's middle
/// line, and that rut's width and depth there.
struct Ruts {
    off: f32,
    width: f32,
    depth: f32,
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// A corner of a mesh being cut.
#[derive(Clone, Copy)]
struct Corner {
    game: Vec3,
    local: Vec3,
    normal: Vec3,
    uv1: [f32; 2],
    uv2: [f32; 2],
}

impl Corner {
    fn mid(a: &Corner, b: &Corner) -> Corner {
        let m = |x: [f32; 2], y: [f32; 2]| [(x[0] + y[0]) * 0.5, (x[1] + y[1]) * 0.5];
        Corner {
            game: (a.game + b.game) * 0.5,
            local: (a.local + b.local) * 0.5,
            normal: (a.normal + b.normal).normalize_or(a.normal),
            uv1: m(a.uv1, b.uv1),
            uv2: m(a.uv2, b.uv2),
        }
    }
}

fn weld_key(p: Vec3) -> [i32; 3] {
    (p / WELD_M).round().as_ivec3().to_array()
}

/// A mesh being cut: its corners, and the middle corner of each edge cut.
struct Cutter<'a> {
    field: &'a FloorField,
    corners: Vec<Corner>,
    middles: HashMap<([i32; 3], [i32; 3]), u32>,
    triangles: Vec<[u32; 3]>,
}

impl Cutter<'_> {
    fn needs_cut(&self, a: u32, b: u32) -> bool {
        let (a, b) = (&self.corners[a as usize], &self.corners[b as usize]);
        let mid = ((a.game + b.game) * 0.5).truncate();
        a.game.distance(b.game) > self.field.step_at(mid)
    }

    fn middle(&mut self, a: u32, b: u32) -> u32 {
        let (ka, kb) = (
            weld_key(self.corners[a as usize].game),
            weld_key(self.corners[b as usize].game),
        );
        let id = if ka < kb { (ka, kb) } else { (kb, ka) };
        if let Some(&m) = self.middles.get(&id) {
            return m;
        }
        let m = self.corners.len() as u32;
        let c = Corner::mid(&self.corners[a as usize], &self.corners[b as usize]);
        self.corners.push(c);
        self.middles.insert(id, m);
        m
    }

    /// Cuts the triangle `t` until each edge is shorter than the field's
    /// step there, edge by edge, so a neighbour cuts a shared edge alike.
    fn cut(&mut self, t: [u32; 3], depth: u32) {
        if depth >= MOST_SPLITS {
            self.triangles.push(t);
            return;
        }
        let cut = [
            self.needs_cut(t[0], t[1]),
            self.needs_cut(t[1], t[2]),
            self.needs_cut(t[2], t[0]),
        ];
        let d = depth + 1;
        match cut.iter().filter(|&&c| c).count() {
            0 => self.triangles.push(t),
            3 => {
                let m01 = self.middle(t[0], t[1]);
                let m12 = self.middle(t[1], t[2]);
                let m20 = self.middle(t[2], t[0]);
                self.cut([t[0], m01, m20], d);
                self.cut([m01, t[1], m12], d);
                self.cut([m20, m12, t[2]], d);
                self.cut([m01, m12, m20], d);
            }
            1 => {
                // Turn the triangle so its cut edge is the first.
                let k = cut.iter().position(|&c| c).unwrap_or(0);
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                let m = self.middle(a, b);
                self.cut([a, m, c], d);
                self.cut([m, b, c], d);
            }
            _ => {
                // Turn it so the edge left whole is the last (c to a).
                let k = cut.iter().position(|&c| !c).unwrap_or(2);
                let (a, b, c) = (t[(k + 1) % 3], t[(k + 2) % 3], t[k]);
                let mab = self.middle(a, b);
                let mbc = self.middle(b, c);
                self.cut([mab, b, mbc], d);
                // The four-sided rest is split along its shorter diagonal.
                let at = |i: u32| self.corners[i as usize].game;
                if at(a).distance(at(mbc)) <= at(mab).distance(at(c)) {
                    self.cut([a, mab, mbc], d);
                    self.cut([a, mbc, c], d);
                } else {
                    self.cut([a, mab, c], d);
                    self.cut([mab, mbc, c], d);
                }
            }
        }
    }
}

/// `part` (`to_game` taking it to the game's space) cut and pushed to the
/// field's height, then simplified. None when no corner of it moves.
pub fn shape_mesh(
    field: &FloorField,
    part: &asset_odyssey::model::MeshIr,
    to_game: Mat4,
) -> Option<asset_odyssey::model::MeshIr> {
    let n = part.positions.len();
    if n < 3 || part.indices.len() < 3 {
        return None;
    }
    let normal_to_game = to_game.inverse().transpose();
    let corners: Vec<Corner> = (0..n)
        .map(|i| {
            let local = Vec3::from_array(part.positions[i]);
            let normal = part
                .normals
                .get(i)
                .map_or(Vec3::Z, |n| normal_to_game.transform_vector3(Vec3::from_array(*n)))
                .normalize_or(Vec3::Z);
            Corner {
                game: to_game.transform_point3(local),
                local,
                normal,
                uv1: part.uv1.get(i).copied().unwrap_or([0.0; 2]),
                uv2: part.uv2.get(i).copied().unwrap_or([0.0; 2]),
            }
        })
        .collect();
    if !corners
        .iter()
        .any(|c| field.track(c.game.truncate()) < field.shape.reach + 0.5)
    {
        return None;
    }
    let mut cutter = Cutter {
        field,
        corners,
        middles: HashMap::new(),
        triangles: Vec::new(),
    };
    for t in part.indices.as_chunks::<3>().0 {
        if t.iter().all(|&i| (i as usize) < n) {
            cutter.cut(*t, 0);
        }
    }
    let to_local = to_game.inverse();
    let mut moved = false;
    let mut mesh = part.clone();
    mesh.positions.clear();
    mesh.normals.clear();
    mesh.uv1.clear();
    mesh.uv2.clear();
    let mut game = Vec::with_capacity(cutter.corners.len());
    for c in &cutter.corners {
        let flat = c.game.truncate();
        let h = field.height(flat);
        moved |= h.abs() > 1.0e-4;
        let up = to_local.transform_vector3(Vec3::Z * h);
        mesh.positions.push((c.local + up).to_array());
        let slope = field.slope(flat);
        let n = (c.normal - Vec3::new(slope.x, slope.y, 0.0) * c.normal.z.max(0.2)).normalize_or(c.normal);
        let local_n = to_game.transpose().transform_vector3(n).normalize_or(Vec3::Z);
        mesh.normals.push(local_n.to_array());
        mesh.uv1.push(c.uv1);
        mesh.uv2.push(c.uv2);
        game.push((c.game + Vec3::Z * h).to_array());
    }
    if !moved {
        return None;
    }
    if part.uv1.len() != n {
        mesh.uv1.clear();
    }
    if part.uv2.len() != n {
        mesh.uv2.clear();
    }
    mesh.indices = cutter.triangles.into_iter().flatten().collect();
    Some(simplify(mesh, &game))
}

/// `mesh` with as few corners as keep every one within `SIMPLIFY_ERROR_M`
/// of where the shaping put it (`game`, its corners in the game's space),
/// its border kept as it is.
fn simplify(mesh: asset_odyssey::model::MeshIr, game: &[[f32; 3]]) -> asset_odyssey::model::MeshIr {
    let n = mesh.positions.len();
    let attributes: Vec<f32> = mesh.normals.iter().flatten().copied().collect();
    let weights = [SIMPLIFY_NORMAL_WEIGHT; 3];
    let locks = vec![false; n];
    let indices = meshopt::simplify_with_attributes_and_locks_decoder(
        &mesh.indices,
        game,
        &attributes,
        &weights,
        3 * std::mem::size_of::<f32>(),
        &locks,
        0,
        SIMPLIFY_ERROR_M,
        meshopt::SimplifyOptions::LockBorder | meshopt::SimplifyOptions::ErrorAbsolute,
        None,
    );
    let indices = meshopt::optimize_vertex_cache(&indices, n);
    let mut remap = vec![u32::MAX; n];
    let mut out = mesh.clone();
    out.positions.clear();
    out.normals.clear();
    out.uv1.clear();
    out.uv2.clear();
    let (has_uv1, has_uv2) = (mesh.uv1.len() == n, mesh.uv2.len() == n);
    out.indices = indices
        .iter()
        .map(|&i| {
            let i = i as usize;
            if remap[i] == u32::MAX {
                remap[i] = out.positions.len() as u32;
                out.positions.push(mesh.positions[i]);
                out.normals.push(mesh.normals[i]);
                if has_uv1 {
                    out.uv1.push(mesh.uv1[i]);
                }
                if has_uv2 {
                    out.uv2.push(mesh.uv2[i]);
                }
            }
            remap[i]
        })
        .collect();
    out
}

/// How deep the water stands over the shaped floor, on a grid of
/// `WATER_CELL_M` seen from above, in metres: 0 where none stands.
pub struct WaterMap {
    pub min: Vec2,
    pub cell: f32,
    pub width: usize,
    pub height: usize,
    pub depth: Vec<f32>,
    /// How far over the walkmesh the floor stands at each cell, NaN off the
    /// shaped part, and the walkmesh's slope (rise over run), for `kjk
    /// bake-floor`'s debug picture.
    pub relief: Vec<f32>,
    pub slope: Vec<f32>,
}

/// A place in the priority flood's queue: the lowest level first.
#[derive(PartialEq)]
struct Spill(f32, u32);

impl Eq for Spill {}

impl PartialOrd for Spill {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Spill {
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.total_cmp(&self.0).then(other.1.cmp(&self.1))
    }
}

/// The water the field's basins hold when full: the priority flood
/// (Barnes, Lehman and Mulla 2014) over the shaped floor, which raises
/// every place to the lowest level its water must pass to spill off the
/// shaped part of the floor or to reach ground that is not a hollow cut to
/// hold it (`HOLD`), where it soaks away.
pub fn water(field: &FloorField) -> Option<WaterMap> {
    let grid = &field.grid;
    let reach = field.shape.reach;
    // The box of the shaped part, from the measures' cells.
    let mut lo = Vec2::splat(f32::MAX);
    let mut hi = Vec2::splat(f32::MIN);
    for i in 0..grid.z.len() {
        if grid.z[i].is_nan() || field.open(grid.track[i]) >= reach {
            continue;
        }
        let at = grid.min
            + (Vec2::new((i % grid.width) as f32, (i / grid.width) as f32) + 0.5) * grid.cell;
        lo = lo.min(at);
        hi = hi.max(at);
    }
    if lo.x > hi.x {
        return None;
    }
    let cell = WATER_CELL_M;
    let min = lo - Vec2::splat(grid.cell);
    let width = ((hi.x - lo.x + 2.0 * grid.cell) / cell).ceil() as usize + 1;
    let height = ((hi.y - lo.y + 2.0 * grid.cell) / cell).ceil() as usize + 1;
    let centre = |i: usize| min + (Vec2::new((i % width) as f32, (i / width) as f32) + 0.5) * cell;
    // The floor's height at each cell, NaN off the shaped part, and
    // whether its water soaks away: only the basins, the ruts and the
    // runnel hold water, so a flat clearing or a stretch of track between
    // raised edges does not fill from edge to edge.
    let trickle = if field.shape.trickle > 0.0 { field.shape.trickle } else { TRICKLE_M };
    // The sheet's depth as a share of the trickle's, which the line below
    // carries (`trickle * line`).
    let sheet_share = (field.shape.sheet / trickle).clamp(0.0, 1.0);
    let cells = crate::wall_shape::on_all_cores(width * height, 4096, |i| {
        let p = centre(i);
        let t = field.track(p);
        match (grid.sample(&grid.z, p), t < reach) {
            (Some(z), true) => {
                let (h, hollow, line) = field.shape_at(p);
                // A sheet of running water over the hollows, where asked.
                let sheet = smooth(HOLD, 0.6, hollow);
                (z + h, hollow < HOLD, h, line.max(sheet * sheet_share))
            }
            _ => (f32::NAN, false, f32::NAN, 0.0),
        }
    });
    let surface: Vec<f32> = cells.iter().map(|c| c.0).collect();
    let relief: Vec<f32> = cells.iter().map(|c| c.2).collect();
    let slope: Vec<f32> = (0..width * height)
        .map(|i| {
            let p = centre(i);
            let d = |o: Vec2| grid.sample(&grid.z, p + o).zip(grid.sample(&grid.z, p - o)).map(|(a, b)| (a - b) / (2.0 * o.length()));
            match (d(Vec2::new(cell, 0.0)), d(Vec2::new(0.0, cell))) {
                (Some(x), Some(y)) => Vec2::new(x, y).length(),
                _ => 0.0,
            }
        })
        .collect();
    let mut level = surface.clone();
    let mut done = vec![false; width * height];
    let mut queue = BinaryHeap::new();
    let neighbours = |i: usize| {
        let (x, y) = (i % width, i / width);
        [
            (x > 0).then(|| i - 1),
            (x + 1 < width).then(|| i + 1),
            (y > 0).then(|| i - width),
            (y + 1 < height).then(|| i + width),
        ]
    };
    // The water spills off the shaped part's edge.
    for i in 0..width * height {
        if surface[i].is_nan() {
            continue;
        }
        let edge = cells[i].1
            || neighbours(i)
                .iter()
                .any(|n| n.is_none_or(|n| surface[n].is_nan()));
        if edge {
            done[i] = true;
            queue.push(Spill(surface[i], i as u32));
        }
    }
    while let Some(Spill(at, i)) = queue.pop() {
        for n in neighbours(i as usize).into_iter().flatten() {
            if done[n] || surface[n].is_nan() {
                continue;
            }
            done[n] = true;
            level[n] = surface[n].max(at);
            queue.push(Spill(level[n], n as u32));
        }
    }
    // The runnel's and the ruts' lines carry at least a trickle where their
    // water runs on down the slope, and with `sheet` every hollow a sheet.
    let depth = surface
        .iter()
        .zip(&level)
        .zip(&cells)
        .map(|((s, l), c)| if s.is_nan() { 0.0 } else { (l - s).max(trickle * c.3) })
        .collect();
    Some(WaterMap {
        min,
        cell,
        width,
        height,
        depth,
        relief,
        slope,
    })
}

/// `x` kept within `low` and `high` by a smooth minimum and maximum that
/// bend over `knee` metres, so the floor does not fold where a limit
/// starts to bite.
fn soft_clamp(x: f32, low: f32, high: f32, knee: f32) -> f32 {
    let smin = |a: f32, b: f32| {
        let h = (knee - (a - b).abs()).max(0.0) / knee;
        a.min(b) - h * h * knee * 0.25
    };
    -smin(-smin(x, high), -low)
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn gauss(x: f32) -> f32 {
    (-x * x).exp()
}

fn hash2(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0x00ff_ffff) as f32 / 16_777_215.0
}

/// A smooth value noise from 0 to 1 over the plane.
fn value2(p: Vec2) -> f32 {
    let base = p.floor();
    let f = p - base;
    let u = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let (x, y) = (base.x as i32, base.y as i32);
    let a = hash2(x, y);
    let b = hash2(x + 1, y);
    let c = hash2(x, y + 1);
    let d = hash2(x + 1, y + 1);
    let top = a + (b - a) * u.x;
    let bottom = c + (d - c) * u.x;
    top + (bottom - top) * u.y
}

fn fbm2(p: Vec2, octaves: u32) -> f32 {
    let mut sum = 0.0;
    let mut weight = 0.0;
    let mut amp = 1.0;
    let mut q = p;
    for _ in 0..octaves {
        sum += value2(q) * amp;
        weight += amp;
        amp *= 0.5;
        q = q * 2.03 + Vec2::splat(17.0);
    }
    sum / weight
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_field(shape: FloorShape) -> FloorField {
        // A straight track along X: its middle line is y = 0.
        let (width, height, cell) = (80, 40, 0.25);
        let min = Vec2::new(0.0, -5.0);
        let mut z = Vec::new();
        let mut track = Vec::new();
        let mut obstacle = Vec::new();
        for y in 0..height {
            for _ in 0..width {
                let py = min.y + (y as f32 + 0.5) * cell;
                z.push(0.0);
                track.push(py.abs());
                obstacle.push((5.0 - py.abs()).max(0.0));
            }
        }
        let grid = ShapeGrid {
            min,
            cell,
            width,
            height,
            z,
            track,
            obstacle,
            walk: vec![0.0; width * height],
        };
        FloorField::new(shape, grid, &[])
    }

    #[test]
    fn the_floor_stays_within_its_limits() {
        let field = flat_field(FloorShape::default());
        for i in 0..2000 {
            let p = Vec2::new(1.0 + (i % 50) as f32 * 0.37, -4.0 + (i / 50) as f32 * 0.2);
            let h = field.height(p);
            assert!((-BELOW_M - 1.0e-5..=ABOVE_EDGE_M + 1.0e-5).contains(&h), "{h} at {p}");
        }
    }

    #[test]
    fn the_basins_hold_water_and_the_edges_do_not() {
        let field = flat_field(FloorShape::default());
        let water = water(&field).expect("a water map");
        let wet = water.depth.iter().filter(|&&d| d > 0.001).count();
        assert!(wet > 0, "no basin holds water");
        assert!(water.depth.iter().all(|&d| d <= BELOW_M + ABOVE_EDGE_M));
    }

    #[test]
    fn a_shared_edge_is_cut_alike_on_both_sides() {
        let field = flat_field(FloorShape::default());
        // Two triangles sharing the edge from (2, -1) to (4, 1).
        let a = [[2.0, -1.0, 0.0], [4.0, 1.0, 0.0], [2.0, 1.0, 0.0]];
        let b = [[2.0, -1.0, 0.0], [4.0, -1.0, 0.0], [4.0, 1.0, 0.0]];
        let shaped = |m: &[[f32; 3]; 3]| {
            let mut c = Cutter {
                field: &field,
                corners: (0..3)
                    .map(|i| Corner {
                        game: Vec3::from_array(m[i]),
                        local: Vec3::from_array(m[i]),
                        normal: Vec3::Z,
                        uv1: [0.0; 2],
                        uv2: [0.0; 2],
                    })
                    .collect(),
                middles: HashMap::new(),
                triangles: Vec::new(),
            };
            c.cut([0, 1, 2], 0);
            // The corners that lie on the shared edge.
            let mut on: Vec<[i32; 3]> = c
                .corners
                .iter()
                .filter(|k| (k.game.y - (k.game.x - 3.0)).abs() < 1.0e-4)
                .map(|k| weld_key(k.game))
                .collect();
            on.sort();
            on.dedup();
            on
        };
        assert_eq!(shaped(&a), shaped(&b));
    }
}
