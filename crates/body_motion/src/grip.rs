//! A hand closed round a weapon.
//!
//! `Physique::grasp` closes a hand round the grip of a weapon once, when the
//! weapon is taken. The weapon moves in the hand until the palm touches it.
//! Then each finger bends until every part of it lies on the grip, and the
//! thumb closes from the other side. `hold` and `second` lay the hand round
//! the weapon in every pose.

use glam::{Affine3A, Quat, Vec3};
use std::f32::consts::TAU;

use crate::figure::Side;
use crate::finger::{Angles, Finger, PRESS};
use crate::guard::Guard;
use crate::hold::FITS;
use crate::near::Field;
use crate::physique::{Arm, Physique};
use crate::pose::{Joint, Pose};
use crate::spread::each;

/// The most that the weapon is moved in the hand: out of the palm, along the
/// fingers, and across them on a gun, whose grip has one place for the index
/// finger (metres). A hand goes half as far up a grip, and half as much
/// farther down it.
const SHIFT: [f32; 3] = [0.028, 0.02, 0.036];
/// How far a hilt lies behind the knuckle of the middle finger, at least and
/// at most, and the best place for it (metres).
const BEHIND: ([f32; 2], f32) = ([0.03, 0.06], 0.047);
/// How far a hilt leans away from how it lies in a hand at rest (radians).
const LEAN: f32 = 0.26;
/// How far a knuckle and a middle joint bend (radians).
pub(crate) const BENDS: [(f32, f32); 2] = [(-0.15, 1.65), (0.0, 1.9)];
/// The same for the thumb.
pub(crate) const THUMB: [(f32, f32); 2] = [(-0.7, 1.1), (-0.1, 1.2)];
/// How far a finger and the thumb go to the side (radians).
const SPREAD: [f32; 2] = [0.14, 0.9];
/// How much too deep a finger must be to cost as much as a gap of 6 mm
/// (metres).
const HARD: f32 = 0.0004;
/// A finger this deep in a weapon that turns in the hand looks for another
/// place (metres).
const LOST: f32 = 0.0022;
/// The thickness of the bow round a trigger, which the other fingers stay
/// under (metres).
const BOW: f32 = 0.006;
/// How far the knuckle and the middle joint of a finger that holds something
/// bend together at least (radians).
const ROUND: f32 = 1.75;
/// The same under the front of a gun, which is wider than a grip.
const LOOSE: f32 = 0.5;
/// The thickness of a finger, for the thumb that lies on it (metres).
const THICK: f32 = 0.0075;

/// A thumb that costs more than this does not come round the grip.
/// The weapon is then tried farther out of the palm, and farther toward the ends
/// of the fingers, so that the fork of the hand comes behind it (metres).
const REACHES: f32 = 15.0;
const ROOM: [f32; 5] = [0.003, 0.005, 0.007, 0.009, 0.011];
const FORWARD: [f32; 4] = [0.0, 0.006, 0.012, 0.018];
/// How many of the best places are also tried farther toward the ends of the
/// fingers.
const FORWARD_PLACES: usize = 2;
/// How far the end of the thumb has to be round the grip of a gun (metres), and
/// what it costs when it lies on the side of the fingers instead, or behind a
/// hilt.
const ROUND_GRIP: f32 = 0.012;
const BESIDE_FINGERS: f32 = 100.0;
/// How far round a hilt the end of the thumb has to be from where the fingers
/// begin (degrees).
const OVER: f32 = 50.0;
/// How far the palm may be off the grip of a gun (metres). A place where it is
/// farther off costs much more than one with a finger too deep.
const OFF: f32 = 0.009;

/// How far the bones of a finger stay out of a weapon at least (metres). A
/// thin plate is never deep, so the skin alone does not tell that a finger
/// goes through it.
const BONES: f32 = 0.002;
/// Half of the thickness of a finger (metres).
const FINGER: f32 = 0.01;
/// How far from the middle of a hilt a part of it counts as a cross-guard, and
/// how near to that place it must be (metres).
const GUARD: (f32, f32) = (0.065, 0.004);
/// How far a hilt may lie beside the weapon's origin before a hand goes to its
/// middle (metres).
const BESIDE: f32 = 0.01;

/// A weapon that has moved less than this in the hand has not moved, seen
/// `FIST` away from the hand's joint (metres).
const STILL: f32 = 0.0004;
const FIST: f32 = 0.08;
/// How a thumb and a finger bend to let a weapon turn over in the hand. The
/// first that is not in its way is taken.
const LETS: [[Angles; 6]; 2] = [
    [
        [0.0, 0.3, 0.0],
        [-0.35, 0.1, 0.0],
        [-0.6, 0.0, 0.0],
        [-0.3, 0.2, 0.5],
        [-0.3, 0.2, -0.5],
        [-0.3, 0.2, 0.8],
    ],
    [
        [0.5, 0.7, 0.0],
        [0.4, 0.5, 0.0],
        [0.3, 0.35, 0.0],
        [0.2, 0.2, 0.0],
        [0.05, 0.15, 0.0],
        [-0.1, 0.05, 0.0],
    ],
];
/// Fingers that bend less than this have come to rest (radians).
const SETTLED: f32 = 0.03;
/// A finger that lies well costs less than the first of these. It stays where
/// it is until the weapon has moved so far that it costs this much more.
const LIES_WELL: f32 = 4.0;
const WORSE: f32 = 0.2;

/// How the fingers of a hand lie on its weapon, from pose to pose.
#[derive(Debug, Clone, Default)]
pub(crate) struct Lying {
    /// Where the weapon was in the hand when all of them had come to rest.
    rest: Option<Joint>,
    /// What each finger cost when it had closed last.
    costs: [f32; 5],
    /// The finger that closes anew in the next pose, even if it lies well.
    turn: usize,
}

impl Lying {
    /// The fingers have to look at the weapon again in the next pose.
    pub(crate) fn wakes(&mut self) {
        self.rest = None;
    }
}

/// What a hand is closed round.
#[derive(Debug, Clone, Copy)]
pub struct Grip<'a> {
    pub weapon: &'a Field,
    /// The index finger lies at a trigger.
    pub gun: bool,
    /// The weapon's turn under the hand in its ready stance.
    pub turn: Quat,
}

/// One hand closed round one weapon.
#[derive(Debug, Clone)]
pub struct Grasp {
    pub side: Side,
    /// How the weapon hangs from the hand.
    pub hang: Joint,
    /// How far that is from the place that the weapon has at rest, in the
    /// hand's space.
    pub shift: Vec3,
    /// The point of the weapon that the hand holds, in the weapon's space. It
    /// is the weapon's own origin, unless the hilt is not there.
    pub held: Vec3,
    /// How much farther the palm comes out when the fingers are closed
    /// (metres).
    pub swell: f32,
    /// How far each finger is bent, the thumb first.
    pub angles: Vec<Angles>,
    /// The same hand round a hilt that a clip has turned about, with the
    /// blade at the little finger. `None` for a gun.
    pub other_end: Option<OtherEnd>,
    pub gun: bool,
    /// The opening round the trigger.
    pub guard: Option<Guard>,
    /// How far the weapon may slide along itself through the fist, back and
    /// forth (metres). A long handle can be held at another place.
    pub slides: [f32; 2],
}

impl Grasp {
    /// How far a weapon that has the turn `turn` under the hand moves so that
    /// the hand still holds the same point of it.
    pub(crate) fn keeps(&self, turn: Quat) -> Vec3 {
        self.hang.turn * self.held - turn * self.held
    }

