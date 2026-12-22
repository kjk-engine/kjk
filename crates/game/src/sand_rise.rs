//! The real height of the low swells on an area's walking sand. A ground
//! file turns it on with a `[sand_rise]` table, beside its `[sand]` one.
//!
//! The swells lie where `sand_relief` paints their shade
//! (`SandFloor::form`). Only the drawn mesh rises. The walkmesh, the
//! collision and the sim keep the flat floor, so what is drawn on the sand
//! is lifted by the same height ([`AreaGround::rise`]): bodies and their
//! feet, placed objects, the dust of a step and the camera.
//!
//! The raised mesh keeps the normals of the floor under it. The shaders add
//! the swells' own slope (`sand_rise` in `ground_compose.wesl`), so the
//! painted shade still follows the floor.

use asset_odyssey::model::MeshIr;
use bevy::prelude::*;
use serde::Deserialize;

use crate::ground::AreaGround;
use crate::sand_relief::{PAINTED_CREST, SWELL_SPACING_M, Sand, SandFloor};

/// The most places an area may keep flat, as in `ground_compose.wesl`.
pub const MAX_CLEAR: usize = 8;

/// The longest edge of the raised mesh's triangles, in metres, and the
/// shortest one that is still split.
const LONGEST_M: f32 = 0.8;
const SHORTEST_M: f32 = 0.11;
/// How far an edge may lie from the swells' height, in metres.
const OFF_M: f32 = 0.004;

/// A ground file's `[sand_rise]` table.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SandRiseToml {
    height_m: f32,
    reach_m: [f32; 2],
    #[serde(default)]
    clear: Vec<Clear>,
}

/// A place where the floor keeps its own height: everything within `flat_m`
/// of the line between two points. The swells grow back over the next
/// `over_m`.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clear {
    /// The line's two ends in game X and Y. They may be the same point.
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub flat_m: f32,
    pub over_m: f32,
}

impl Clear {
    /// The share of their height the swells have at `game`.
    fn share(&self, game: Vec2) -> f32 {
        let from = Vec2::from_array(self.from);
        let line = Vec2::from_array(self.to) - from;
        let along = (game - from).dot(line) / line.length_squared().max(1.0e-6);
        let distance = game.distance(from + line * along.clamp(0.0, 1.0));
        smooth(self.flat_m, self.flat_m + self.over_m, distance)
    }
}

/// How high the swells of an area's sand stand, and where.
#[derive(Clone, Debug)]
pub struct SandRise {
    /// The height of the largest swell's crest, in metres.
    pub height_m: f32,
    /// The metres from the ripples' field's centre where the swells start
    /// to sink into the floor, and where they are gone.
    pub reach_m: [f32; 2],
    pub clear: Vec<Clear>,
    centre: Vec2,
    wind: Vec2,
}

impl SandRise {
    /// The table `table` of a ground file whose sand is `sand` and whose
    /// wind is `wind`.
    pub(crate) fn read(
        table: SandRiseToml,
        sand: Option<&Sand>,
        wind: [f32; 2],
    ) -> Result<SandRise, String> {
        let sand = sand.ok_or("`[sand_rise]` needs a `[sand]` table")?;
        if !(0.0..=1.0).contains(&table.height_m) {
            return Err("`[sand_rise]`: `height_m` is from 0 to 1 m".into());
        }
        let [start, end] = table.reach_m;
        if !(start.is_finite() && end.is_finite() && 0.0 <= start && start < end) {
            return Err(
                "`[sand_rise]`: `reach_m` is two distances, the second past the first".into(),
            );
        }
        if table.clear.len() > MAX_CLEAR {
            return Err(format!(
                "`[[sand_rise.clear]]`: an area has at most {MAX_CLEAR}"
            ));
        }
        for c in &table.clear {
            let sound = c.from.iter().chain(&c.to).all(|v| v.is_finite())
                && c.flat_m.is_finite()
                && c.flat_m >= 0.0
                && c.over_m.is_finite()
                && c.over_m > 0.0;
            if !sound {
                return Err(
                    "`[[sand_rise.clear]]` needs two places, a `flat_m` and an `over_m` over 0"
                        .into(),
                );
            }
        }
        Ok(SandRise {
            height_m: table.height_m,
            reach_m: table.reach_m,
            clear: table.clear,
            centre: sand.centre,
            wind: Vec2::from_array(wind).normalize(),
        })
    }

