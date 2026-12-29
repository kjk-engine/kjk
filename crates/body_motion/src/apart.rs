//! Both hands out of each other.
//!
//! A clip that was made for smaller hands, or for hands that nobody saw from
//! close by, lets one hand pass through the other. The left hand goes round
//! the right one then, or stops at its skin. It also stays out of what the right
//! hand holds. Each hand and the wrist behind it count as rods that lie along the
//! bones.

use std::ops::Range;

use glam::Vec3;

use crate::arms::{Ahead, move_wrist};
use crate::figure::{Figure, Part, Side};
use crate::finger::Finger;
use crate::near::Field;
use crate::physique::{Arm, Physique, Spot};
use crate::pose::{Joint, Pose, Skeleton, eased, smooth};
use crate::quiet::Speed;
use crate::solid::Trunk;

/// How deep one hand may lie in the other: skin gives way (metres).
const TOUCH: f32 = 0.003;
/// The same in a weapon (metres), and how far the places are apart where a bone
/// is looked up in it.
const BRUSH: f32 = 0.002;
const PART: f32 = 0.02;
/// How far an empty hand goes at most, and how far one with a weapon of its own
/// does (metres).
const MOST: (f32, f32) = (0.12, 0.05);
/// How fast it goes there and back (seconds).
const EASE_S: (f32, f32) = (0.03, 0.08);
/// How often the deepest place is pushed out, and how often a hand goes on one
/// way until it is out.
const TIMES: (usize, usize) = (10, 14);
/// How many places it tries between two ways.
const STEPS: usize = 8;
/// Wrists that are farther apart than this have no hands in each other
/// (metres).
const FAR: f32 = 0.45;
/// The ends of the parts of a forearm, from the wrist (metres), and how many
/// they are. They are the first rods of an arm.
const CUFF: [f32; 4] = [0.0, 0.07, 0.14, 0.21];
const FORE: usize = CUFF.len() - 1;
/// The skin beside the middle line of a bone of the palm (metres).
const BESIDE: f32 = 0.008;
/// How much a way that leads away from the last one costs against its length.
/// While the clip is quiet it costs the second value.
const TURNS: (f32, f32) = (0.7, 3.0);
/// How much worse it is for the hand to be in the body than to go farther.
const INTO: f32 = 3.0;
/// How much worse it is for the hand to stay in the other one than to go
/// farther, and how deep it may stay at most (metres). Without it a hand that is
/// a hair too far out of its way changes over to the other side of the arm.
const STAYS: (f32, f32) = (10.0, 0.012);
/// What it costs when the other hand lies between it and where the hand goes
/// (metres), and how deep it goes through the other hand there at least.
const BLOCKED: (f32, f32) = (0.10, 0.02);
/// An empty left hand that has to go farther than the first value asks whether
/// the right one has a shorter way, by the second value at least (metres). A
/// hand between the other one and the throat has no room, and the one in front
/// of it can give way. That begins only after it was so for some time
/// (seconds): hands that pass each other in a fast move would both jerk.
const YIELDS: (f32, f32) = (0.05, 0.03);
const YIELDS_S: f32 = 0.1;

/// A part of a hand or a forearm: a line with skin all round it.
#[derive(Debug, Clone, Copy)]
pub struct Rod {
    ends: [Spot; 2],
    round: f32,
}

/// The same in a pose.
#[derive(Debug, Clone, Copy)]
struct Posed {
    from: Vec3,
    way: Vec3,
    round: f32,
}

/// How far the left hand has gone out of the right one, and the right one out of
/// the left one, from pose to pose.
#[derive(Debug, Clone, Default)]
pub(crate) struct Apart {
    ahead: Ahead,
    pushed: Vec3,
    yields: Vec3,
    /// How long the right hand has had the shorter way (seconds).
    shorter: f32,
    begun: bool,
}

impl Apart {
    /// How far the hand is out of its way for that (metres).
    pub(crate) fn out(&self) -> f32 {
        self.pushed.length()
    }