    /// How much the end of a finger that holds a gun lies on the palm's side of
    /// the grip, at most (-1 to 1, `same_side`).
    pub fn curls_beside(&self, physique: &Physique, weapon: &Field) -> f32 {
        let arm = &physique.arms[self.side.index()];
        let hand = physique.skeleton.rest_global[arm.hand];
        let back = hand.then(self.hang).inverse();
        let faces = back.turn * (hand.turn * arm.palm_middle.1);
        (arm.fingers.iter().zip(&self.angles).skip(2))
            .map(|(finger, a)| {
                finger.line(finger.place(&physique.skeleton, hand, finger.turns(*a)))
            })
            .map(|line| same_side(line, (back, faces), weapon))
            .fold(-1.0, f32::max)
    }

    /// How far the bones of the fingers stay out of the weapon (metres). It is
    /// negative when one of them goes through it.
    pub fn bones_out(&self, physique: &Physique, weapon: &Field) -> f32 {
        let arm = &physique.arms[self.side.index()];
        let hand = physique.skeleton.rest_global[arm.hand];
        let back = hand.then(self.hang).inverse();
        (arm.fingers.iter().zip(&self.angles))
            .map(|(finger, a)| {
                finger.line(finger.place(&physique.skeleton, hand, finger.turns(*a)))
            })
            .map(|line| through(line, back, weapon))
            .fold(f32::MAX, f32::min)
    }

    /// How far the end of the thumb lies on the far side of a gun's grip, away
    /// from the knuckles (metres). It is negative for a thumb that lies on the
    /// same side as the fingers.
    pub fn thumb_round(&self, physique: &Physique) -> f32 {
        let arm = &physique.arms[self.side.index()];
        let hand = physique.skeleton.rest_global[arm.hand];
        thumb_round(
            (physique, arm),
            (hand, hand.then(self.hang).inverse()),
            &self.angles,
        )
    }

    /// How far round a hilt the end of the thumb lies from where the fingers
    /// begin (degrees). It is about 0 for a thumb that lies beside them on the
    /// same side of the hilt.
    pub fn thumb_over(&self, physique: &Physique, hilt: &Field) -> f32 {
        let arm = &physique.arms[self.side.index()];
        let hand = physique.skeleton.rest_global[arm.hand];
        let lines = all_lines((physique, arm), hand, &self.angles);
        thumb_over(&lines, hand.then(self.hang).inverse(), hilt)
    }
}

/// The bones of the thumb and the fingers of `arm`, bent by `angles` on the hand
/// `hand`.
fn all_lines((physique, arm): (&Physique, &Arm), hand: Joint, angles: &[Angles]) -> Vec<[Vec3; 4]> {
    (arm.fingers.iter().zip(angles))
        .map(|(finger, a)| finger.line(finger.place(&physique.skeleton, hand, finger.turns(*a))))
        .collect()
}

/// `Grasp::thumb_over` of fingers that lie along `lines`. `back` takes the
/// model into the hilt's space.
fn thumb_over(lines: &[[Vec3; 4]], back: Joint, hilt: &Field) -> f32 {
    let [.., middle, end] = lines[0];
    let thumb = hilt.slope(back.point(middle.lerp(end, 0.5))).with_z(0.0);
    let over = thumb
        .normalize_or_zero()
        .dot(finger_side(lines, back, hilt));
    over.clamp(-1.0, 1.0).acos().to_degrees()
}

/// The side of a hilt that the index finger and the one beside it begin on:
/// the way out of the hilt there.
fn finger_side(lines: &[[Vec3; 4]], back: Joint, hilt: &Field) -> Vec3 {
    (lines[1..3].iter())
        .map(|line| hilt.slope(back.point(line[0].lerp(line[1], 0.5))))
        .sum::<Vec3>()
        .with_z(0.0)
        .normalize_or_zero()
}

/// `Grasp::thumb_round` of fingers bent by `angles` on the hand `hand`. `back`
/// takes the model into the gun's space.
fn thumb_round(
    (physique, arm): (&Physique, &Arm),
    (hand, back): (Joint, Joint),
    angles: &[Angles],
) -> f32 {
    let lines = all_lines((physique, arm), hand, angles);
    let knuckles: f32 = lines[1..].iter().map(|l| back.point(l[0]).x).sum();
    let [.., middle, end] = lines[0];
    -back.point(middle.lerp(end, 0.5)).x * knuckles.signum()
}

/// A hand that has closed round a weapon in one place.
#[derive(Debug, Default)]
struct Closed {
    /// How far the weapon lies from where it hangs, in the hand's space.
    shift: Vec3,
    angles: Vec<Angles>,
    /// What the whole hand costs, and what its thumb does.
    cost: f32,
    thumb: f32,
    /// `Fist::over`.
    over: Option<Vec3>,
}

/// A hand closed round a hilt that lies in it the other way round.
#[derive(Debug, Clone)]
pub struct OtherEnd {
    /// The hilt's turn under the hand.
    pub turn: Quat,
    pub swell: f32,
    pub angles: Vec<Angles>,
}

/// What a hand does on a weapon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A fist round a hilt.
    Hilt,
    /// A shooting hand round the grip of a gun.
    Gun,
    /// An open hand under the front of a gun.
    Support,
    /// The left hand round the right fist.
    Cup,
}

/// What a finger is to do on a weapon.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Task {
    /// Lie round the grip with every part.
    Wrap,
    /// Lie at the trigger, only a little bent.
    Trigger,
    /// Press from the other side, off the fingers.
    Thumb,
}

/// One finger, and what it closes on.
struct Closer<'a> {
    physique: &'a Physique,
    finger: &'a Finger,
    /// The hand in the model, and what takes the model into the weapon.
    hand: Joint,
    back: Joint,
    weapon: &'a Field,
    /// The opening round the trigger of a gun.
    guard: Option<&'a Guard>,
    /// The way that the palm faces, in the weapon's space.
    faces: Vec3,
    task: Task,
    kind: Kind,
    /// The bends of the fingers beside it.
    beside: Option<[f32; 2]>,
    /// The lines of the other fingers, which the thumb stays off.
    lines: &'a [[Vec3; 4]],
}