    /// How far the drawn sand stands over the floor at `game`, in metres,
    /// as `sand_rise` in `ground_compose.wesl`.
    pub fn at(&self, game: Vec2) -> f32 {
        let rel = game - self.centre;
        let mut height =
            self.height_m * (1.0 - smooth(self.reach_m[0], self.reach_m[1], rel.length()));
        for clear in &self.clear {
            if height <= 0.0 {
                return 0.0;
            }
            height *= clear.share(game);
        }
        if height <= 0.0 {
            return 0.0;
        }
        height * shape(Vec2::new(rel.dot(self.wind), rel.dot(self.wind.perp())))
    }

    /// The numbers in `GroundParams::sand_rise`: the height and the reach,
    /// then two rows for each flat place.
    pub fn rows(&self) -> [Vec4; 1 + 2 * MAX_CLEAR] {
        let mut rows = [Vec4::ZERO; 1 + 2 * MAX_CLEAR];
        rows[0] = Vec4::new(self.height_m, self.reach_m[0], self.reach_m[1], 0.0);
        for (i, c) in self.clear.iter().enumerate() {
            rows[1 + 2 * i] = Vec4::new(c.from[0], c.from[1], c.to[0], c.to[1]);
            rows[2 + 2 * i] = Vec4::new(c.flat_m, c.over_m, 1.0, 0.0);
        }
        rows
    }

    /// The room mesh `part` with the swells raised out of it, or none where
    /// no swell reaches it. `to_game` takes its vertices into the game's
    /// space. Its triangles are split where a swell bends. An edge is split
    /// by its two ends alone, so two rooms that share an edge split it alike
    /// and no gap opens between them.
    pub fn shaped(&self, part: &MeshIr, to_game: Mat4) -> Option<MeshIr> {
        let game = |v: [f32; 3]| to_game.transform_point3(Vec3::from_array(v));
        let reach = self.reach_m[1];
        let inside = |a: Vec2, b: Vec2| {
            let line = b - a;
            let along = (self.centre - a).dot(line) / line.length_squared().max(1.0e-6);
            self.centre.distance(a + line * along.clamp(0.0, 1.0)) < reach
        };
        let mut mesh = crate::placeable_light::subdivide_to(part, SHORTEST_M, 12, |p, q| {
            // The same order for both rooms, so that they round alike.
            let (p, q) = (game(p).truncate(), game(q).truncate());
            let (a, b) = if (p.x, p.y) < (q.x, q.y) {
                (p, q)
            } else {
                (q, p)
            };
            if !inside(a, b) {
                return false;
            }
            let length = a.distance(b);
            if length > LONGEST_M {
                return true;
            }
            let (low, high) = (self.at(a), self.at(b));
            [0.25, 0.5, 0.75]
                .iter()
                .any(|&t| (self.at(a.lerp(b, t)) - (low + (high - low) * t)).abs() > OFF_M)
        });
        let inv = to_game.inverse();
        let mut moved = 0;
        for v in &mut mesh.positions {
            let p = game(*v);
            let height = self.at(p.truncate());
            if height > 0.0 {
                *v = inv.transform_point3(p + Vec3::Z * height).to_array();
                moved += 1;
            }
        }
        info!(
            "sand rise: raised {moved} of {} vertices, {} triangles",
            mesh.positions.len(),
            mesh.indices.len() / 3
        );
        (moved > 0).then_some(mesh)
    }
}

/// The swells' height, from 0 to 1, at `p` metres along and across the wind,
/// as `swell_shape` in `ground_compose.wesl`. Their crests lie on the edges
/// where the painted shade starts (`SandFloor::form`).
fn shape(p: Vec2) -> f32 {
    let [large, small] = SandFloor::lines(p);
    0.8 * large.1 * ridge(large.0, SWELL_SPACING_M[0], LEE_M[0])
        + 0.44 * small.1 * ridge(small.0, SWELL_SPACING_M[1], LEE_M[1])
}