    /// `weapons` are what hangs from the left and from the right hand. A hand
    /// that is `firm` on the other one's weapon has its place there, and only
    /// what is left of an earlier way ends. `ahead` is what is left
    /// of the way that it is on. A hand that goes where the clip takes it has
    /// none, and so it can be told where it will be. `speed` is how fast the
    /// clip moves the arms.
    pub(crate) fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (weapons, firm, ahead): (Weapons, bool, Option<Vec3>),
        (step, speed): (f32, Speed),
    ) {
        let most = if weapons[0].is_some() { MOST.1 } else { MOST.0 };
        let soon = self.ahead.of(pose, step);
        let (mut wanted, mut now) = (Vec3::ZERO, Vec3::ZERO);
        let mut yields = Vec3::ZERO;
        let between = (!firm)
            .then(|| Between::new(physique, pose, (Side::Left, weapons)))
            .flatten();
        if !firm {
            let turns = TURNS.0 + (TURNS.1 - TURNS.0) * speed.quiet();
            let goes = (self.pushed, ahead.unwrap_or(Vec3::ZERO), turns);
            let (mut cost, way) = way_out(&between, goes, most);
            (now, wanted) = (way, way);
            // A hand that sets out when it is in the other one is late.
            let soon = (soon.filter(|_| ahead.is_none()))
                .and_then(|soon| Between::new(physique, &soon, (Side::Left, weapons)));
            let (then_cost, then) = way_out(&soon, goes, most);
            if then.length() > wanted.length() {
                (cost, wanted) = (then_cost, then);
            }
            let empty = weapons.iter().all(Option::is_none) && ahead.is_none();
            let gives = self.yields != Vec3::ZERO;
            let mut shorter = false;
            if empty && wanted != Vec3::ZERO && (gives || wanted.length() > YIELDS.0) {
                let right = Between::new(physique, pose, (Side::Right, weapons));
                // Once it gives way it keeps doing so.
                let turns = if gives { turns } else { 0.0 };
                let (other, way) = way_out(&right, (self.yields, Vec3::ZERO, turns), most);
                shorter = other + YIELDS.1 < cost + turns * self.yields.length();
                if shorter && (gives || self.shorter >= YIELDS_S) {
                    (yields, wanted, now) = (way, Vec3::ZERO, Vec3::ZERO);
                }
            }
            self.shorter = if shorter { self.shorter + step } else { 0.0 };
        }
        let empty = weapons.iter().all(Option::is_none);
        self.yields(physique, pose, (yields, empty), (step, speed));
        let mut between = between;
        if self.yields != Vec3::ZERO && !firm {
            // The left hand goes back as far as the right one has made room.
            between = Between::new(physique, pose, (Side::Left, weapons));
            let turns = TURNS.0 + (TURNS.1 - TURNS.0) * speed.quiet();
            let goes = (self.pushed, ahead.unwrap_or(Vec3::ZERO), turns);
            now = way_out(&between, goes, most).1;
            wanted = now;
        }
        let ease_s = if firm || wanted.length() > self.pushed.length() {
            EASE_S.0
        } else {
            EASE_S.1
        };
        let (share, most) = if self.begun && !firm {
            (eased(step, ease_s), speed.most(step))
        } else if self.begun {
            (eased(step, ease_s), f32::INFINITY)
        } else {
            (1.0, f32::INFINITY)
        };
        self.begun = true;
        // What is left of an earlier way may lead back into the other hand.
        let eased = self.pushed + (wanted - self.pushed) * share;
        let goes = between.map_or(eased, |b| b.free([eased, now]));
        self.pushed += (goes - self.pushed).clamp_length_max(most);
        if self.pushed.length() > 1e-3 {
            let arm = &physique.arms[Side::Left.index()];
            let wrist = pose.at(arm.hand) + self.pushed;
            move_wrist(arm, pose, wrist, None);
        }
    }

    /// The right hand goes towards `wanted`. One that is not `empty` goes back
    /// at once, because its weapon has its place.
    fn yields(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (wanted, empty): (Vec3, bool),
        (step, speed): (f32, Speed),
    ) {
        if !empty || !self.begun {
            self.yields = wanted;
        } else {
            let ease_s = if wanted.length() > self.yields.length() {
                EASE_S.0
            } else {
                EASE_S.1
            };
            self.yields +=
                ((wanted - self.yields) * eased(step, ease_s)).clamp_length_max(speed.most(step));
        }
        if self.yields.length() < 1e-3 {
            self.yields = Vec3::ZERO;
            return;
        }
        let arm = &physique.arms[Side::Right.index()];
        let wrist = pose.at(arm.hand) + self.yields;
        move_wrist(arm, pose, wrist, None);
    }
}

