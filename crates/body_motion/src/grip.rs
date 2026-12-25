//! A hand closed round a weapon.
//!
//! `Physique::grasp` closes a hand round the grip of a weapon once, when the
//! weapon is taken. The weapon moves in the hand until the palm touches it.
//! Then each finger bends until every part of it lies on the grip, and the
//! thumb closes from the other side. `hold` and `second` lay the hand round
//! the weapon in every pose.

use glam::{Affine3A, Quat, Vec3};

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
/// finger (metres).
const SHIFT: [f32; 3] = [0.028, 0.02, 0.036];
/// How far a hilt leans away from how it lies in a hand at rest (radians).
const LEAN: f32 = 0.26;
/// How far a knuckle and a middle joint bend (radians).
const BENDS: [(f32, f32); 2] = [(-0.15, 1.65), (0.0, 1.9)];
/// The same for the thumb.
const THUMB: [(f32, f32); 2] = [(-0.7, 1.1), (-0.1, 1.2)];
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

/// A thumb that costs more than this does not come round the grip of a gun,
/// and how much farther out of the palm the gun is tried then (metres).
const REACHES: f32 = 15.0;
const ROOM: [f32; 5] = [0.003, 0.005, 0.007, 0.009, 0.011];

/// A weapon that has moved less than this in the hand has not moved, seen
/// `FIST` away from the hand's joint (metres).
const STILL: f32 = 0.0004;
const FIST: f32 = 0.08;
/// Fingers that bend less than this have come to rest (radians).
const SETTLED: f32 = 0.03;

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
    /// How much farther the palm comes out when the fingers are closed
    /// (metres).
    pub swell: f32,
    /// How far each finger is bent, the thumb first.
    pub angles: Vec<Angles>,
    pub gun: bool,
    /// The opening round the trigger.
    pub guard: Option<Guard>,
    /// How far the weapon may slide along itself through the fist, back and
    /// forth (metres). A long handle can be held at another place.
    pub slides: [f32; 2],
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
            .place(skeleton, self.hand, self.finger.turns(skeleton, angles));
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
                (open / 0.3).powi(2)
                    + trigger
                    + 0.3 * off(middle, 0.3 + 0.9 * knuckle, 0.5)
                    + 0.6 * off(spread, 0.0, 0.12)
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
        shape + beside
    }

    fn held(&self, angles: Angles) -> Angles {
        let (limits, side) = if self.task == Task::Thumb {
            (THUMB, SPREAD[1])
        } else {
            (BENDS, SPREAD[0])
        };
        [
            angles[0].clamp(limits[0].0, limits[0].1),
            angles[1].clamp(limits[1].0, limits[1].1),
            angles[2].clamp(-side, side),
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
        let sides: &[f32] = if thumb {
            &[-0.8, -0.4, 0.0, 0.4, 0.8]
        } else {
            &[0.0]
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
            faces: self.back.turn * (self.hand.turn * self.arm.palm_middle.1),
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
                    self.closer(number, None, &[])
                        .cost(nodes, [knuckle, middle, 0.0], hard)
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

    fn lines(&self, angles: &[Angles]) -> Vec<[Vec3; 4]> {
        let skeleton = &self.physique.skeleton;
        (self.arm.fingers.iter().zip(angles).skip(1))
            .map(|(finger, a)| {
                finger.line(finger.place(skeleton, self.hand, finger.turns(skeleton, *a)))
            })
            .collect()
    }

    /// Closes every finger from nothing.
    pub fn close(&self, nodes: &mut [Affine3A]) -> Vec<Angles> {
        let (alike, _) = self.alike(nodes);
        let mut angles = vec![[alike[0], alike[1], 0.0]; 5];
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
            finger.write(
                nodes,
                finger.place(skeleton, self.hand, finger.turns(skeleton, *a)),
            );
        }
        (self.arm.palm.iter())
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
                finger.write(
                    nodes,
                    finger.place(skeleton, self.hand, finger.turns(skeleton, *a)),
                );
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
        rest: &mut Option<Joint>,
    ) -> bool {
        let there = self.back.then(self.hand);
        if rest.is_some_and(|was| {
            was.at.distance(there.at) + FIST * was.turn.angle_between(there.turn) < STILL
        }) {
            return false;
        }
        let was = angles.to_vec();
        self.follow(nodes, angles, most);
        let moved = (was.iter().flatten().zip(angles.iter().flatten()))
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        *rest = (moved < SETTLED).then_some(there);
        true
    }

    /// Follows a weapon that has moved a little in the hand. No joint turns
    /// further than `most` (radians).
    pub fn follow(&self, nodes: &mut [Affine3A], angles: &mut [Angles], most: f32) {
        let mut one = |number: usize, angles: &[Angles], lines: &[[Vec3; 4]]| -> Angles {
            let beside = self
                .wraps()
                .contains(&number)
                .then(|| self.beside(angles, number));
            let closer = self.closer(number, beside, lines);
            let was = angles[number];
            let mut best = closer.walk(nodes, was, (0.06, 0.012), true);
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
                for &from in ways {
                    let other = closer.walk(nodes, from, (0.15, 0.014), false);
                    if other.1 < best.1 {
                        best = other;
                    }
                }
                if closer.depth(nodes, best.0) > LOST {
                    // It looks everywhere.
                    let other = closer.search(nodes, false);
                    if other.1 < f32::MAX {
                        best = other;
                    }
                }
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
        let hangs = Joint {
            at: self.skeleton.rest[arm.weapon].at,
            turn: self.lean(side, turn, gun),
        };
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
        };
        // Where along the fingers, and across them, the grip lies best.
        let flat = (arm.ahead - faces * arm.ahead.dot(faces)).normalize_or_zero();
        let across = flat.cross(faces);
        let tries: Vec<[f32; 2]> = (-2..=2)
            .flat_map(|i| {
                (if gun { -4..=4 } else { 0..=0 }).map(move |j| [i as f32 / 2.0, j as f32 / 4.0])
            })
            .collect();
        let mut places = each(tries.len(), |i| {
            let nodes = &mut rest();
            let [along, off] = tries[i];
            let shift = touch(flat * along * SHIFT[1] + across * off * SHIFT[2]);
            let here = fist(shift);
            let (bends, cost) = here.alike(nodes);
            let mut angles = [[bends[0], bends[1], 0.0]; 5];
            let mut trigger = 0.0;
            if gun {
                (angles[1], trigger) = here.closer(1, None, &[]).search(nodes, true);
            }
            let cost = cost + trigger + 1.5 * along * along + off * off;
            (shift, cost, angles)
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
            let here = fist(shift);
            let angles = here.close(nodes);
            let thumb = here.thumb(nodes, &angles);
            (shift, here.total(nodes, &angles), angles, thumb)
        };
        let mut closed = each(places.len(), |i| close(places[i].0));
        if gun && closed.iter().all(|c| c.3 > REACHES) {
            // The thumb does not come round the back of the grip. It has more
            // room when the gun is a little farther out of the palm.
            closed = each(ROOM.len() * places.len(), |i| {
                let more = ROOM[i % ROOM.len()];
                let shift = places[i / ROOM.len()].0 + faces * more;
                let (_, cost, angles, thumb) = close(shift);
                let deep = fist(shift).deepest(&mut rest(), &angles);
                let cost = cost + ((deep - FITS).max(0.0) / HARD).powi(2) + (more / 0.003).powi(2);
                (shift, cost, angles, thumb)
            });
        }
        let mut nodes = rest();
        let (mut shift, mut angles) = (closed.into_iter())
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or((Vec3::ZERO, vec![[0.0; 3]; 5]), |b| (b.0, b.2));
        // The fingers press the palm's skin out, and the weapon with it. Of
        // all tries the one stays that is neither deep nor off the palm.
        let mut swell = 0.0;
        let mut best = (f32::MAX, shift, swell, angles.clone());
        for _ in 0..8 {
            let here = fist(shift);
            let palm = here.in_palm(&mut nodes, &angles);
            let more = (palm - PRESS).max(here.deepest(&mut nodes, &angles) - FITS);
            let off = 4.0 * more.max(0.0) + (-palm).max(0.0);
            if off < best.0 {
                best = (off, shift, swell, angles.clone());
            }
            if more.abs() < 0.0002 {
                break;
            }
            swell += more;
            shift += faces * more;
            for _ in 0..2 {
                fist(shift).follow(&mut nodes, &mut angles, 1.0);
            }
        }
        let (_, shift, swell, angles) = best;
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
            swell,
            angles,
            gun,
            guard,
            slides,
        }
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
            .map(|(finger, a)| finger.turns(&self.skeleton, *a))
            .collect()
    }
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