impl Closer<'_> {
    /// Bends the finger in `nodes`. Returns its bones as lines.
    fn bend(&self, nodes: &mut [Affine3A], angles: Angles) -> [Vec3; 4] {
        let skeleton = &self.physique.skeleton;
        let joints = self
            .finger
            .place(skeleton, self.hand, self.finger.turns(angles));
        self.finger.write(nodes, joints);
        self.finger.line(joints)
    }

    /// How deep the finger is in the weapon.
    fn depth(&self, nodes: &mut [Affine3A], angles: Angles) -> f32 {
        self.bend(nodes, angles);
        self.finger
            .feel(nodes, (self.back, self.weapon), (false, f32::MAX))
            .map_or(f32::MAX, |feel| feel.deep)
    }

    /// How far a bend is from what is wanted. `hard` is how much deeper than
    /// allowed a finger must be to cost one (metres).
    fn cost(&self, nodes: &mut [Affine3A], angles: Angles, hard: f32) -> f32 {
        let line = self.bend(nodes, angles);
        let shape = self.shape(angles, hard, line);
        self.touches(nodes, shape, hard, (false, f32::MAX))
            .unwrap_or(f32::MAX)
    }

    /// What a bend costs with where the skin is, which is `shape` without
    /// it. A `quick` look takes half of the skin. None when it costs more
    /// than `most`, which is often clear after a few points.
    fn touches(
        &self,
        nodes: &[Affine3A],
        shape: f32,
        hard: f32,
        (quick, most): (bool, f32),
    ) -> Option<f32> {
        if shape > most {
            return None;
        }
        let deepest = PRESS + hard * (most - shape).sqrt();
        let feel = self
            .finger
            .feel(nodes, (self.back, self.weapon), (quick, deepest))?;
        let deep = ((feel.deep - PRESS).max(0.0) / hard).powi(2);
        let shares = match self.task {
            Task::Wrap => [0.25, 0.6, 1.0],
            Task::Trigger if self.guard.is_some() => [0.0; 3],
            Task::Trigger => [0.0, 0.0, 0.3],
            // A hilt lies in the fork of the hand.
            Task::Thumb if self.kind == Kind::Hilt => [0.15, 0.3, 1.0],
            Task::Thumb => [0.0, 0.3, 1.0],
        };
        let gaps: f32 = (feel.gap.iter().zip(shares))
            .map(|(gap, share)| share * (gap.clamp(0.0, 0.03) / 0.006).powi(2))
            .sum();
        Some(deep + gaps + shape).filter(|cost| *cost <= most)
    }

    /// What a bend costs without where the skin is.
    fn shape(&self, angles: Angles, hard: f32, line: [Vec3; 4]) -> f32 {
        let [knuckle, middle, spread] = angles;
        let off = |x: f32, from: f32, wide: f32| ((x - from) / wide).powi(2);
        let beside = self
            .beside
            .map_or(0.0, |b| off(knuckle, b[0], 0.2) + off(middle, b[1], 0.25));
        let through = BONES - through(line, self.back, self.weapon);
        let through = (through.max(0.0) / 0.0008).powi(2).min(90.0);
        let shape = match self.task {
            Task::Wrap => {
                // Straight fingers beside a grip do not hold it.
                let least = if self.kind == Kind::Support {
                    LOOSE
                } else {
                    ROUND
                };
                let open = (least - knuckle - middle).max(0.0);
                let trigger = self.guard.map_or(0.0, |guard| {
                    let into = (0..12)
                        .map(|i| line[i / 4].lerp(line[i / 4 + 1], (i % 4 + 1) as f32 / 4.0))
                        .map(|p| THICK + BOW - guard.from(self.back.point(p)))
                        .fold(0.0, f32::max);
                    (into / 0.0012).powi(2).min(60.0)
                });
                let beside = if self.kind == Kind::Gun {
                    let side = same_side(line, (self.back, self.faces), self.weapon);
                    3.0 * ((side - 0.4).max(0.0) / 0.2).powi(2)
                } else {
                    0.0
                };
                (open / 0.3).powi(2)
                    + trigger
                    + beside
                    + 0.3 * off(middle, 0.3 + 0.9 * knuckle, 0.5)
                    + 0.8 * off(spread, self.finger.nestle, 0.08)
            }
            Task::Trigger => {
                // The end of the finger lies in the opening.
                let there = match self.guard {
                    Some(guard) => {
                        let tip = self.back.point(line[2].lerp(line[3], 0.7));
                        ((tip - guard.middle) / Vec3::new(0.012, 0.01, 0.007))
                            .length_squared()
                            .min(30.0)
                    }
                    None => 0.0,
                };
                there
                    + 0.3
                        * (off(knuckle, 0.6, 0.3)
                            + off(middle, 0.75, 0.35)
                            + 0.6 * off(spread, 0.0, 0.1))
            }
            // The pad rests on the frame, clear of the trigger opening.
            Task::Thumb if self.kind == Kind::Cup => {
                let tip = self.back.point(line[3]);
                let along = self.back.turn * (line[3] - line[1]).normalize_or_zero();
                let frame = self.guard.map_or(Vec3::new(0.0, 0.04, 0.065), |g| {
                    g.middle + Vec3::new(0.0, -0.016, 0.024)
                });
                ((tip.x + 0.026) / 0.006).powi(2)
                    + ((tip.y - frame.y) / 0.015).powi(2)
                    + ((tip.z - frame.z) / 0.007).powi(2)
                    + (along - Vec3::Y).length_squared() * 5.0
                    + off(middle, 0.15, 0.45)
            }
            // It lies along the near side.
            Task::Thumb if self.kind == Kind::Support => {
                0.35 * off(knuckle, 0.0, 0.4)
                    + 0.35 * off(spread, 0.0, 0.4)
                    + 0.35 * off(middle, 0.2, 0.4)
            }
            Task::Thumb => {
                let mut into = 0.0f32;
                let mut near_tip = 0.1f32;
                for (number, other) in self.lines.iter().enumerate() {
                    for i in 0..3 {
                        for j in 0..3 {
                            let near = between([line[i], line[i + 1]], [other[j], other[j + 1]]);
                            into = into.max(2.0 * THICK - near);
                            // The index finger or the one after it, past its
                            // middle joint.
                            if i == 2 && j > 0 && number < 2 {
                                near_tip = near_tip.min(near);
                            }
                        }
                    }
                }
                // The end of the thumb closes the ring with the fingers.
                let off_ring = (near_tip - 2.4 * THICK).max(0.0);
                // Round a gun's grip the thumb comes to the side away from
                // the knuckles, and round a hilt to the side away from the
                // palm.
                let tip = self.back.point(line[2].lerp(line[3], 0.5));
                let same_side = if self.kind == Kind::Gun {
                    let knuckles = self
                        .lines
                        .iter()
                        .map(|l| self.back.point(l[0]).x)
                        .sum::<f32>();
                    ((tip.x * knuckles.signum() + 0.014) / 0.008).max(0.0)
                } else {
                    ((0.008 - tip.dot(self.faces.with_z(0.0))) / 0.008).max(0.0)
                };
                let most = if self.kind == Kind::Gun { 150.0 } else { 30.0 };
                (into.max(0.0) / (2.0 * hard)).powi(2)
                    + same_side.powi(2).min(most)
                    + (off_ring / 0.02).powi(2)
                    + 0.35 * off(knuckle, 0.25, 0.5)
                    + 0.35 * off(spread, 0.0, 0.4)
                    + 0.2 * off(middle, 0.45, 0.5)
            }
        };
        shape + beside + through
    }

    fn held(&self, angles: Angles) -> Angles {
        let (limits, side) = if self.task == Task::Thumb {
            (THUMB, SPREAD[1])
        } else {
            (BENDS, SPREAD[0])
        };
        let lean = self.finger.nestle;
        [
            angles[0].clamp(limits[0].0, limits[0].1),
            angles[1].clamp(limits[1].0, limits[1].1),
            angles[2].clamp(lean - side, lean + side),
        ]
    }

    /// The best of a wide search. A `quick` one only tells what it costs.
    fn search(&self, nodes: &mut [Affine3A], quick: bool) -> (Angles, f32) {
        let thumb = self.task == Task::Thumb;
        let limits = if thumb { THUMB } else { BENDS };
        let count = if quick { 7 } else { 9 };
        let steps = |(low, high): (f32, f32)| {
            (0..count).map(move |i| low + (high - low) * i as f32 / (count - 1) as f32)
        };
        let lean = [self.finger.nestle];
        let sides: &[f32] = if thumb {
            &[-0.8, -0.4, 0.0, 0.4, 0.8]
        } else {
            &lean
        };
        // The steps are wide, so a finger that is a little too deep may
        // still be next to the best place.
        let mut found: Vec<(Angles, f32)> = Vec::new();
        for knuckle in steps(limits[0]) {
            for middle in steps(limits[1]) {
                for &spread in sides {
                    let angles = [knuckle, middle, spread];
                    found.push((angles, self.cost(nodes, angles, 0.003)));
                }
            }
        }
        found.sort_by(|a, b| a.1.total_cmp(&b.1));
        if quick {
            return found[0];
        }
        // The best few that are not beside each other.
        let mut starts: Vec<Angles> = Vec::new();
        for (angles, _) in found {
            let apart = |other: &Angles| {
                (0..3)
                    .map(|i| (other[i] - angles[i]).abs())
                    .fold(0.0, f32::max)
                    > 0.45
            };
            if starts.iter().all(apart) {
                starts.push(angles);
            }
            if starts.len() == if thumb { 8 } else { 4 } {
                break;
            }
        }
        (starts.into_iter())
            .map(|from| self.refine(nodes, from, (0.15, 0.004)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or(([0.0; 3], f32::MAX))
    }

    /// Looks everywhere, but only as long as one frame has time for it: for a
    /// finger that is in the way of a weapon which moves under the hand. The
    /// steps are wide, and only the best two places are refined.
    fn look(&self, nodes: &mut [Affine3A]) -> (Angles, f32) {
        const COUNT: usize = 7;
        let thumb = self.task == Task::Thumb;
        let limits = if thumb { THUMB } else { BENDS };
        let step =
            |(low, high): (f32, f32), i: usize| low + (high - low) * i as f32 / (COUNT - 1) as f32;
        let lean = [self.finger.nestle];
        let sides: &[f32] = if thumb {
            &[0.0, -0.4, 0.4, -0.8, 0.8]
        } else {
            &lean
        };
        let mut best = [([0.0; 3], f32::MAX); 2];
        for &spread in sides {
            for (i, j) in (0..COUNT * COUNT).map(|i| (i % COUNT, i / COUNT)) {
                let angles = [step(limits[0], i), step(limits[1], j), spread];
                let line = self.bend(nodes, angles);
                let shape = self.shape(angles, HARD, line);
                let Some(cost) = self.touches(nodes, shape, HARD, (true, best[1].1)) else {
                    continue;
                };
                // Not two that are beside each other.
                let beside = (0..3).all(|i| (best[0].0[i] - angles[i]).abs() < 0.45);
                if cost < best[0].1 {
                    if !beside {
                        best[1] = best[0];
                    }
                    best[0] = (angles, cost);
                } else if !beside {
                    best[1] = (angles, cost);
                }
            }
        }
        (best.into_iter().filter(|b| b.1 < f32::MAX))
            .map(|(from, _)| self.walk(nodes, from, (0.12, 0.014), false))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or(([0.0; 3], f32::MAX))
    }

    /// Walks downhill from `from` with steps that shrink.
    fn refine(&self, nodes: &mut [Affine3A], from: Angles, steps: (f32, f32)) -> (Angles, f32) {
        self.walk(nodes, from, steps, false)
    }

    /// `refine`. A `light` walk feels only with half of the skin.
    fn walk(
        &self,
        nodes: &mut [Affine3A],
        from: Angles,
        (mut step, last): (f32, f32),
        light: bool,
    ) -> (Angles, f32) {
        /// Each way and its opposite. The last two are tried only when the
        /// others have found nothing.
        const WAYS: [Angles; 5] = [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.5],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
        ];
        let from = self.held(from);
        let line = self.bend(nodes, from);
        let shape = self.shape(from, HARD, line);
        let cost = self.touches(nodes, shape, HARD, (light, f32::MAX));
        let mut best = (from, cost.unwrap_or(f32::MAX));
        while step > last {
            let start = best.1;
            for (number, way) in WAYS.into_iter().enumerate() {
                if number > 2 && best.1 < start {
                    break;
                }
                let from = best.0;
                for sign in [step, -step] {
                    let angles = self.held([0, 1, 2].map(|i| from[i] + way[i] * sign));
                    if angles == from {
                        continue;
                    }
                    let line = self.bend(nodes, angles);
                    let shape = self.shape(angles, HARD, line);
                    let found = if light {
                        self.touches(nodes, shape, HARD, (true, best.1))
                    } else {
                        // A quick look sorts out most of the tries.
                        let quick = (true, 1.1 * best.1 + 0.02);
                        (self.touches(nodes, shape, HARD, quick))
                            .and_then(|_| self.touches(nodes, shape, HARD, (false, best.1)))
                    };
                    if let Some(cost) = found.filter(|cost| *cost < best.1) {
                        best = (angles, cost);
                        break;
                    }
                }
            }
            if best.1 > 0.9 * start - 0.02 {
                step *= 0.5;
            }
        }
        best
    }
}

