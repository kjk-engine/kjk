//! Hands that lie on each other.
//!
//! The right arm goes out of the body first, and the left one goes round it
//! after that. Two things are left then. With folded arms the left upper arm may
//! come into the right hand that lies on it. And a left hand that the clip has
//! between the right one and the body, as behind the back, has no room there.
//! Each of them goes out, and the hand in front of it gives way.

use glam::Vec3;

use crate::apart::together;
use crate::arms::move_wrist;
use crate::figure::Side;
use crate::physique::Physique;
use crate::pose::{Pose, eased};
use crate::quiet::Speed;

/// How deep the bones of the hand may be in the arm or in the body (metres).
/// They have about this much skin round them.
const TOUCH: f32 = 0.012;
/// How far both hands go at most, out of the arm and out of the body (metres).
const MOST: (f32, f32) = (0.05, 0.08);
/// How much of the way leads to the front of the chest.
const AHEAD: f32 = 0.7;
/// How fast they follow (seconds).
const EASE_S: f32 = 0.05;
/// How often the deepest place is pushed out, and how many shares of the way
/// the other hand tries.
const TIMES: usize = 4;
const SHARES: usize = 4;
/// Where the hand begins along an arm, and the part of the forearm that a hand
/// lies on.
const HAND: f32 = 1.9;
const WRIST: f32 = 1.5;
/// Wrists that are farther apart than this do not lie on each other (metres).
const FAR: f32 = 0.30;

/// The way of a hand, and the share of it that the other one goes along.
#[derive(Debug, Clone, Default)]
struct Way {
    out: Vec3,
    share: f32,
}

/// The ways of both hands, from pose to pose.
#[derive(Debug, Clone, Default)]
pub(crate) struct Folded {
    squeezed: Way,
    arm: Way,
}

impl Folded {
    /// Hands that are not `free` hold something and stay.
    pub(crate) fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        free: bool,
        pace: (f32, Speed),
    ) {
        let wanted = |way: fn(&Physique, &Pose) -> Vec3, pose: &Pose| {
            if free {
                way(physique, pose)
            } else {
                Vec3::ZERO
            }
        };
        let out = wanted(out_of_body, pose);
        (self.squeezed).settle(physique, pose, (Side::Left, out), pace);
        let out = wanted(out_of_arm, pose);
        self.arm.settle(physique, pose, (Side::Right, out), pace);
    }
}

impl Way {
    fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (side, wanted): (Side, Vec3),
        (step, speed): (f32, Speed),
    ) {
        let eased = eased(step, EASE_S);
        let most = speed.most(step);
        self.out += ((wanted - self.out) * eased).clamp_length_max(most);
        if self.out.length() < 1e-3 {
            return;
        }
        let ways = |share: f32| {
            let mut ways = [self.out * share; 2];
            ways[side.index()] = self.out;
            ways
        };
        let was = together(physique, pose, [Vec3::ZERO; 2]);
        // The other hand goes along as little as it has to.
        let share = (0..SHARES)
            .map(|i| i as f32 / SHARES as f32)
            .find(|share| together(physique, pose, ways(*share)) < was + 1e-3)
            .unwrap_or(1.0);
        let most = most / self.out.length();
        self.share += ((share - self.share) * eased).clamp(-most, most);
        for (arm, by) in physique.arms.iter().zip(ways(self.share)) {
            if by.length_squared() > 1e-8 {
                move_wrist(arm, pose, pose.at(arm.hand) + by, None);
            }
        }
    }
}

/// The way of the left hand out of the body, where the right one lies on it.
fn out_of_body(physique: &Physique, pose: &Pose) -> Vec3 {
    let [left, right] = &physique.arms;
    if pose.at(left.hand).distance(pose.at(right.hand)) > FAR {
        return Vec3::ZERO;
    }
    let trunk = physique.solid.posed(pose);
    let hand: Vec<Vec3> = (left.reach.iter())
        .filter(|reach| reach.along > WRIST)
        .map(|reach| Physique::spot(&pose.global, reach.spot))
        .collect();
    let mut by = Vec3::ZERO;
    for _ in 0..TIMES {
        let deepest = (hand.iter())
            .filter_map(|p| trunk.depth(Side::Left, *p + by))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let Some((deep, out)) = deepest.filter(|d| d.0 > TOUCH) else {
            break;
        };
        by = (by + out * (deep - TOUCH)).clamp_length_max(MOST.1);
    }
    by
}

/// The way of the right hand out of the left upper arm, on the side of its own
/// wrist and to the front.
fn out_of_arm(physique: &Physique, pose: &Pose) -> Vec3 {
    let [left, right] = &physique.arms;
    let [top, end, wrist] = [left.upper, left.fore, right.hand].map(|j| pose.at(j));
    let bone = (end - top).normalize_or(Vec3::Z);
    let off = wrist - top;
    let beside = (off - bone * off.dot(bone)).normalize_or_zero();
    // The chest is on the other side of the hand.
    let chest = physique.skeleton.rest_global[left.chest].turn.inverse();
    let ahead = pose.global[left.chest].turn * chest * Vec3::Y;
    let out = (beside + AHEAD * ahead).normalize_or(ahead);
    let trunk = physique.solid.posed(pose);
    let hand: Vec<Vec3> = (right.reach.iter())
        .filter(|reach| reach.along > HAND)
        .map(|reach| Physique::spot(&pose.global, reach.spot))
        .collect();
    let mut far = 0.0;
    for _ in 0..TIMES {
        let deep = (hand.iter())
            .filter_map(|p| trunk.depth_in_upper(Side::Left, *p + out * far))
            .fold(0.0, f32::max);
        if deep <= TOUCH || far >= MOST.0 {
            break;
        }
        far = (far + deep - TOUCH).min(MOST.0);
    }
    out * far
}
