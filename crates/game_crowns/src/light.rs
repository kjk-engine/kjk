//! How much light gets through a crown to each of its twigs.
//!
//! The leaves of a tree are counted in a grid of small cells. The light that
//! comes from a side to a point falls with the leaf area on its way, as it does
//! in a cloud. The suns are worked out again when they move, and the sky once.

use bevy::prelude::*;
use crown::shapes::Four;
use kjk_game::viewer::LoadedScene;

use crate::build::{AreaCrowns, TWIG_VECS, WOOD_VECS};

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
        let (low, high) = (leaves.iter())
            .fold((Vec3::MAX, Vec3::MIN), |(low, high), (p, _)| (low.min(*p), high.max(*p)));
        if leaves.is_empty() {
            return Shade { low: Vec3::ZERO, size: UVec3::ZERO, dense: Vec::new() };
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
                let share = Vec3::select(step.cmpeq(UVec3::ONE), part, 1.0 - part).element_product();
                let c = (cell.max(Vec3::ZERO).as_uvec3() + step).min(size - 1);
                dense[((c.z * size.y + c.y) * size.x + c.x) as usize] += share * area / CELL_M.powi(3);
            }
        }
        Shade { low, size, dense }
    }

    /// The share of the light from `way` that reaches `at`.
    pub fn through(&self, at: Vec3, way: Vec3) -> f32 {
        if way == Vec3::ZERO {
            return 1.0;
        }
        let mut met = 0.0;
        let mut far = OWN_M;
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
        sum / 7.0
    }
}

/// The twigs and the wood with their share of each sun, which comes from
/// `ways` (game space).
pub fn lit(area: &AreaCrowns, ways: [Vec3; 2]) -> (Vec<Four>, Vec<Four>) {
    let (mut twigs, mut wood) = (area.twigs.clone(), area.wood.clone());
    for tree in &area.trees {
        for k in tree.twigs.clone() {
            let own = &mut twigs[k * TWIG_VECS..][..TWIG_VECS];
            let at = Vec3::from_slice(&own[0][..3]);
            [own[3][0], own[3][1]] = ways.map(|way| tree.shade.through(at, way));
        }
        for k in tree.wood.clone() {
            let own = &mut wood[k * WOOD_VECS..][..WOOD_VECS];
            let at = (Vec3::from_slice(&own[0][..3]) + Vec3::from_slice(&own[1][..3])) * 0.5;
            [own[5][0], own[5][1]] = ways.map(|way| tree.shade.through(at, way));
        }
    }
    (twigs, wood)
}

/// The light round each tree, without the suns: six sides for each.
pub fn around(area: &AreaCrowns, scene: &LoadedScene) -> Vec<Four> {
    let mut out = Vec::with_capacity(area.trees.len() * SIDES);
    let mean = scene.probes.sides();
    for tree in &area.trees {
        let found = scene.probes.layer_light_at(&scene.rooms, Some(tree.room), tree.middle);
        match found {
            // w says that the light is linear and holds no sun.
            Ok(sample) => {
                let linear = if sample.hybrid { 1.0 } else { 0.0 };
                out.extend(sample.light.map(|light| light.extend(linear).to_array()));
            }
            Err(_) => {
                let own = mean[tree.room.min(mean.len() - 1)];
                let side = (own.above + own.below) * 0.5;
                for k in 0..SIDES {
                    let light = match k {
                        2 => own.above,
                        3 => own.below,
                        _ => side,
                    };
                    out.push(light.truncate().extend(1.0).to_array());
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_of_a_crown_is_darker_than_its_edge() {
        let leaves: Vec<(Vec3, f32)> = (0..1000)
            .map(|k| (Vec3::new((k % 10) as f32, (k / 10 % 10) as f32, (k / 100) as f32) * 0.4, 0.08))
            .collect();
        let shade = Shade::of(&leaves);
        let edge = shade.through(Vec3::new(0.0, 1.8, 1.8), Vec3::NEG_X);
        let middle = shade.through(Vec3::splat(1.8), Vec3::NEG_X);
        assert!(edge > 0.6, "{edge}");
        assert!(middle < 0.6 * edge, "{middle} of {edge}");
    }
}
