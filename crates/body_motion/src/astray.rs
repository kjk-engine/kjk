//! The fingers of an empty hand that lies on the body.
//!
//! `arms` takes the hand out of the body as far as an arm may go. A clip that
//! was made for a slimmer body still leaves fingers in it, as with folded arms
//! or with hands on the hips. Such a finger bends or straightens until it lies
//! on the skin.

use glam::Vec3;

use crate::figure::Side;
use crate::finger::Angles;
use crate::grip::{BENDS, THUMB, close};
use crate::physique::Physique;
use crate::pose::{Pose, eased};
use crate::solid::Trunk;

/// The middle of a finger may be this deep in the body (metres). Its skin gives
/// way there.
const PRESSED: f32 = 0.002;
/// What a finger that is a centimetre too deep costs, a bend of one radian away
/// from the clip, and one away from where the finger was.
const COSTS: [f32; 3] = [4.0, 0.35, 0.3];
/// The bends of the knuckle that a finger tries (radians), and how much of that
/// the middle joint goes along when the finger closes.
const BENT: [f32; 8] = [0.0, -0.3, 0.3, -0.6, 0.6, 0.9, 1.2, 1.5];
const MIDDLE: f32 = 0.7;
/// The same for the thumb, whose joints go their own ways, and how far it goes
/// to the side.
const THUMBS: [f32; 5] = [0.0, -0.4, 0.4, -0.8, 0.8];
/// The steps from the best one of them.
const STEPS: [f32; 2] = [0.15, 0.07];
/// How far a knuckle goes back when the finger lies on something (radians).
const OPENS: f32 = -0.5;
/// How fast a finger follows (seconds), and at most (radians each second).
const FOLLOWS_S: f32 = 0.04;
const SPEED: f32 = 9.0;

/// How far the fingers of one hand are bent out of the body, from pose to pose.
#[derive(Debug, Clone, Default)]
pub struct Astray {
    by: [Angles; 5],
}

impl Astray {
    /// Bends the fingers of a hand out of the body. A hand that is not `free`
    /// has them where they belong.
    pub fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (side, free): (Side, bool),
        step: f32,
    ) {
        let arm = &physique.arms[side.index()];
        let hand = pose.global[arm.hand];
        let trunk = physique.solid.posed(pose);
        let mut fingers: Vec<_> = (arm.fingers.iter())
            .map(|finger| finger.joints.map(|j| pose.local[j].turn))
            .collect();
        let mut moved = false;
        for (number, finger) in arm.fingers.iter().enumerate() {
            let turns = fingers[number];
            let was = self.by[number];
            let deep = |by: Angles| {
                let place = finger.place(&physique.skeleton, hand, finger.moved(turns, by));
                into((&trunk, side), finger.line(place))
            };
            let mut wanted = [0.0; 3];
            if free && deep(wanted) > PRESSED {
                let bends = finger.angles(&physique.skeleton, turns);
                let (limits, tries) = if number == 0 {
                    ([THUMB[0], THUMB[1], (-SIDE, SIDE)], thumbs())
                } else {
                    ([(OPENS, BENDS[0].1), BENDS[1], (0.0, 0.0)], closes())
                };
                let limits = [0, 1, 2].map(|i| {
                    let bend = if i == 2 { 0.0 } else { bends[i] };
                    ((limits[i].0 - bend).min(0.0), (limits[i].1 - bend).max(0.0))
                });
                wanted = way_out(&deep, tries, limits, was);
            }
            let (share, most) = (eased(step, FOLLOWS_S), SPEED * step);
            let now = [0, 1, 2].map(|i| {
                let now = was[i] + ((wanted[i] - was[i]) * share).clamp(-most, most);
                if now.abs() < 1e-3 { 0.0 } else { now }
            });
            self.by[number] = now;
            if now != [0.0; 3] {
                fingers[number] = finger.moved(turns, now);
                moved = true;
            }
        }
        if moved {
            close(arm, pose, &fingers, 1.0);
            pose.update();
        }
    }
}

/// How far the thumb goes to the side (radians).
const SIDE: f32 = 0.8;

/// What a finger tries. Its middle joint closes with the knuckle.
fn closes() -> Vec<Angles> {
    (BENT.iter())
        .map(|&bend| [bend, MIDDLE * bend.max(0.0), 0.0])
        .collect()
}

/// What a thumb tries.
fn thumbs() -> Vec<Angles> {
    (THUMBS.iter())
        .flat_map(|&bend| THUMBS.iter().map(move |&side| [bend, 0.5 * bend, side]))
        .collect()
}

/// How deep the bones of a finger are in the body.
fn into((trunk, side): (&Trunk, Side), [low, middle, last, tip]: [Vec3; 4]) -> f32 {
    [low.lerp(middle, 0.6), middle, last, tip]
        .into_iter()
        .filter_map(|p| trunk.depth(side, p))
        .map(|(deep, _)| deep)
        .fold(0.0, f32::max)
}

/// The smallest turns with which a finger is out of the body: the best of
/// `tries` or of where it `was`, and a few steps from there.
fn way_out(
    deep: &dyn Fn(Angles) -> f32,
    tries: Vec<Angles>,
    limits: [(f32, f32); 3],
    was: Angles,
) -> Angles {
    let square = |a: Angles| a.iter().map(|x| x * x).sum::<f32>();
    let cost = |by: Angles| {
        let into = (deep(by) - PRESSED).max(0.0) / 0.01;
        let away = [0, 1, 2].map(|i| by[i] - was[i]);
        COSTS[0] * into * into + COSTS[1] * square(by) + COSTS[2] * square(away)
    };
    let mut best = (f32::MAX, [0.0; 3]);
    let look = |by: Angles, best: &mut (f32, Angles)| {
        let by = [0, 1, 2].map(|i| by[i].clamp(limits[i].0, limits[i].1));
        let now = cost(by);
        if now < best.0 {
            *best = (now, by);
        }
    };
    for by in tries.into_iter().chain([was]) {
        look(by, &mut best);
    }
    for step in STEPS {
        for i in 0..3 {
            for way in [step, -step] {
                let mut by = best.1;
                by[i] += way;
                look(by, &mut best);
            }
        }
    }
    best.1
}
