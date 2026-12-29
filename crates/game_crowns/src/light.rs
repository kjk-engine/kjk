//! How much light gets through a crown to each of its twigs.
//!
//! The leaves of a tree are counted in a grid of small cells. The light that
//! comes from a side to a point falls with the leaf area on its way, as it does
//! in a cloud. The suns are worked out again when they move, and the sky once.

use bevy::prelude::*;
use crown::shapes::Four;
use kjk_game::sky_now::BakedLight;
use kjk_game::viewer::LoadedScene;

use crate::build::{AreaCrowns, TWIG_VECS, WOOD_VECS};
use crate::outside::Outside;

/// The side of a cell, and one step of the light's way, in metres.
const CELL_M: f32 = 0.35;
const STEP_M: f32 = 0.25;
/// The share of a leaf that stands across the light, for leaves that face any
/// way.
const ACROSS: f32 = 0.5;
/// The leaves of the twig itself do not stand in its light.
const OWN_M: f32 = 0.30;

/// The sides of the light round a tree, as `light_probes::AXES`.
pub const SIDES: usize = 6;

/// A tree's leaves, counted.
pub struct Shade {
    low: Vec3,
    size: UVec3,
    /// The leaf area for each cubic metre.
    dense: Vec<f32>,
}

impl Shade {
    pub fn of(leaves: &[(Vec3, f32)]) -> Shade {
        let (low, high) = (leaves.iter()).fold((Vec3::MAX, Vec3::MIN), |(low, high), (p, _)| {
            (low.min(*p), high.max(*p))
        });
        if leaves.is_empty() {
            return Shade {
                low: Vec3::ZERO,
                size: UVec3::ZERO,
                dense: Vec::new(),
            };
        }
        let low = low - CELL_M;
        let size = ((high - low) / CELL_M).ceil().as_uvec3() + 2;
        let mut dense = vec![0.0; size.element_product() as usize];
        for (p, area) in leaves {
            // A twig fills more than the cell of its middle, so its leaves
            // are shared between the eight cells round it.
            let at = (*p - low) / CELL_M - 0.5;
            let (cell, part) = (at.floor(), at - at.floor());
            for k in 0..8u32 {
                let step = UVec3::new(k & 1, k >> 1 & 1, k >> 2);
                let share =
                    Vec3::select(step.cmpeq(UVec3::ONE), part, 1.0 - part).element_product();
                let c = (cell.max(Vec3::ZERO).as_uvec3() + step).min(size - 1);
                dense[((c.z * size.y + c.y) * size.x + c.x) as usize] +=
                    share * area / CELL_M.powi(3);
            }
        }
        Shade { low, size, dense }
    }

    /// The share of the light from `way` that reaches `at`.
    pub fn through(&self, at: Vec3, way: Vec3) -> f32 {
        if way == Vec3::ZERO {
            return 1.0;
        }
        self.after(at, way, OWN_M)
    }

    /// The same for a point outside of this crown.
    pub fn behind(&self, at: Vec3, way: Vec3) -> f32 {
        let high = self.low + self.size.as_vec3() * CELL_M;
        let (a, b) = ((self.low - at) / way, (high - at) / way);
        let (first, last) = (a.min(b).max_element(), a.max(b).min_element());
        if self.dense.is_empty() || last <= first.max(0.0) {
            return 1.0;
        }
        self.after(at, way, first.max(0.0) + 0.01)
    }

    fn after(&self, at: Vec3, way: Vec3, mut far: f32) -> f32 {
        let mut met = 0.0;
        loop {
            let cell = ((at + way * far - self.low) / CELL_M).floor();
            if cell.cmplt(Vec3::ZERO).any() || cell.cmpge(self.size.as_vec3()).any() {
                break;
            }
            let c = cell.as_uvec3();
            met += self.dense[((c.z * self.size.y + c.y) * self.size.x + c.x) as usize];
            far += STEP_M;
        }
        (-ACROSS * met * STEP_M).exp()
    }

    /// The share of the sky that reaches `at`, most of it from above.
    pub fn sky(&self, at: Vec3) -> f32 {
        let mut sum = self.through(at, Vec3::Z);
        for k in 0..6 {
            let turn = Quat::from_rotation_z(k as f32 * std::f32::consts::FRAC_PI_3);
            sum += self.through(at, turn * Vec3::new(0.82, 0.0, 0.57));
        }
        // Leaves scatter the soft light on, so more of it gets in than of a sun.
        (sum / 7.0).powf(0.9)
    }
}

