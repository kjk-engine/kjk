//! How many leaves of each twig take their kind's second colour.
//!
//! The share can change slowly over the crown, so that whole boughs differ,
//! and with the light of the sky, so that the rim differs from the inside.
//! The mean over the crown stays the one of the kind. Each leaf then rolls its
//! dice against the share of its twig (`crown.wesl`).

use bevy::prelude::*;
use crown::kind::Leaf;

/// How much further the share goes in a patch, and between a twig in the
/// deepest shade and one in the open. Both count in powers of e of the odds.
const PATCHES: f32 = 8.0;
const LIGHT: f32 = 6.0;

/// The share for each twig, from where its bough starts and how much of the
/// sky it sees.
pub fn shares(leaf: &Leaf, twigs: &[(Vec3, f32)]) -> Vec<f32> {
    let mean = leaf.other_share.clamp(0.0, 1.0);
    let even = leaf.other_patch_m <= 0.0 && leaf.other_sun == 0.0;
    if even || twigs.is_empty() || mean <= 0.0 || mean >= 1.0 {
        return vec![mean; twigs.len()];
    }
    let count = twigs.len() as f32;
    let open = twigs.iter().map(|(_, open)| open).sum::<f32>() / count;
    let odds: Vec<f32> = (twigs.iter())
        .map(|&(at, own)| {
            let patch = if leaf.other_patch_m > 0.0 {
                PATCHES * noise(at / leaf.other_patch_m)
            } else {
                0.0
            };
            patch + LIGHT * leaf.other_sun * (own - open)
        })
        .collect();
    let share = |odds: f32| 1.0 / (1.0 + (-odds).exp());
    // The shift of all odds that gives the mean of the kind.
    let (mut low, mut high) = (-40.0, 40.0);
    for _ in 0..40 {
        let middle = 0.5 * (low + high);
        let found = odds.iter().map(|odds| share(odds + middle)).sum::<f32>() / count;
        if found < mean {
            low = middle;
        } else {
            high = middle;
        }
    }
    odds.iter().map(|odds| share(odds + low)).collect()
}

/// Smooth noise from -1 to 1, with one dice on each whole number.
fn noise(at: Vec3) -> f32 {
    let cell = at.floor();
    let part = at - cell;
    let part = part * part * (3.0 - 2.0 * part);
    let mut sum = 0.0;
    for k in 0..8u32 {
        let step = UVec3::new(k & 1, k >> 1 & 1, k >> 2);
        let weight = Vec3::select(step.cmpeq(UVec3::ONE), part, 1.0 - part).element_product();
        let p = cell.as_ivec3() + step.as_ivec3();
        let mut mixed = (p.x as u32).wrapping_mul(0x9e37_79b9)
            ^ (p.y as u32).wrapping_mul(0x85eb_ca6b)
            ^ (p.z as u32).wrapping_mul(0xc2b2_ae35);
        mixed = (mixed ^ mixed >> 15).wrapping_mul(0x2c1b_3c6d);
        mixed = (mixed ^ mixed >> 12).wrapping_mul(0x297a_2d39);
        mixed ^= mixed >> 15;
        sum += weight * (mixed as f32 / u32::MAX as f32 * 2.0 - 1.0);
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mean_stays_and_the_boughs_and_the_rim_differ() {
        let twigs: Vec<(Vec3, f32)> = (0..4000)
            .map(|k| {
                let bough = Vec3::new((k / 40 % 10) as f32, (k / 400) as f32, 0.0) * 5.0;
                (bough + 2.0, (k % 40) as f32 / 40.0)
            })
            .collect();
        let mean = |all: &[f32]| all.iter().sum::<f32>() / all.len() as f32;
        let mut leaf = Leaf {
            other_share: 0.4,
            ..default()
        };
        assert!(shares(&leaf, &twigs).iter().all(|&share| share == 0.4));
        leaf.other_patch_m = 5.0;
        let patches = shares(&leaf, &twigs);
        assert!((mean(&patches) - 0.4).abs() < 0.01);
        let far = patches.iter().filter(|share| (**share - 0.4).abs() > 0.25);
        assert!(far.count() > 1500, "the boughs are too alike");
        leaf.other_patch_m = 0.0;
        leaf.other_sun = 1.0;
        let light = shares(&leaf, &twigs);
        assert!((mean(&light) - 0.4).abs() < 0.01);
        assert!(light[39] > light[0] + 0.4, "{} and {}", light[39], light[0]);
    }
}