/// How much the end of a finger lies on the side of a gun's grip that the palm
/// lies on (-1 to 1). It is about 0 at the front of the grip. `back` takes the
/// model into the gun's space, where the palm looks along `faces`.
fn same_side(line: [Vec3; 4], (back, faces): (Joint, Vec3), weapon: &Field) -> f32 {
    let end = back.point(line[2].lerp(line[3], 0.85));
    -weapon.slope(end).dot(faces.with_z(0.0).normalize_or_zero())
}

/// How far the bones of a finger are from a weapon where they come nearest to
/// it (metres). It is below zero when they go into it. `back` takes the model
/// into the weapon's space. The end of the finger does not count.
fn through(line: [Vec3; 4], back: Joint, weapon: &Field) -> f32 {
    (0..12)
        .map(|i| {
            let along = (i % 4 + 1) as f32 / 4.0;
            let along = if i > 7 { 0.85 * along } else { along };
            line[i / 4].lerp(line[i / 4 + 1], along)
        })
        .map(|p| weapon.at(back.point(p)))
        .fold(f32::MAX, f32::min)
}

/// The least distance between two lines.
fn between([a, b]: [Vec3; 2], [c, d]: [Vec3; 2]) -> f32 {
    let (u, v, w) = (b - a, d - c, a - c);
    let (uu, uv, vv) = (u.dot(u), u.dot(v), v.dot(v));
    let (uw, vw) = (u.dot(w), v.dot(w));
    let under = (uu * vv - uv * uv).max(1e-12);
    let s = ((uv * vw - vv * uw) / under).clamp(0.0, 1.0);
    let t = ((uv * s + vw) / vv.max(1e-12)).clamp(0.0, 1.0);
    let s = ((uv * t - uw) / uu.max(1e-12)).clamp(0.0, 1.0);
    (a + u * s).distance(c + v * t)
}

/// What closes a whole hand: where it is, the weapon, and whether its index
/// finger lies at a trigger.
pub(crate) struct Fist<'a> {
    pub physique: &'a Physique,
    pub arm: &'a Arm,
    /// The hand in the model.
    pub hand: Joint,
    /// Takes the model into the weapon's space.
    pub back: Joint,
    pub weapon: &'a Field,
    pub guard: Option<&'a Guard>,
    pub kind: Kind,
    /// The fingers of a hand that holds the weapon well, to begin from. Empty
    /// where nobody knows them.
    pub well: &'a [Angles],
    /// The side of a wide hilt that the thumb goes to, where that is not the
    /// way that the palm faces.
    pub over: Option<Vec3>,
}