/// The twigs and the wood with their share of each sun, which comes from
/// `ways` (game space). `outside` is what the rest of the level lets through.
pub fn lit(
    area: &AreaCrowns,
    ways: [Vec3; 2],
    outside: Option<&Outside>,
) -> (Vec<Four>, Vec<Four>) {
    let past = |all: Option<&[f32; 2]>, sun: usize| all.map_or(1.0, |all| all[sun]);
    let (mut twigs, mut wood) = (area.twigs.clone(), area.wood.clone());
    for tree in &area.trees {
        for k in tree.twigs.clone() {
            let own = &mut twigs[k * TWIG_VECS..][..TWIG_VECS];
            let at = Vec3::from_slice(&own[0][..3]);
            let outside = outside.and_then(|all| all.twigs.get(k));
            for (sun, way) in ways.into_iter().enumerate() {
                own[3][sun] = tree.shade.through(at, way) * past(outside, sun);
            }
        }
        for k in tree.wood.clone() {
            let own = &mut wood[k * WOOD_VECS..][..WOOD_VECS];
            let at = (Vec3::from_slice(&own[0][..3]) + Vec3::from_slice(&own[1][..3])) * 0.5;
            let outside = outside.and_then(|all| all.wood.get(k));
            for (sun, way) in ways.into_iter().enumerate() {
                own[5][sun] = tree.shade.through(at, way) * past(outside, sun);
            }
        }
    }
    (twigs, wood)
}

/// The light round each tree, without the suns: six sides for each.
///
/// A crown hangs in the open air. The light probes stand on the ground under
/// it, in the shade of this very tree. So a side takes the light of the open
/// sky where that is brighter, and the crown's own leaves then shade each twig
/// (`Shade::sky`).
pub fn around(area: &AreaCrowns, scene: &LoadedScene, sky: Option<BakedLight>) -> Vec<Four> {
    let mut out = Vec::with_capacity(area.trees.len() * SIDES);
    let mean = scene.probes.sides();
    for tree in &area.trees {
        let found = scene
            .probes
            .layer_light_at(&scene.rooms, Some(tree.room), tree.middle);
        let own = mean[tree.room.min(mean.len() - 1)];
        let (above, below) = (own.above.truncate(), own.below.truncate());
        for side in 0..SIDES {
            let open = match side {
                ABOVE => above,
                BELOW => below,
                _ => (above + below) * 0.5,
            };
            let sky = sky.map_or(Vec3::ZERO, |sky| match side {
                ABOVE => sky.sky_high * SKY_ABOVE[0] + sky.sky_low * SKY_ABOVE[1],
                BELOW => Vec3::ZERO,
                _ => sky.sky_high * SKY_ASIDE[0] + sky.sky_low * SKY_ASIDE[1],
            });
            // w says that the light is linear and holds no sun.
            out.push(
                match &found {
                    Ok(sample) if !sample.hybrid => sample.light[side].extend(0.0),
                    Ok(sample) => sample.light[side].max(open).max(sky).extend(1.0),
                    Err(_) => open.max(sky).extend(1.0),
                }
                .to_array(),
            );
        }
    }
    out
}

/// The sides of `light_probes::AXES` that face up and down.
const ABOVE: usize = 2;
const BELOW: usize = 3;
/// How much of the high and of the low part of an open sky a surface takes
/// that faces up, and one that stands upright. The high part's light falls off
/// with the height over the horizon, and the low part's the other way.
const SKY_ABOVE: [f32; 2] = [0.67, 0.33];
const SKY_ASIDE: [f32; 2] = [0.21, 0.29];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_of_a_crown_is_darker_than_its_edge() {
        let leaves: Vec<(Vec3, f32)> = (0..1000)
            .map(|k| {
                (
                    Vec3::new((k % 10) as f32, (k / 10 % 10) as f32, (k / 100) as f32) * 0.4,
                    0.08,
                )
            })
            .collect();
        let shade = Shade::of(&leaves);
        let edge = shade.through(Vec3::new(0.0, 1.8, 1.8), Vec3::NEG_X);
        let middle = shade.through(Vec3::splat(1.8), Vec3::NEG_X);
        assert!(edge > 0.6, "{edge}");
        assert!(middle < 0.6 * edge, "{middle} of {edge}");
    }
}