/// What hangs from the left and from the right hand.
pub(crate) type Weapons<'a> = [Option<&'a Field>; 2];

/// Both hands of a pose that are near each other, with what they hold.
struct Between<'a> {
    body: Trunk<'a>,
    moves: Vec<Posed>,
    stays: Vec<Posed>,
    /// The hand that goes.
    side: Side,
    /// From the model to each weapon.
    weapons: [Option<(&'a Field, Joint)>; 2],
    /// Ways that a hand may leave the other one on. Folded arms are also free
    /// in front of the chest.
    ways: [Vec3; 4],
    /// How deep a bone's skin may be in a weapon (metres).
    brush: f32,
}

impl<'a> Between<'a> {
    /// The hand of `side` goes and the other one stays.
    fn new(
        physique: &'a Physique,
        pose: &Pose,
        (side, weapons): (Side, Weapons<'a>),
    ) -> Option<Between<'a>> {
        let goes = &physique.arms[side.index()];
        let stays = &physique.arms[1 - side.index()];
        if pose.at(goes.hand).distance(pose.at(stays.hand)) > FAR {
            return None;
        }
        let hand = pose.global[stays.hand];
        let (palm, faces) = stays.palm_middle;
        let apart = pose.global[goes.hand].point(goes.palm_middle.0) - hand.point(palm);
        let faces = hand.turn * faces;
        let front = pose.global[goes.chest].turn
            * physique.skeleton.rest_global[goes.chest].turn.inverse()
            * Vec3::Y;
        let mut between = Between {
            body: physique.solid.posed(pose),
            moves: posed(goes, pose),
            stays: posed(stays, pose),
            side,
            weapons: [0, 1].map(|i| {
                weapons[i].map(|field| (field, pose.global[physique.arms[i].weapon].inverse()))
            }),
            ways: [apart, faces, -faces, front],
            brush: BRUSH,
        };
        // The rods are thicker than the hollow of a hand. `out_of` knows its
        // skin, and here the hand only goes no deeper than it is.
        let deep = between.in_weapons(Vec3::ZERO).0;
        between.brush += deep.max(0.0);
        Some(between)
    }

    /// How much deeper than it may the left hand is in the right one or in its
    /// weapon when it goes by `by`, and the way out of the deepest place.
    fn deepest(&self, by: Vec3) -> (f32, Vec3) {
        let (arm, weapon) = (self.in_arm(by), self.in_weapons(by));
        if weapon.0 > arm.0 { weapon } else { arm }
    }

    /// The same for the arm alone.
    fn in_arm(&self, by: Vec3) -> (f32, Vec3) {
        in_rods(&self.moves, &self.stays, by)
    }

    /// The same for the weapons alone.
    fn in_weapons(&self, by: Vec3) -> (f32, Vec3) {
        let mut deepest = (f32::MIN, Vec3::Z);
        for (weapon, rods, by, sign) in [
            (self.weapons[1], &self.moves, by, 1.0),
            (self.weapons[0], &self.stays, -by, -1.0),
        ] {
            let Some((field, back)) = weapon else {
                continue;
            };
            for rod in rods {
                let parts = (rod.way.length() / PART).ceil().max(1.0);
                for i in 0..=parts as usize {
                    let p = back.point(rod.from + by + rod.way * (i as f32 / parts));
                    let depth = rod.round - field.at(p) - self.brush;
                    if depth > deepest.0 {
                        let out = back.turn.inverse() * field.slope(p) * sign;
                        deepest = (depth, out);
                    }
                }
            }
        }
        deepest
    }

    /// The first place between `from` and `to` where the left hand is out of
    /// the right one. The hand is out at `to`.
    fn free(&self, [from, to]: [Vec3; 2]) -> Vec3 {
        let mut best = (f32::MAX, to);
        for i in 0..=STEPS {
            let by = from.lerp(to, i as f32 / STEPS as f32);
            let depth = self.deepest(by).0;
            if depth <= 0.0005 {
                return by;
            }
            if depth < best.0 {
                best = (depth, by);
            }
        }
        best.1
    }

    /// How much deeper the left hand is in the body when it goes by `by`
    /// (metres).
    fn in_body(&self, by: Vec3) -> f32 {
        let deep = |p: Vec3| self.body.depth(self.side, p).map_or(0.0, |d| d.0);
        (self.moves[FORE - 1..].iter())
            .map(|rod| {
                let p = rod.from + 0.5 * rod.way;
                // The skin lies round the bone.
                let skin = |deep: f32| if deep > 0.0 { deep + rod.round } else { 0.0 };
                skin(deep(p + by)) - skin(deep(p))
            })
            .fold(0.0, f32::max)
    }

    /// How much the right hand and its arm lie between `by` and `to` (0 to 1).
    fn blocked(&self, by: Vec3, to: Vec3) -> f32 {
        let deep = (1..=4)
            .map(|i| self.in_arm(by.lerp(to, i as f32 / 4.0)).0)
            .fold(0.0, f32::max);
        smooth(0.0, BLOCKED.1, deep)
    }

    /// The shortest part of the way `by` that leads out.
    fn settled(&self, by: Vec3) -> Vec3 {
        let (mut inside, mut out) = (0.0, 1.0);
        for _ in 0..5 {
            let half = 0.5 * (inside + out);
            if self.deepest(by * half).0 <= 0.0 {
                out = half;
            } else {
                inside = half;
            }
        }
        by * out
    }
}

/// How far a hand has to go so that it is out of the other one, and what that
/// costs. `last` is where it went before, and `ahead` where it is going. A way
/// that leads away from the last one costs `turns` times that more.
fn way_out(
    between: &Option<Between>,
    (last, ahead, turns): (Vec3, Vec3, f32),
    most: f32,
) -> (f32, Vec3) {
    let Some(between) = between.as_ref().filter(|b| b.deepest(Vec3::ZERO).0 > 0.0) else {
        return (0.0, Vec3::ZERO);
    };
    // The nearest way, from where the hand went before and from the clip.
    let mut best: Option<(f32, Vec3)> = None;
    let mut offer = |by: Vec3, deep: f32| {
        let way = if ahead == Vec3::ZERO {
            0.0
        } else {
            TURNS.0 * by.distance(ahead) + BLOCKED.0 * between.blocked(by, ahead)
        };
        let into = INTO * between.in_body(by) + STAYS.0 * deep;
        let cost = by.length() + turns * by.distance(last) + way + into;
        if best.is_none_or(|b| cost < b.0) {
            best = Some((cost, by));
        }
    };
    let mut nudged = Vec3::ZERO;
    for from in [last, Vec3::ZERO] {
        let mut by = from;
        let mut deep = f32::MAX;
        for _ in 0..TIMES.0 {
            let (depth, out) = between.deepest(by);
            deep = depth;
            if depth <= 0.0 {
                offer(between.settled(by), 0.0);
                break;
            }
            by = (by + out * (depth + 0.0005)).clamp_length_max(most);
        }
        if deep > 0.0 {
            deep = between.deepest(by).0.max(0.0);
            if deep < STAYS.1 {
                offer(by, deep);
            }
        }
        nudged = by;
        if last == Vec3::ZERO {
            break;
        }
    }
    // Fingers on both sides of the other hand hold it there. The whole hand
    // goes one way until it is out.
    let [apart, faces, behind, front] = between.ways;
    for way in [last, nudged, ahead, apart, faces, behind, front] {
        let way = way.normalize_or_zero();
        if way == Vec3::ZERO {
            continue;
        }
        let mut far = 0.0;
        for _ in 0..TIMES.1 {
            let depth = between.deepest(way * far).0;
            if depth <= 0.0 {
                offer(way * far, 0.0);
                break;
            }
            far += depth.max(0.004);
            if far > most {
                break;
            }
        }
    }
    // A hand that finds no way out goes as far as it can.
    best.unwrap_or((f32::MAX, nudged))
}

/// How deep the forearm of the left arm is in the right one and its hand.
pub(crate) fn forearms(physique: &Physique, pose: &Pose) -> f32 {
    let [moves, stays] = [0, 1].map(|i| posed(&physique.arms[i], pose));
    in_rods(&moves[..FORE], &stays, Vec3::ZERO).0
}

/// How deep both hands and forearms are in each other when the left hand and the
/// right one go by `by`.
pub(crate) fn together(physique: &Physique, pose: &Pose, by: [Vec3; 2]) -> f32 {
    let [moves, stays] = [0, 1].map(|i| posed(&physique.arms[i], pose));
    in_rods(&moves, &stays, by[0] - by[1]).0.max(0.0)
}

/// How far the left hand has to slide `way` until it is out of the right one:
/// the least of `range`, or its end (metres).
pub(crate) fn slides(physique: &Physique, pose: &Pose, way: Vec3, range: Range<f32>) -> f32 {
    // Crossed forearms are the elbows' work.
    let [moves, stays] = [0, 1].map(|i| posed(&physique.arms[i], pose));
    let mut far = range.start;
    while far < range.end {
        let hand = in_rods(&moves[FORE..], &stays, way * far).0;
        let depth = hand.max(in_rods(&moves[..1], &stays[FORE..], way * far).0);
        if depth <= 0.0 {
            break;
        }
        far += depth.max(0.002);
    }
    far.min(range.end)
}

/// How much deeper than it may `moves` is in `stays` when it goes by `by`, and
/// the way out of the deepest place.
fn in_rods(moves: &[Posed], stays: &[Posed], by: Vec3) -> (f32, Vec3) {
    let mut deepest = (f32::MIN, Vec3::Z);
    for a in moves {
        let from = a.from + by;
        for b in stays {
            let between = apart((from, a.way), (b.from, b.way));
            let depth = a.round + b.round - between.length() - TOUCH;
            if depth > deepest.0 {
                let out = between.normalize_or(a.way.cross(b.way).normalize_or(Vec3::Z));
                deepest = (depth, out);
            }
        }
    }
    deepest
}

fn posed(arm: &Arm, pose: &Pose) -> Vec<Posed> {
    (arm.rods.iter())
        .map(|rod| {
            let [from, to] = rod.ends.map(|end| Physique::spot(&pose.global, end));
            Posed {
                from,
                way: to - from,
                round: rod.round,
            }
        })
        .collect()
}

/// The shortest way from the second line to the first. Each is where it begins
/// and the way to its end.
fn apart((p, d): (Vec3, Vec3), (q, e): (Vec3, Vec3)) -> Vec3 {
    let r = p - q;
    let (a, b, c) = (
        d.length_squared().max(1e-9),
        d.dot(e),
        e.length_squared().max(1e-9),
    );
    let (f, g) = (d.dot(r), e.dot(r));
    let under = a * c - b * b;
    let mut s = if under > 1e-12 {
        ((b * g - c * f) / under).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut t = (b * s + g) / c;
    if !(0.0..=1.0).contains(&t) {
        t = t.clamp(0.0, 1.0);
        s = ((b * t - f) / a).clamp(0.0, 1.0);
    }
    r + d * s - e * t
}

/// The rods of the hand of `side` and of the forearm behind it.
pub(crate) fn rods(
    (figure, skeleton): (&Figure, &Skeleton),
    side: Side,
    [fore, hand]: [usize; 2],
    (fingers, faces): (&[Finger], Vec3),
) -> Vec<Rod> {
    let place = |joint: usize| skeleton.rest_global[joint];
    let of = |wanted: Part| -> Vec<Vec3> {
        (figure.rest.iter().zip(&figure.parts))
            .filter(|(_, part)| **part == wanted)
            .map(|(at, _)| *at)
            .collect()
    };
    let rod = |skin: &[Vec3], [from, to]: [Vec3; 2], joints: [usize; 2], thick: Option<Vec3>| {
        let way = (to - from).normalize_or(Vec3::Z);
        let up = (thick.unwrap_or(way.any_orthonormal_vector()))
            .reject_from_normalized(way)
            .normalize_or(way.any_orthonormal_vector());
        let side = way.cross(up);
        let long = from.distance(to);
        let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in skin {
            let p = *p - from;
            let at = [p.dot(up), p.dot(side)];
            let beside = thick.is_some() && at[1].abs() > BESIDE;
            if beside || !(0.15 * long..0.85 * long).contains(&p.dot(way)) {
                continue;
            }
            for i in 0..2 {
                (low[i], high[i]) = (low[i].min(at[i]), high[i].max(at[i]));
            }
        }
        if low[0] > high[0] {
            return None;
        }
        let half = [0, 1].map(|i| 0.5 * (high[i] - low[i]));
        let middle = [0, 1].map(|i| 0.5 * (high[i] + low[i]));
        let (round, shift) = match thick {
            Some(_) => (half[0], up * middle[0]),
            None => (0.5 * (half[0] + half[1]), up * middle[0] + side * middle[1]),
        };
        let spot = |joint: usize, at: Vec3| Spot {
            joint,
            at: place(joint).inverse().point(at),
        };
        Some(Rod {
            ends: [spot(joints[0], from + shift), spot(joints[1], to + shift)],
            round,
        })
    };
    let (wrist, elbow) = (place(hand).at, place(fore).at);
    let up = (elbow - wrist).normalize_or_zero();
    let skin = of(Part::Forearm(side));
    let mut rods: Vec<Option<Rod>> = (CUFF.windows(2))
        .map(|part| {
            let ends = [part[0], part[1]].map(|far| wrist + up * far);
            rod(&skin, ends, [fore, fore], None)
        })
        .collect();
    let skin = of(Part::Hand(side));
    for (number, finger) in fingers.iter().enumerate() {
        let joints: Vec<Joint> = finger
            .joints
            .iter()
            .copied()
            .chain(finger.last)
            .map(place)
            .collect();
        let carried = [
            finger.joints[0],
            finger.joints[1],
            finger.last.unwrap_or(finger.joints[1]),
        ];
        let line = finger.line([joints[0], joints[1], joints[joints.len() - 1]]);
        if number > 0 {
            let ends = [wrist.lerp(line[0], 0.2), line[0]];
            rods.push(rod(&skin, ends, [hand, hand], Some(faces)));
        }
        let own = of(Part::Finger(side, number as u8));
        for part in 0..3 {
            let ends = [line[part], line[part + 1]];
            let mut made = rod(&own, ends, [carried[part]; 2], None);
            // The skin ends at the tip.
            if let (2, Some(made)) = (part, &mut made) {
                let long = made.ends[0].at.distance(made.ends[1].at).max(1e-4);
                let short = (1.0 - made.round / long).clamp(0.1, 1.0);
                made.ends[1].at = made.ends[0].at.lerp(made.ends[1].at, short);
            }
            rods.push(made);
        }
    }
    rods.into_iter().flatten().collect()
}