impl<'a> Fist<'a> {
    fn closer(
        &'a self,
        number: usize,
        beside: Option<[f32; 2]>,
        lines: &'a [[Vec3; 4]],
    ) -> Closer<'a> {
        Closer {
            physique: self.physique,
            finger: &self.arm.fingers[number],
            hand: self.hand,
            back: self.back,
            weapon: self.weapon,
            guard: self.guard,
            faces: (self.over.filter(|_| number == 0))
                .unwrap_or_else(|| self.back.turn * (self.hand.turn * self.arm.palm_middle.1)),
            task: match number {
                0 => Task::Thumb,
                1 if self.kind == Kind::Gun => Task::Trigger,
                _ => Task::Wrap,
            },
            kind: self.kind,
            beside,
            lines,
        }
    }

    /// The fingers that wrap.
    fn wraps(&self) -> std::ops::Range<usize> {
        if self.kind == Kind::Gun { 2..5 } else { 1..5 }
    }

    /// The bends of the fingers beside `number`.
    fn beside(&self, angles: &[Angles], number: usize) -> [f32; 2] {
        let near: Vec<usize> = [number.wrapping_sub(1), number + 1]
            .into_iter()
            .filter(|n| self.wraps().contains(n))
            .collect();
        [0, 1].map(|j| near.iter().map(|&n| angles[n][j]).sum::<f32>() / near.len().max(1) as f32)
    }

    /// The bends that fit all the fingers that wrap best when they bend
    /// alike, and what they cost.
    pub fn alike(&self, nodes: &mut [Affine3A]) -> ([f32; 2], f32) {
        const COUNT: usize = 10;
        let step =
            |(low, high): (f32, f32), i: usize| low + (high - low) * i as f32 / (COUNT - 1) as f32;
        let mut all = |[knuckle, middle]: [f32; 2], hard: f32| -> f32 {
            (self.wraps())
                .map(|number| {
                    let lean = self.arm.fingers[number].nestle;
                    self.closer(number, None, &[])
                        .cost(nodes, [knuckle, middle, lean], hard)
                        .min(80.0)
                })
                .sum()
        };
        let mut found: Vec<([f32; 2], f32)> = Vec::new();
        for i in 0..COUNT {
            for j in 0..COUNT {
                let bends = [step(BENDS[0], i), step(BENDS[1], j)];
                found.push((bends, all(bends, 0.002)));
            }
        }
        found.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut best = found[0];
        for from in found.into_iter().take(3) {
            let mut now = from;
            let mut step = 0.1;
            while step > 0.02 {
                let start = now;
                for way in [
                    [1.0, 0.0],
                    [-1.0, 0.0],
                    [0.0, 1.0],
                    [0.0, -1.0],
                    [1.0, -1.0],
                    [-1.0, 1.0],
                ] {
                    let bends =
                        [0, 1].map(|i| (start.0[i] + way[i] * step).clamp(BENDS[i].0, BENDS[i].1));
                    let cost = all(bends, 0.002);
                    if cost < now.1 {
                        now = (bends, cost);
                    }
                }
                if now.1 >= start.1 {
                    step *= 0.5;
                }
            }
            if now.1 < best.1 {
                best = now;
            }
        }
        best
    }

    /// Fingers that bend alike and lie side by side.
    fn lean(&self, [knuckle, middle]: [f32; 2]) -> Vec<Angles> {
        (self.arm.fingers.iter())
            .map(|finger| [knuckle, middle, finger.nestle])
            .collect()
    }

    fn lines(&self, angles: &[Angles]) -> Vec<[Vec3; 4]> {
        let skeleton = &self.physique.skeleton;
        (self.arm.fingers.iter().zip(angles).skip(1))
            .map(|(finger, a)| finger.line(finger.place(skeleton, self.hand, finger.turns(*a))))
            .collect()
    }

    /// Closes every finger from nothing.
    pub fn close(&self, nodes: &mut [Affine3A]) -> Vec<Angles> {
        let (alike, _) = self.alike(nodes);
        let mut angles = self.lean(alike);
        if self.kind == Kind::Gun {
            angles[1] = self.closer(1, None, &[]).search(nodes, false).0;
        }
        for _ in 0..4 {
            for number in self.wraps() {
                let beside = self.beside(&angles, number);
                angles[number] = self
                    .closer(number, Some(beside), &[])
                    .refine(nodes, angles[number], (0.1, 0.004))
                    .0;
            }
        }
        let lines = self.lines(&angles);
        angles[0] = self.closer(0, None, &lines).search(nodes, false).0;
        angles
    }

    /// How deep the weapon is in the palm of a closed hand.
    pub fn in_palm(&self, nodes: &mut [Affine3A], angles: &[Angles]) -> f32 {
        let skeleton = &self.physique.skeleton;
        for (finger, a) in self.arm.fingers.iter().zip(angles) {
            finger.write(nodes, finger.place(skeleton, self.hand, finger.turns(*a)));
        }
        (self.arm.palm.iter())
            .map(|&i| {
                -self
                    .weapon
                    .at(self.back.point(self.physique.figure.place(nodes, i)))
            })
            .fold(f32::MIN, f32::max)
    }

    /// How deep a hilt is in the heel of the hand or the ball of the thumb. The
    /// `nodes` have the fingers where they are.
    fn in_heel(&self, nodes: &[Affine3A]) -> f32 {
        if self.kind != Kind::Hilt {
            return f32::MIN;
        }
        (self.arm.heel_all.iter())
            .map(|&i| {
                -self
                    .weapon
                    .at(self.back.point(self.physique.figure.place(nodes, i)))
            })
            .fold(f32::MIN, f32::max)
    }

    /// What the thumb of a closed hand costs.
    fn thumb(&self, nodes: &mut [Affine3A], angles: &[Angles]) -> f32 {
        let lines = self.lines(angles);
        self.closer(0, None, &lines).cost(nodes, angles[0], HARD)
    }

    /// What a closed hand costs.
    pub(crate) fn total(&self, nodes: &mut [Affine3A], angles: &[Angles]) -> f32 {
        let lines = self.lines(angles);
        (0..5)
            .map(|number| {
                let beside = self
                    .wraps()
                    .contains(&number)
                    .then(|| self.beside(angles, number));
                let lines: &[_] = if number == 0 { &lines } else { &[] };
                self.closer(number, beside, lines)
                    .cost(nodes, angles[number], HARD)
            })
            .sum()
    }

    /// How deep the deepest finger is in the weapon.
    pub fn deepest(&self, nodes: &mut [Affine3A], angles: &[Angles]) -> f32 {
        let skeleton = &self.physique.skeleton;
        (self.arm.fingers.iter().zip(angles))
            .map(|(finger, a)| {
                finger.write(nodes, finger.place(skeleton, self.hand, finger.turns(*a)));
                finger.deepest(nodes, self.back, self.weapon)
            })
            .fold(f32::MIN, f32::max)
    }

    /// Follows a weapon that has moved a little in the hand. No joint turns
    /// further than `most` (radians). Fingers that have come to rest stay
    /// where they are until the weapon has moved again, and then it says no.
    pub fn track(
        &self,
        nodes: &mut [Affine3A],
        angles: &mut [Angles],
        most: f32,
        lying: &mut Lying,
    ) -> bool {
        let there = self.back.then(self.hand);
        if lying.rest.is_some_and(|was| {
            was.at.distance(there.at) + FIST * was.turn.angle_between(there.turn) < STILL
        }) {
            return false;
        }
        let was = angles.to_vec();
        self.follow_on(nodes, angles, most, Some(&mut *lying));
        lying.turn = (lying.turn + 1) % 5;
        let moved = (was.iter().flatten().zip(angles.iter().flatten()))
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        lying.rest = (moved < SETTLED).then_some(there);
        true
    }

    /// Opens the fingers by `share` (0 to 1) of the way to `lets`. A finger
    /// that would go through the weapon on the way stays where it is.
    pub fn opens(&self, nodes: &mut [Affine3A], angles: &mut [Angles], share: f32) {
        let open = self.lets(nodes);
        for (number, (now, to)) in angles.iter_mut().zip(&open).enumerate() {
            let closer = self.closer(number, None, &[]);
            let mixed = [0, 1, 2].map(|i| now[i] + (to[i] - now[i]) * share);
            let deep = closer.depth(nodes, mixed);
            if deep < LOST || deep < closer.depth(nodes, *now) {
                *now = mixed;
            }
        }
    }

    /// The fingers of a hand that lets the weapon turn over in it: as much
    /// bent as they can be, all alike, without being in its way.
    fn lets(&self, nodes: &mut [Affine3A]) -> Vec<Angles> {
        let mut found = vec![[0.0; 3]; 5];
        for (ways, numbers) in LETS.iter().zip([0..1, 1..5]) {
            let mut least = f32::MAX;
            for &[knuckle, middle, spread] in ways {
                let mut deep = f32::MIN;
                let mut angles = found.clone();
                for number in numbers.clone() {
                    let closer = self.closer(number, None, &[]);
                    angles[number] = [knuckle, middle, spread + closer.finger.nestle];
                    deep = deep.max(closer.depth(nodes, angles[number]));
                }
                if deep < least {
                    (found, least) = (angles, deep);
                }
                if deep < PRESS {
                    break;
                }
            }
        }
        found
    }

    /// Follows a weapon that has moved a little in the hand. No joint turns
    /// further than `most` (radians).
    pub fn follow(&self, nodes: &mut [Affine3A], angles: &mut [Angles], most: f32) {
        self.follow_on(nodes, angles, most, None);
    }

    /// `follow`, where a finger that still lies well stays where it is.
    pub(crate) fn follow_on(
        &self,
        nodes: &mut [Affine3A],
        angles: &mut [Angles],
        most: f32,
        mut lying: Option<&mut Lying>,
    ) {
        let mut one = |number: usize, angles: &[Angles], lines: &[[Vec3; 4]]| -> Angles {
            let beside = self
                .wraps()
                .contains(&number)
                .then(|| self.beside(angles, number));
            let closer = self.closer(number, beside, lines);
            let was = angles[number];
            let costs = closer.cost(nodes, was, HARD);
            if let Some(lying) = &lying
                && lying.turn != number
                && costs < LIES_WELL.min(lying.costs[number] + WORSE)
            {
                return was;
            }
            let from = (self.well.get(number).copied())
                .filter(|well| closer.cost(nodes, *well, HARD) < costs)
                .unwrap_or(was);
            // One that is nearly there takes smaller steps.
            let step = if lying.is_some() && costs < 2.0 * LIES_WELL {
                0.03
            } else {
                0.06
            };
            let mut best = closer.walk(nodes, from, (step, 0.012), true);
            if closer.depth(nodes, best.0) > LOST {
                // Half of the skin was not enough to see it.
                best = closer.walk(nodes, best.0, (0.06, 0.012), false);
            }
            if closer.depth(nodes, best.0) > LOST {
                let ways: &[Angles] = if number == 0 {
                    &[
                        [-0.6, 0.0, 0.0],
                        [0.25, 0.45, 0.7],
                        [0.25, 0.45, -0.7],
                        [-0.3, 0.2, 0.8],
                        [-0.3, 0.2, -0.8],
                    ]
                } else {
                    &[[-0.1, 0.0, 0.0], [0.5, 0.4, 0.0], [1.0, 1.0, 0.0]]
                };
                let lean = closer.finger.nestle;
                for from in ways.iter().map(|&[a, b, c]| [a, b, c + lean]) {
                    let other = closer.walk(nodes, from, (0.15, 0.014), false);
                    if other.1 < best.1 {
                        best = other;
                    }
                }
                if closer.depth(nodes, best.0) > LOST {
                    let other = closer.look(nodes);
                    if other.1 < f32::MAX {
                        best = other;
                    }
                }
            }
            if let Some(lying) = &mut lying {
                lying.costs[number] = closer.cost(nodes, best.0, HARD);
            }
            let slow = [0, 1, 2].map(|i| was[i] + (best.0[i] - was[i]).clamp(-most, most));
            // The weapon pushes a finger as fast as it comes.
            if slow != best.0 && closer.depth(nodes, slow) > LOST {
                best.0
            } else {
                slow
            }
        };
        for number in 1..5 {
            angles[number] = one(number, angles, &[]);
        }
        let lines = self.lines(angles);
        angles[0] = one(0, angles, &lines);
    }
}

