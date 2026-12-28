//! The arms of a tree: which parts of its own wood give way in the wind.
//!
//! The trunk stands still. An arm starts where the wood gets much thinner
//! than the trunk, and holds everything that grows on from there. It turns
//! about that place, and each point of it takes a share of the turn: none at
//! the fork, all of it at the farthest tip.

use glam::Vec3;

use crate::grow;

/// The number of the arm of wood that belongs to none.
pub const NO_ARM: u32 = u32::MAX;

/// Wood with more than this share of the thickest radius is the trunk.
const TRUNK: f32 = 0.45;
/// An arm that is shorter than this stands still, in metres.
const SHORTEST_M: f32 = 0.6;

/// A point of the middle line of the trunk or of an arm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limb {
    pub at: Vec3,
    pub radius: f32,
    /// `NO_BRANCH` for the first point of a line.
    pub parent: u32,
    pub arm: u32,
    /// The share of its arm's turn that it takes, from 0 to 1.
    pub bend: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arm {
    /// Where it starts, and turns about.
    pub pivot: Vec3,
    /// From there to its farthest tip.
    pub reach: Vec3,
    /// The length of its wood from there to that tip, in metres.
    pub long: f32,
    pub dice: f32,
}

/// The limbs with their arms, for limbs whose parents stand before them.
pub fn arms_of(limbs: &[grow::Limb], dice: &mut crate::Dice) -> (Vec<Limb>, Vec<Arm>) {
    let thickest = limbs.iter().map(|limb| limb.radius).fold(0.0, f32::max);
    let mut order: Vec<usize> = Vec::with_capacity(limbs.len());
    let mut children = vec![Vec::new(); limbs.len()];
    for (k, limb) in limbs.iter().enumerate() {
        match limb.parent {
            Some(parent) => children[parent].push(k),
            None => order.push(k),
        }
    }
    let mut next = 0;
    while let Some(&k) = order.get(next) {
        order.extend(&children[k]);
        next += 1;
    }
    // The arm of each point, and how far it is from the arm's start.
    let mut place = vec![(NO_ARM, 0.0f32); limbs.len()];
    let mut arms: Vec<Arm> = Vec::new();
    for &k in &order {
        let Some(parent) = limbs[k].parent else {
            continue;
        };
        let step = limbs[k].at.distance(limbs[parent].at);
        place[k] = match place[parent] {
            (NO_ARM, _) if limbs[k].radius >= TRUNK * thickest => continue,
            (NO_ARM, _) => {
                let pivot = limbs[k].at;
                arms.push(Arm {
                    pivot,
                    reach: Vec3::ZERO,
                    long: 0.0,
                    dice: dice.roll(),
                });
                (arms.len() as u32 - 1, 0.0)
            }
            (arm, far) => (arm, far + step),
        };
        let (arm, far) = place[k];
        let arm = &mut arms[arm as usize];
        if far > arm.long {
            (arm.long, arm.reach) = (far, limbs[k].at - arm.pivot);
        }
    }
    // The short ones stand still.
    let mut number = 0;
    let numbers: Vec<u32> = (arms.iter())
        .map(|arm| {
            if arm.long < SHORTEST_M {
                return NO_ARM;
            }
            number += 1;
            number - 1
        })
        .collect();
    let out = (limbs.iter().zip(&place))
        .map(|(limb, &(arm, far))| {
            let own = numbers.get(arm as usize).copied().unwrap_or(NO_ARM);
            let bend = match own {
                NO_ARM => 0.0,
                _ => {
                    let t = (far / arms[arm as usize].long).min(1.0);
                    t * t * (3.0 - 2.0 * t)
                }
            };
            Limb {
                at: limb.at,
                radius: limb.radius,
                parent: limb.parent.map_or(crate::NO_BRANCH, |parent| parent as u32),
                arm: own,
                bend,
            }
        })
        .collect();
    arms.retain(|arm| arm.long >= SHORTEST_M);
    (out, arms)
}

/// Where a point of the bark or the start of a branch belongs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub arm: u32,
    pub bend: f32,
    /// The nearest point of the middle line, and the wood's radius there.
    pub middle: Vec3,
    pub radius: f32,
}

/// The wood that holds the point `at`: the piece of a limb whose surface is
/// nearest to it.
pub fn held(limbs: &[Limb], at: Vec3) -> Held {
    let mut best = (
        f32::INFINITY,
        Held {
            arm: NO_ARM,
            bend: 0.0,
            middle: at,
            radius: 0.0,
        },
    );
    for limb in limbs {
        let Some(from) = limbs.get(limb.parent as usize) else {
            continue;
        };
        let way = limb.at - from.at;
        let t = ((at - from.at).dot(way) / way.length_squared().max(1e-9)).clamp(0.0, 1.0);
        let middle = from.at + way * t;
        let radius = from.radius + (limb.radius - from.radius) * t;
        let far = at.distance(middle) - radius;
        if far < best.0 {
            // The first piece of an arm leaves the trunk, which stands still.
            let bend = from.bend + (limb.bend - from.bend) * t;
            best = (
                far,
                Held {
                    arm: limb.arm,
                    bend,
                    middle,
                    radius,
                },
            );
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trunk_stands_and_the_arms_give_way_toward_their_tips() {
        let limb = |x: f32, z: f32, radius, parent| grow::Limb {
            at: Vec3::new(x, 0.0, z),
            radius,
            parent,
        };
        let limbs = [
            limb(0.0, 0.0, 1.0, None),
            limb(0.0, 3.0, 0.9, Some(0)),
            limb(1.0, 3.0, 0.3, Some(1)),
            limb(2.0, 3.0, 0.2, Some(2)),
            limb(3.0, 3.0, 0.1, Some(3)),
            limb(-0.3, 3.0, 0.2, Some(1)),
        ];
        let (limbs, arms) = arms_of(&limbs, &mut crate::Dice::new(1));
        assert_eq!(arms.len(), 1, "the stub on the left is too short");
        assert_eq!(limbs[1].arm, NO_ARM);
        assert_eq!((limbs[2].bend, limbs[4].bend), (0.0, 1.0));
        assert!((limbs[3].bend - 0.5).abs() < 1e-6);
        let tip = held(&limbs, Vec3::new(3.0, 0.1, 3.0));
        assert_eq!((tip.arm, tip.bend), (0, 1.0));
        assert_eq!(held(&limbs, Vec3::new(0.0, 0.9, 1.0)).arm, NO_ARM);
    }
}
