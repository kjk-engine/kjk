//! How quiet the clip keeps the arms.
//!
//! A hand that lies in the body often has two ways out that are about as long,
//! as behind a hip or in front of it. In a pose that only breathes, a hand that
//! changes from one to the other jumps for no reason that anybody sees. So the
//! corrections keep their way while the clip is quiet, and move slowly.

use glam::Vec3;

use crate::figure::Side;
use crate::physique::Physique;
use crate::pose::{Pose, smooth};

/// Up to the first speed an arm is quiet, and from the second on it moves
/// (metres each second).
const SPEEDS: (f32, f32) = (0.08, 0.40);
/// Up to the first speed a correction is slow, and from the second on it goes as
/// fast as it can (metres each second).
const RUSH: (f32, f32) = (0.40, 1.50);
/// How long an arm that comes to rest still counts as moving (seconds).
const LASTS_S: f32 = 0.12;
/// How fast the arms count as in the first pose, which nobody sees change
/// (metres each second).
const BEGINS: f32 = 2.0;
/// How fast a correction moves the hand of an arm that is quite still (metres
/// each second), and how much faster for each metre that the clip moves it.
const SLOW: (f32, f32) = (0.30, 2.0);
/// The places that an arm is looked at from: the chest, the hips and the
/// thighs.
const FROM: usize = 4;

/// How fast the clip moves each arm, from pose to pose.
#[derive(Debug, Clone, Default)]
pub(crate) struct Quiet {
    was: Option<[[[Vec3; 2]; FROM]; 2]>,
    speed: [f32; 2],
    /// The pose is the first one.
    begins: bool,
}

/// The speed that the clip has in an arm (metres each second).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Speed(f32);

impl Speed {
    /// How quiet the arm is (0 to 1).
    pub(crate) fn quiet(self) -> f32 {
        1.0 - smooth(SPEEDS.0, SPEEDS.1, self.0)
    }

    /// The most that a correction moves a hand in `step` seconds (metres). A
    /// clip that moves the arm hides a faster move.
    pub(crate) fn most(self, step: f32) -> f32 {
        let slow = 1.0 - smooth(RUSH.0, RUSH.1, self.0);
        (SLOW.0 + SLOW.1 * self.0) * step.max(0.0) / slow.max(1e-6)
    }
}

impl Quiet {
    /// How fast the arm of `side` is.
    pub(crate) fn arm(&self, side: Side) -> Speed {
        Speed(if self.begins {
            BEGINS
        } else {
            self.speed[side.index()]
        })
    }

    /// How fast the faster one is.
    pub(crate) fn both(&self) -> Speed {
        let [left, right] = [Side::Left, Side::Right].map(|side| self.arm(side).0);
        Speed(left.max(right))
    }

    /// Notes the clip's own pose. `begins`: it is the first one, which is
    /// settled several times.
    pub(crate) fn clip(&mut self, physique: &Physique, pose: &Pose, (step, begins): (f32, bool)) {
        let from = [
            physique.arms[0].chest,
            physique.pelvis,
            physique.legs[0].thigh,
            physique.legs[1].thigh,
        ];
        let now = [0, 1].map(|i| {
            let arm = &physique.arms[i];
            from.map(|joint| {
                let back = pose.global[joint].inverse();
                [arm.fore, arm.hand].map(|j| back.point(pose.at(j)))
            })
        });
        if let Some(was) = self.was.filter(|_| step > 1e-6) {
            for (speed, (was, now)) in self.speed.iter_mut().zip(was.iter().zip(&now)) {
                let far = (was.iter().flatten().zip(now.iter().flatten()))
                    .map(|(a, b)| a.distance(*b))
                    .fold(0.0, f32::max);
                *speed = (far / step).max(*speed * (-step / LASTS_S).exp());
            }
        }
        self.begins = begins;
        self.was = Some(now);
    }
}