impl Physique {
    /// Closes the hand of `side` round a weapon, which hangs from the hand's
    /// weapon node.
    pub fn grasp(&self, side: Side, grip: Grip) -> Grasp {
        let Grip { weapon, gun, turn } = grip;
        let arm = &self.arms[side.index()];
        let hand = self.skeleton.rest_global[arm.hand];
        let mut hangs = Joint {
            at: self.skeleton.rest[arm.weapon].at,
            turn: self.lean(side, turn, gun),
        };
        let held = if gun {
            Vec3::ZERO
        } else {
            self.on_handle(arm, weapon, hangs)
        };
        hangs.at -= hangs.turn * held;
        let rest = || -> Vec<Affine3A> {
            (self.skeleton.rest_global.iter())
                .map(|j| j.affine())
                .collect()
        };
        let faces = arm.palm_middle.1;
        let back = |shift: Vec3| {
            hand.then(Joint {
                at: hangs.at + shift,
                ..hangs
            })
            .inverse()
        };
        let touch = |along: Vec3| {
            along
                + faces
                    * touch(
                        arm,
                        weapon,
                        Joint {
                            at: hangs.at + along,
                            ..hangs
                        },
                        0.0,
                    )
        };
        let guard = if gun { Guard::of(weapon) } else { None };
        let guard_at = guard.as_ref();
        let kind = if gun { Kind::Gun } else { Kind::Hilt };
        let fist = |shift: Vec3| Fist {
            physique: self,
            arm,
            hand,
            back: back(shift),
            weapon,
            guard: guard_at,
            kind,
            well: &[],
            over: None,
        };
        // Where along the fingers, and across them, the grip lies best.
        let flat = (arm.ahead - faces * arm.ahead.dot(faces)).normalize_or_zero();
        let across = flat.cross(faces);
        // The hand goes down a grip when the gun goes to the thumb's side.
        let [first, last] = [1, 4].map(|n| self.skeleton.rest_global[arm.fingers[n].joints[0]].at);
        let down = (hand.inverse().turn * (first - last)).dot(across).signum();
        // Both in metres, and what the place costs by itself.
        let tries: Vec<([f32; 2], f32)> = if gun {
            (-2..=2)
                .flat_map(|i| (-2..=6).map(move |j| [i as f32 / 2.0, j as f32 / 4.0]))
                .map(|[along, off]| {
                    let cost = 1.5 * along * along + off * off;
                    ([along * SHIFT[1], off * SHIFT[2] * down], cost)
                })
                .collect()
        } else {
            let knuckle = self.skeleton.rest_global[arm.fingers[2].joints[0]].at;
            let hilt = self.skeleton.rest[arm.weapon].at;
            let behind = (hand.inverse().point(knuckle) - hilt).dot(flat);
            let ([least, most], best) = BEHIND;
            (0..=6)
                .map(|i| least + (most - least) * i as f32 / 6.0)
                .map(|x| ([behind - x, 0.0], 0.4 * ((x - best) / 0.01).powi(2)))
                .collect()
        };
        let mut places = each(tries.len(), |i| {
            let nodes = &mut rest();
            let ([along, off], own) = tries[i];
            let shift = touch(flat * along + across * off);
            let here = fist(shift);
            let (bends, cost) = here.alike(nodes);
            let mut angles = here.lean(bends);
            let mut trigger = 0.0;
            if gun {
                (angles[1], trigger) = here.closer(1, None, &[]).search(nodes, true);
            }
            let cost = cost + trigger + own;
            (shift, cost, angles, own)
        });
        // The thumb decides between the best of them, and then the whole
        // hand closed on each.
        places.sort_by(|a, b| a.1.total_cmp(&b.1));
        places.truncate(16);
        let thumbs = each(places.len(), |i| {
            let nodes = &mut rest();
            let here = fist(places[i].0);
            let lines = here.lines(&places[i].2);
            here.closer(0, None, &lines).search(nodes, true).1
        });
        for (place, thumb) in places.iter_mut().zip(thumbs) {
            place.1 += thumb;
        }
        places.sort_by(|a, b| a.1.total_cmp(&b.1));
        places.truncate(5);
        let close = |shift: Vec3| {
            let nodes = &mut rest();
            let mut here = fist(shift);
            let mut angles = here.close(nodes);
            let behind = if gun {
                thumb_round((self, arm), (hand, here.back), &angles) < ROUND_GRIP
            } else {
                // The palm may lie on the edge of a wide hilt. The thumb then
                // goes to the side where the fingers do not begin.
                let lines = all_lines((self, arm), hand, &angles);
                if thumb_over(&lines, here.back, weapon) < OVER {
                    here.over = Some(-finger_side(&lines, here.back, weapon));
                    angles[0] = here.closer(0, None, &lines[1..]).search(nodes, false).0;
                }
                let lines = all_lines((self, arm), hand, &angles);
                thumb_over(&lines, here.back, weapon) < OVER
            };
            let beside = if behind { BESIDE_FINGERS } else { 0.0 };
            Closed {
                shift,
                cost: here.total(nodes, &angles) + beside,
                thumb: here.thumb(nodes, &angles) + beside,
                over: here.over,
                angles,
            }
        };
        let mut closed = each(places.len(), |i| {
            let mut closed = close(places[i].0);
            closed.cost += if gun { 0.0 } else { places[i].3 };
            closed
        });
        if closed.iter().all(|c| c.thumb > REACHES) {
            // The thumb does not come round the grip. It has more room when the
            // weapon is a little farther out of the palm.
            let ways: Vec<(usize, f32, f32)> = (0..places.len())
                .flat_map(|place| FORWARD.map(|forward| (place, forward)))
                .filter(|&(place, forward)| place < FORWARD_PLACES || forward == 0.0)
                .flat_map(|(place, forward)| ROOM.map(|more| (place, more, forward)))
                .collect();
            closed = each(ways.len(), |i| {
                let (place, more, forward) = ways[i];
                let mut closed = close(places[place].0 + faces * more + flat * forward);
                let here = fist(closed.shift);
                let deep = here.deepest(&mut rest(), &closed.angles);
                let off = -here.in_palm(&mut rest(), &closed.angles) - OFF;
                closed.cost += if gun { 0.0 } else { places[place].3 }
                    + ((deep - FITS).max(0.0) / HARD).powi(2)
                    + (more / 0.003).powi(2)
                    + (forward / 0.006).powi(2)
                    + 4.0 * (off.max(0.0) / HARD).powi(2);
                closed
            });
        }
        let best = (closed.into_iter())
            .min_by(|a, b| a.cost.total_cmp(&b.cost))
            .unwrap_or(Closed {
                angles: vec![[0.0; 3]; 5],
                ..Closed::default()
            });
        let thumbed = |shift: Vec3| Fist {
            over: best.over,
            ..fist(shift)
        };
        let (shift, swell, angles) =
            swells((best.shift, best.angles), faces, &mut rest(), &thumbed);
        // The same hand when the hilt lies in it the other way round.
        let other_end = (!gun).then(|| {
            let along = hangs.turn * Vec3::Z;
            let about = (faces - along * faces.dot(along)).normalize_or(Vec3::X);
            let turn =
                (Quat::from_axis_angle(about, std::f32::consts::PI) * hangs.turn).normalize();
            let about = Joint {
                at: self.skeleton.rest[arm.weapon].at - turn * held + shift,
                turn,
            };
            let fist = |more: Vec3| Fist {
                back: hand
                    .then(Joint {
                        at: about.at + more,
                        turn,
                    })
                    .inverse(),
                ..fist(shift)
            };
            let nodes = &mut rest();
            let out = faces * self::touch(arm, weapon, about, 0.0);
            let closed = fist(out).close(nodes);
            let (_, swell, angles) = swells((out, closed), faces, nodes, &fist);
            OtherEnd {
                turn,
                swell,
                angles,
            }
        });
        let slides = if gun {
            [0.0; 2]
        } else {
            let middle = back(shift).point(hand.point(arm.palm_middle.0));
            [-1.0, 1.0].map(|way| way * handle(weapon, middle.z, -way))
        };
        let hang = Joint {
            at: hangs.at + shift,
            ..hangs
        };
        Grasp {
            side,
            hang,
            shift,
            held,
            swell,
            angles,
            other_end,
            gun,
            guard,
            slides,
        }
    }

