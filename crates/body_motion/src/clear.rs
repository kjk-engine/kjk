//! Hilts and guns out of the body.
//!
//! A clip that was made for a slimmer body has the end of a hilt in the belly
//! or a gun in the chest. The hand goes out with its weapon until the weapon
//! only touches the skin. The weapon keeps its direction.

use glam::Vec3;

use crate::arms::{Ahead, move_wrist};
use crate::near::Field;
use crate::physique::{Arm, Physique};
use crate::pose::{Pose, eased, smooth};
use crate::solid::Trunk;

/// How deep a hilt may lie in the body, because skin gives way, and how deep a
/// gun may (metres). The rods of a stock are only 1.5 cm thick, so a part of
/// one is gone from sight as soon as it lies any deeper.
const TOUCH: f32 = 0.008;
const STOCK: f32 = 0.0;
/// How far a hand goes at most (metres).
const MOST: f32 = 0.10;
/// How far a weapon that hits may be from where it does for that (metres).
pub(crate) const HITS: f32 = 0.04;
/// How fast it goes there and back (seconds).
const EASE_S: (f32, f32) = (0.03, 0.08);
/// How often the deepest point is pushed out.
const TIMES: usize = 8;
/// A point this deep may be past the middle of the body, where the nearest way
/// out is on the wrong side. One that is deeper than the second value goes out
/// to the side of its hand (metres).
const ASTRAY: (f32, f32) = (0.03, 0.06);

/// How far a hand has gone out with its weapon, from pose to pose.
#[derive(Debug, Clone, Default)]
pub(crate) struct Clear {
    ahead: Ahead,
    pushed: Vec3,
    begun: bool,
}

impl Clear {
    /// How far the hand is out of its way for that (metres), up to `HITS`.
    pub(crate) fn out(&self) -> f32 {
        self.pushed.length().min(HITS)
    }

    pub(crate) fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (arm, weapon, gun): (&Arm, &Field, bool),
        step: f32,
    ) {
        let touch = if gun { STOCK } else { TOUCH };
        let held = (arm, weapon, touch);
        let mut wanted = way_out(&physique.solid.posed(pose), held, pose);
        // A hand that sets out when the weapon is in the body is late.
        if let Some(soon) = self.ahead.of(pose, step) {
            let then = way_out(&physique.solid.posed(&soon), held, &soon);
            if then.length() > wanted.length() {
                wanted = then;
            }
        }
        let ease_s = if wanted.length() > self.pushed.length() {
            EASE_S.0
        } else {
            EASE_S.1
        };
        let share = if self.begun { eased(step, ease_s) } else { 1.0 };
        self.pushed += (wanted - self.pushed) * share;
        self.begun = true;
        if self.pushed.length() > 1e-3 {
            let wrist = pose.at(arm.hand) + self.pushed;
            move_wrist(arm, pose, wrist, None);
        }
    }
}

/// How far a hand has to go so that its weapon is at most `touch` deep in the
/// body (metres).
fn way_out(trunk: &Trunk, (arm, weapon, touch): (&Arm, &Field, f32), pose: &Pose) -> Vec3 {
    let hangs = pose.global[arm.weapon];
    let points: Vec<Vec3> = weapon.points.iter().map(|&p| hangs.point(p)).collect();
    let mut by = Vec3::ZERO;
    let mut best = (f32::MAX, by);
    for time in 0..=TIMES {
        let deepest = (points.iter())
            .filter_map(|&p| {
                trunk
                    .depth(arm.side, p + by)
                    .map(|(depth, out)| (depth, out, p + by))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let Some((depth, mut out, p)) = deepest.filter(|d| d.0 > touch) else {
            return by;
        };
        if depth < best.0 {
            best = (depth, by);
        }
        if time == TIMES {
            break;
        }
        let astray = smooth(ASTRAY.0, ASTRAY.1, depth);
        if astray > 0.0 {
            let to_hand = (hangs.at + by - p).normalize_or(out);
            out = out.lerp(to_hand, astray).normalize_or(to_hand);
        }
        by = (by + out * (depth - touch + 0.002)).clamp_length_max(MOST);
    }
    best.1
}
