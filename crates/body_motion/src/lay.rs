//! A free hand that comes down on the floor.
//!
//! Jedi Academy's body has flat open hands, and it lies, rolls and gets up on
//! them. The new bodies close a free hand as their own ready stance does, so
//! they came down on their fists and lay a few centimetres too high. Near the
//! floor such a hand opens, and its palm turns to the floor.

use glam::{Quat, Vec3};

use crate::grip::close;
use crate::physique::Physique;
use crate::pose::{Pose, eased, smooth};

/// How high the palm is over the floor when the hand begins to open, and when
/// it is open (metres).
const OPENS: (f32, f32) = (0.32, 0.12);
/// The same for the palm that turns to the floor.
const TURNS: (f32, f32) = (0.20, 0.07);
/// How far down the palm must face to open and to turn, from not at all to all
/// the way.
const FACES: [(f32, f32); 2] = [(-0.7, -0.3), (0.2, 0.6)];
/// The most that the hand turns (radians).
const MOST: f32 = 0.6;
/// How fast the hand opens and turns (seconds).
const OPENS_S: f32 = 0.05;

/// How far each hand is open and turned (0 to 1).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Lay {
    begun: bool,
    hands: [[f32; 2]; 2],
}

impl Lay {
    /// The body is off the floor.
    pub(crate) fn lift(&mut self) {
        self.hands = Default::default();
    }

    /// `free` says which hands have nothing in them, and `bears` (0 to 1) how
    /// much the floor is at 0.
    pub(crate) fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        step: f32,
        (free, bears): ([bool; 2], f32),
    ) {
        let part = if self.begun {
            eased(step, OPENS_S)
        } else {
            1.0
        };
        self.begun = true;
        for (side, arm) in physique.arms.iter().enumerate() {
            let hand = pose.global[arm.hand];
            let (middle, faces) = (hand.point(arm.palm_middle.0), hand.turn * arm.palm_middle.1);
            let bears = if free[side] { bears } else { 0.0 };
            let ways = [OPENS, TURNS].into_iter().zip(FACES);
            for (now, ((high, low), (none, all))) in self.hands[side].iter_mut().zip(ways) {
                let wanted = smooth(high, low, middle.z) * smooth(none, all, -faces.z);
                *now += (bears * wanted - *now) * part;
            }
            let [open, turned] = self.hands[side];
            if open < 1e-3 {
                continue;
            }
            close(arm, pose, &arm.open, open);
            let flat = Quat::from_rotation_arc(faces.normalize_or(Vec3::NEG_Z), Vec3::NEG_Z);
            let angle = flat.angle_between(Quat::IDENTITY).max(1e-4);
            let turn = Quat::IDENTITY.slerp(flat, turned * (MOST / angle).min(1.0));
            pose.turn(arm.hand, turn * hand.turn);
            pose.update();
        }
    }
}