    /// The point of a hilt that a hand takes when the weapon hangs at `hangs`
    /// under it. A few weapons have their origin beside the hilt, or so near to
    /// the cross-guard that it would be between the fingers.
    fn on_handle(&self, arm: &Arm, weapon: &Field, hangs: Joint) -> Vec3 {
        let hand = self.skeleton.rest_global[arm.hand].inverse();
        let along = hangs.turn * Vec3::Z;
        let (low, high) = (arm.fingers.iter().skip(1))
            .map(|f| hand.point(self.skeleton.rest_global[f.joints[0]].at) - hangs.at)
            .map(|at| at.dot(along))
            .fold((f32::MAX, f32::MIN), |(low, high), z| {
                (low.min(z - FINGER), high.max(z + FINGER))
            });
        let round = |i: usize| Quat::from_rotation_z(i as f32 * TAU / 24.0) * Vec3::X;
        let guard =
            |z: &f32| (0..24).any(|i| weapon.at(round(i) * GUARD.0 + Vec3::Z * z) < GUARD.1);
        let middle = 0.5 * (low + high);
        let first = |to: f32| {
            (0..=40)
                .map(|i| middle + (to - middle) * i as f32 / 40.0)
                .find(guard)
        };
        let down = match (first(high), first(low)) {
            (Some(z), None) => high - z + FINGER,
            (None, Some(z)) => low - z - FINGER,
            _ => 0.0,
        };
        // The middle of the hilt between the first finger and the last one.
        let steps = |n: i32| (-n..=n).map(move |i| i as f32 / n as f32);
        let inside: Vec<Vec3> = steps(4)
            .flat_map(|z| steps(24).flat_map(move |x| steps(24).map(move |y| Vec3::new(x, y, z))))
            .map(|p| {
                let z = middle - down + 0.4 * (high - low) * p.z;
                Vec3::new(p.x * GUARD.0, p.y * GUARD.0, z)
            })
            .filter(|p| weapon.at(*p) < 0.0)
            .collect();
        let centre = inside.iter().sum::<Vec3>() / inside.len().max(1) as f32;
        let beside = Vec3::new(centre.x, centre.y, 0.0);
        let beside = if beside.length() < BESIDE {
            Vec3::ZERO
        } else {
            beside
        };
        beside - Vec3::Z * down
    }

