//! The fingers of a left hand beside the right hand's weapon.
//!
//! A hand that takes hold of a weapon or lets go of it opens and closes right
//! next to it, and a clip moves a free hand past it. A finger or the thumb would
//! often go through the weapon then. Such a finger bends or spreads just as far
//! as it has to.

use glam::Affine3A;

use crate::figure::Side;
use crate::finger::{Angles, Finger, PRESS};
use crate::grip::{BENDS, THUMB, close};
use crate::near::Field;
use crate::physique::Physique;
use crate::pose::Pose;

/// A hand with its palm this far from a weapon has no finger in it (metres).
const SPAN: f32 = 0.20;
/// How far the thumb and a finger go to the side for this (radians).
const SPREADS: [f32; 2] = [1.1, 0.25];
/// What a finger that is a millimetre too deep costs, a turn of one radian away
/// from the clip, and one away from where the finger was.
const COSTS: [f32; 3] = [1.0, 0.35, 0.25];
/// How far it looks for a way out in either direction (radians), and the steps
/// that it takes from there.
const LOOKS: [f32; 7] = [0.0, -0.35, 0.35, -0.7, 0.7, -1.1, 1.1];
const STEPS: [f32; 2] = [0.16, 0.07];
/// A finger this deep moves at once (metres). How fast the others go (radians
/// each second).
const LOST: f32 = 0.0022;
const SPEED: f32 = 20.0;

/// How far each finger is turned out of the weapon, from pose to pose.
#[derive(Debug, Clone, Default)]
pub struct Beside {
    by: [Angles; 5],
}

impl Beside {
    /// Turns the fingers of the left hand out of `weapon`, which hangs from the
    /// right one. `None` where they lie on it as they should.
    pub fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        weapon: Option<&Field>,
        step: f32,
    ) {
        let arm = &physique.arms[Side::Left.index()];
        let hand = pose.global[arm.hand];
        let back = pose.global[physique.arms[Side::Right.index()].weapon].inverse();
        let weapon = weapon.filter(|w| w.at(back.point(hand.point(arm.palm_middle.0))) < SPAN);
        if weapon.is_none() && self.by == [[0.0; 3]; 5] {
            return;
        }
        let most = SPEED * step.max(1e-3);
        let mut nodes: Vec<Affine3A> = pose.global.iter().map(|j| j.affine()).collect();
        let mut fingers = Vec::with_capacity(arm.fingers.len());
        for (number, finger) in arm.fingers.iter().enumerate() {
            let turns = finger.joints.map(|j| pose.local[j].turn);
            let was = self.by[number];
            let mut now = [0.0; 3];
            if let Some(weapon) = weapon {
                // A finger that is deeper than `most` is not felt to the end.
                let mut deep = |by: Angles, most: f32| {
                    let place = finger.place(&physique.skeleton, hand, finger.moved(turns, by));
                    finger.write(&mut nodes, place);
                    (finger.feel(&nodes, (back, weapon), (false, most)))
                        .map_or(f32::MAX, |feel| feel.deep)
                };
                let bends = finger.angles(&physique.skeleton, turns);
                now = way_out(&mut deep, limits(finger, number, bends), was);
                let slow = [0, 1, 2].map(|i| was[i] + (now[i] - was[i]).clamp(-most, most));
                // The weapon pushes a finger as fast as it comes.
                if deep(slow, f32::MAX) < LOST.max(deep(now, f32::MAX)) {
                    now = slow;
                }
            } else {
                now = [0, 1, 2].map(|i| was[i] + (now[i] - was[i]).clamp(-most, most));
            }
            self.by[number] = now;
            fingers.push(finger.moved(turns, now));
        }
        close(arm, pose, &fingers, 1.0);
        pose.update();
    }
}

/// How far a finger with these bends may turn to either side.
fn limits(finger: &Finger, number: usize, bends: Angles) -> [(f32, f32); 3] {
    let (limits, side) = if number == 0 {
        (THUMB, SPREADS[0])
    } else {
        (BENDS, SPREADS[1])
    };
    let lean = finger.nestle;
    let all = [limits[0], limits[1], (lean - side, lean + side)];
    [0, 1, 2].map(|i| {
        (
            (all[i].0 - bends[i]).min(0.0),
            (all[i].1 - bends[i]).max(0.0),
        )
    })
}

/// The smallest turns with which a finger is out of the weapon. `deep` tells how
/// deep it is in it, as far as that is not more than the depth that it is asked
/// for, and `was` is where it was.
fn way_out(
    deep: &mut dyn FnMut(Angles, f32) -> f32,
    limits: [(f32, f32); 3],
    was: Angles,
) -> Angles {
    if deep([0.0; 3], PRESS) <= PRESS {
        return [0.0; 3];
    }
    let held = |a: Angles| [0, 1, 2].map(|i| a[i].clamp(limits[i].0, limits[i].1));
    let square = |a: Angles| a.iter().map(|x| x * x).sum::<f32>();
    let mut cost = |a: Angles, least: f32| {
        let way = COSTS[1] * square(a) + COSTS[2] * square([0, 1, 2].map(|i| a[i] - was[i]));
        let left = (least - way) / COSTS[0];
        if left <= 0.0 {
            return f32::MAX;
        }
        let into = (deep(a, PRESS + 1e-3 * left.sqrt()) - PRESS).max(0.0) / 1e-3;
        COSTS[0] * into * into + way
    };
    let from = held(was);
    let mut best = (cost(from, f32::MAX), from);
    let mut look = |a: Angles, best: &mut (f32, Angles)| {
        let a = held(a);
        let now = cost(a, best.0);
        if now < best.0 {
            *best = (now, a);
        }
    };
    if best.0 > 1.0 {
        for knuckle in LOOKS {
            for spread in LOOKS {
                for middle in [0.0, -0.6, 0.6] {
                    look([knuckle, middle, spread], &mut best);
                }
            }
        }
    }
    for step in STEPS {
        for _ in 0..3 {
            let was = best.0;
            for i in 0..3 {
                for way in [step, -step] {
                    let mut a = best.1;
                    a[i] += way;
                    look(a, &mut best);
                }
            }
            if best.0 >= was {
                break;
            }
        }
    }
    best.1
}