/// One swell of height 1: a long gentle side, a rounded crest and a steep
/// side `lee` metres long. `run` is the way down the wind.
fn ridge(run: f32, spacing: f32, lee: f32) -> f32 {
    let lee = lee / spacing;
    let f = (run / spacing + 1.0 - lee - PAINTED_CREST).rem_euclid(1.0);
    let up = f / (1.0 - lee);
    let down = (1.0 - f) / lee;
    let back = up * up * (1.35 - 0.35 * up);
    let face = down * down * (0.70 + 0.30 * down);
    let near = (ROUND - (back - face).abs()).max(0.0);
    back.min(face) - 0.25 * near * near / ROUND
}

/// The length of the steep side of a large and of a small swell in metres,
/// and how far a crest is rounded, as a share of its height, as in
/// `ground_compose.wesl`.
const LEE_M: [f32; 2] = [1.7, 1.2];
const ROUND: f32 = 0.2;

impl AreaGround {
    /// How far the drawn sand stands over the floor of the sim at `game`
    /// (game X and Y), in metres. 0 under Classic lighting, which draws the
    /// floor flat, and in an area without a `[sand_rise]` table.
    pub fn rise(&self, game: Vec2) -> f32 {
        self.ground
            .sand_rise
            .as_ref()
            .filter(|_| crate::rolloff::enhanced_in_shaders())
            .map_or(0.0, |rise| rise.at(game))
    }

    /// How a long body lies on the raised swells: how far its middle at
    /// `game` is lifted, and how far the body rises per metre along
    /// `facing`. `reach` is how far it goes behind and ahead of its middle.
    /// It is tilted from its tail to its head and lies on the highest sand
    /// under it, so no crest cuts through it.
    pub(crate) fn lay(&self, game: Vec2, facing: Vec2, reach: [f32; 2]) -> (f32, f32) {
        let [behind, ahead] = reach;
        if behind + ahead < 0.1 {
            return (self.rise(game), 0.0);
        }
        let along = |i: usize| -behind + (behind + ahead) * i as f32 / 6.0;
        let heights: [f32; 7] = std::array::from_fn(|i| self.rise(game + facing * along(i)));
        let slope = (heights[6] - heights[0]) / (behind + ahead);
        let lift = (heights.iter().enumerate())
            .map(|(i, height)| height - slope * along(i))
            .fold(0.0, f32::max);
        (lift, slope)
    }

    /// The sim's face `corners` as the swells raise it, in pieces small
    /// enough to follow them: what a ragdoll, which only the view has, falls
    /// on. A face that no swell reaches, or that is no floor, stays whole.
    pub(crate) fn raised_faces(&self, corners: [Vec3; 3]) -> Vec<[Vec3; 3]> {
        let [a, b, c] = corners;
        let up = (b - a).cross(c - a).normalize_or_zero();
        let near = self.ground.sand_rise.as_ref().is_some_and(|rise| {
            let middle = (a + b + c) / 3.0;
            let size = corners
                .iter()
                .map(|p| p.distance(middle))
                .fold(0.0, f32::max);
            rise.centre.distance(middle.truncate()) < rise.reach_m[1] + size
        });
        if up.z.abs() < FLOOR_UP || !near || !crate::rolloff::enhanced_in_shaders() {
            return vec![corners];
        }
        let mut whole = vec![corners];
        let mut out = Vec::new();
        while let Some(face) = whole.pop() {
            // The longest edge first, so the pieces stay well shaped.
            let long = (0..3)
                .map(|i| (face[i].distance(face[(i + 1) % 3]), i))
                .max_by(|a, b| a.0.total_cmp(&b.0));
            match long {
                Some((length, i)) if length > FACE_M => {
                    let (a, b, c) = (face[i], face[(i + 1) % 3], face[(i + 2) % 3]);
                    let middle = (a + b) / 2.0;
                    whole.extend([[a, middle, c], [middle, b, c]]);
                }
                _ => out.push(face.map(|p| p + Vec3::Z * self.rise(p.truncate()))),
            }
        }
        out
    }
}

/// The longest edge of a raised face for the fallen, in metres, and how
/// upright a face is to be a floor.
const FACE_M: f32 = 0.45;
const FLOOR_UP: f32 = 0.6;

fn smooth(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