    /// How a hand holds a weapon that a clip has turned by `turn` under it.
    /// It lies in the palm as at rest, and a hilt leans a little towards the
    /// clip's turn. The wrist does the rest (`hold`).
    fn lean(&self, side: Side, turn: Quat, gun: bool) -> Quat {
        let global = |side: Side| self.skeleton.rest_global[self.arms[side.index()].weapon].turn;
        // The left hand holds it like the right one in a mirror.
        let right = global(Side::Right);
        let natural = match side {
            Side::Right => right,
            Side::Left => Quat::from_xyzw(right.x, -right.y, -right.z, right.w),
        };
        let natural = self.skeleton.rest_global[self.arms[side.index()].hand]
            .turn
            .inverse()
            * natural;
        if gun {
            return natural.normalize();
        }
        let other_end = !gun && (natural * Vec3::Z).dot(turn * Vec3::Z) < 0.0;
        let away = away(natural, turn, gun, other_end);
        let part = (LEAN / away.angle_between(Quat::IDENTITY).max(1e-4)).min(1.0);
        let lean = Quat::IDENTITY.slerp(away, part) * natural;
        // The spin of a hilt about itself is the clip's.
        let spin = away * natural;
        (lean * (spin.inverse() * turn)).normalize()
    }

    pub(crate) fn finger_turns(&self, arm: &Arm, angles: &[Angles]) -> Vec<[Quat; 2]> {
        (arm.fingers.iter().zip(angles))
            .map(|(finger, a)| finger.turns(*a))
            .collect()
    }
}

/// The fingers press the palm's skin out, and the weapon with it. Of all tries
/// the one stays that is neither deep nor off the palm. Returns the weapon's
/// place, how much farther out that is than `shift`, and the fingers.
fn swells<'a>(
    (mut shift, mut angles): (Vec3, Vec<Angles>),
    faces: Vec3,
    nodes: &mut [Affine3A],
    fist: &dyn Fn(Vec3) -> Fist<'a>,
) -> (Vec3, f32, Vec<Angles>) {
    let mut swell = 0.0;
    let mut best = (f32::MAX, shift, swell, angles.clone());
    for _ in 0..8 {
        let here = fist(shift);
        let palm = here.in_palm(nodes, &angles);
        let more = (palm - PRESS)
            .max(here.in_heel(nodes) - HEEL_FITS)
            .max(here.deepest(nodes, &angles) - FITS);
        let far = match here.kind {
            Kind::Gun => (-palm - OFF).max(0.0),
            _ => 0.0,
        };
        let off = 4.0 * more.max(0.0) + (-palm).max(0.0) + 10.0 * far;
        if off < best.0 {
            best = (off, shift, swell, angles.clone());
        }
        if more.abs() < 0.0002 {
            break;
        }
        swell += more;
        shift += faces * more;
        for _ in 0..2 {
            fist(shift).follow(nodes, &mut angles, 1.0);
        }
    }
    (best.1, best.2, best.3)
}

/// How far a fist at `from` along a hilt may go up it (`way` 1) or down it
/// (−1) until the handle ends or changes its thickness (metres).
fn handle(weapon: &Field, from: f32, way: f32) -> f32 {
    let thick = |z: f32| -weapon.at(Vec3::Z * z);
    let here = thick(from);
    if here < 0.004 {
        return 0.0;
    }
    let steps = (0..)
        .map(|i| i as f32 * HANDLE.0)
        .take_while(|far| {
            *far < HANDLE.1 + HANDLE.2 && (0.6..1.5).contains(&(thick(from + way * far) / here))
        })
        .last();
    (steps.unwrap_or(0.0) - HANDLE.2).max(0.0)
}

/// Every how many metres `handle` looks, the farthest that a fist goes, and
/// half of a fist's width.
const HANDLE: (f32, f32, f32) = (0.005, 0.14, 0.04);

/// What takes a weapon that hangs with the turn `from` under the hand to the
/// turn `to`. A hilt is round, so its spin does not count. It can also lie in
/// the hand the other way round, with its `other_end` by the thumb.
pub(crate) fn away(from: Quat, to: Quat, gun: bool, other_end: bool) -> Quat {
    if gun {
        let away = (to * from.inverse()).normalize();
        return if away.w < 0.0 { -away } else { away };
    }
    let [from, to] = [from, to].map(|q| (q * Vec3::Z).normalize_or(Vec3::Z));
    Quat::from_rotation_arc(from, if other_end { -to } else { to })
}

/// How far a weapon that hangs at `hang` under the hand moves out of the palm
/// (or into it, less than nothing) until the palm touches it. `from` is a
/// first guess.
pub(crate) fn touch(arm: &Arm, weapon: &Field, hang: Joint, from: f32) -> f32 {
    touches((arm, &[]), weapon, hang, from)
}

/// The same for a hilt, which may lie slanted across the heel of the hand or
/// the ball of the thumb. It goes into them no deeper than where the hand holds
/// it well.
pub(crate) fn rests(arm: &Arm, weapon: &Field, (hang, well): (Joint, Joint), from: f32) -> f32 {
    let all = |hang: Joint| touches((arm, &arm.heel_at), weapon, hang, 0.0);
    let there = (all(well) - touch(arm, weapon, well, 0.0)).max(0.0);
    touch(arm, weapon, hang, from).max(all(hang) - there)
}

/// How deep a hilt may press into the heel of the hand (metres), and how deep
/// where the hand holds it well.
const HEEL: f32 = 0.0007;
const HEEL_FITS: f32 = 0.0012;

fn touches((arm, heel): (&Arm, &[Vec3]), weapon: &Field, hang: Joint, from: f32) -> f32 {
    let faces = arm.palm_middle.1;
    let mut out = from;
    for _ in 0..8 {
        let back = Joint {
            at: hang.at + faces * out,
            ..hang
        }
        .inverse();
        let near = arm
            .palm_at
            .iter()
            .map(|&p| weapon.at(back.point(p)))
            .chain((heel.iter()).map(|&p| weapon.at(back.point(p)) + HEEL))
            .fold(f32::MAX, f32::min);
        let step = near + 0.5 * PRESS;
        if step.abs() < 2e-4 || !step.is_finite() {
            break;
        }
        out = (out - step.clamp(-0.01, 0.01)).clamp(-SHIFT[0], SHIFT[0]);
    }
    out
}

/// Bends the fingers of a pose by `share` of the way to `fingers`.
pub(crate) fn close(arm: &Arm, pose: &mut Pose, fingers: &[[Quat; 2]], share: f32) {
    for (finger, turns) in arm.fingers.iter().zip(fingers) {
        for (joint, turn) in finger.joints.into_iter().zip(turns) {
            let now = pose.local[joint].turn;
            pose.local[joint].turn = now.slerp(*turn, share).normalize();
        }
    }
}
