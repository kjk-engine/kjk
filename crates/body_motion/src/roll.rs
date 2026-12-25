//! Upper arms rolled as a shoulder rolls them.
//!
//! An elbow is a hinge. KOTOR's clips roll the upper arm so that the forearm
//! bends forward, within about 20 degrees. Jedi Academy's clips stray by up to
//! a quarter turn and more, because its thick sleeves hide it. The skin of a
//! bare arm is wrung by that. Here the upper arm turns about its own length
//! until its elbow bends nearly forward. The forearm, the hand and the weapon
//! keep their places.

use glam::{Quat, Vec3};

use crate::drive::Elbow;
use crate::pose::{Pose, eased, smooth};

/// How far from straight ahead an elbow may bend (radians).
const FREE: f32 = 0.4;
/// An arm bent less than the first has no way that it bends, and one bent
/// more than the second has (radians).
const BENT: (f32, f32) = (0.14, 0.45);
/// How fast the arm rolls (seconds).
const EASE_S: f32 = 0.035;
/// The fastest that it rolls (radians each second).
const QUICK: f32 = 12.0;
/// How much a roll away from the clip's counts against the way to it, where
/// the arm can roll there both ways round.
const HOME: f32 = 0.7;

/// The roll of one upper arm, from pose to pose (radians).
#[derive(Debug, Clone, Default)]
pub struct Roll {
    by: f32,
    begun: bool,
}

impl Roll {
    pub fn settle(&mut self, elbow: &Elbow, pose: &mut Pose, step: f32) {
        let by = &mut self.by;
        let (way, bent) = elbow.bend(pose);
        // The turn that is nearest to the last one and to the clip's.
        let near = *by + crate::drive::around(way - *by);
        let round = near - std::f32::consts::TAU.copysign(near - *by);
        let far = |to: f32| (to - *by).abs() + HOME * to.abs();
        let near = if far(round) < far(near) { round } else { near };
        let over = near - near.clamp(-FREE, FREE);
        let sure = smooth(BENT.0, BENT.1, bent);
        let wanted = *by + (over - *by) * sure;
        let most = QUICK * step.max(0.0);
        *by += if self.begun {
            ((wanted - *by) * eased(step, EASE_S)).clamp(-most, most)
        } else {
            wanted - *by
        };
        *by = crate::drive::around(*by);
        if by.abs() > 1e-3 {
            roll(elbow, pose, *by);
        }
        self.begun = true;
    }
}

fn roll(elbow: &Elbow, pose: &mut Pose, by: f32) {
    let along = (pose.at(elbow.fore) - pose.at(elbow.upper)).normalize_or(Vec3::Z);
    let (upper, fore) = (pose.global[elbow.upper].turn, pose.global[elbow.fore].turn);
    pose.turn(elbow.upper, Quat::from_axis_angle(along, by) * upper);
    pose.update();
    pose.turn(elbow.fore, fore);
    pose.update();
}
