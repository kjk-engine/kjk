//! Arms out of the body.
//!
//! A clip lays a hand on the hip of the body it was made for. On a body with
//! other hips the hand is in them, or the forearm. The points round the arm
//! and the hand (`Physique::arms`) are looked up in the body's inside
//! (`Solid`). The deepest one is pushed out, the elbow and the wrist sharing
//! the way by how near they are to it. The hand keeps its turn, so a weapon
//! keeps its direction.

use std::f32::consts::{PI, TAU};

use asset_ja::rig::two_bone;
use glam::{Quat, Vec3};

use crate::apart::forearms;
use crate::figure::Side;
use crate::physique::{Arm, Physique, Reach};
use crate::pose::{Pose, eased, smooth};
use crate::solid::Trunk;

/// How deep an arm may lie in the floor (metres).
const LIES: f32 = 0.002;
/// A point this near to a joint, seen from above, cannot be lifted by turning
/// the joint, and one this far can (metres).
const LEVER: (f32, f32) = (0.05, 0.15);

/// How deep an arm may lie in the body: skin gives way (metres).
const TOUCH: f32 = 0.012;
/// The share of its length that a push stretches an arm to.
const PUSHED: f32 = 0.96;
/// How often the deepest point is pushed out.
const TIMES: usize = 6;
/// A push has to bring the deepest point out by this much to be worth it
/// (metres).
const BETTER: f32 = 0.002;
/// How fast the way out is taken (seconds). It hides that another point
/// becomes the deepest.
const EASE_S: f32 = 0.03;
/// How fast the upper arm and the forearm turn away from the clip, and how
/// fast they do it to stay out of the floor (radians each second).
const QUICK: (f32, f32) = (10.0, 12.0);
/// The most an elbow or a wrist is moved (metres).
const MOST: f32 = 0.14;
/// A point this deep in the body may be past its middle, and one deeper than
/// the second value surely comes out in front (metres).
const ASTRAY: (f32, f32) = (0.03, 0.06);
/// An arm is straight from this share of its length (none and all of it).
const STRAIGHT: (f32, f32) = (0.90, 0.98);
/// An elbow or a wrist this far before its shoulder is in front of the body
/// (metres).
const FRONT: f32 = 0.04;

/// What one arm is moved by, from pose to pose.
#[derive(Debug, Clone, Copy, Default)]
struct Pushed {
    elbow: Vec3,
    wrist: Vec3,
}

/// How far the upper arm and the forearm are turned from where the clip has
/// them, each under the joint above it.
type Turned = [Quat; 2];

/// How far ahead an arm is looked at (seconds), and the most that a joint
/// turns until then (radians).
const AHEAD: (f32, f32) = (0.05, 0.6);

/// Where a pose is going. An arm that starts to give way when it is in the
/// body is late.
#[derive(Debug, Clone, Default)]
pub(crate) struct Ahead {
    was: Vec<Quat>,
}

impl Ahead {
    /// The pose that comes soon if every joint goes on turning as it does.
    pub(crate) fn of<'a>(&mut self, pose: &Pose<'a>, step: f32) -> Option<Pose<'a>> {
        let now: Vec<Quat> = pose.local.iter().map(|j| j.turn).collect();
        let was = std::mem::replace(&mut self.was, now);
        if was.is_empty() || step <= 0.0 {
            return None;
        }
        let mut soon = pose.clone();
        for (joint, was) in soon.local.iter_mut().zip(was) {
            let (axis, angle) = (joint.turn * was.inverse()).normalize().to_axis_angle();
            let angle = (angle + PI).rem_euclid(TAU) - PI;
            if angle.abs() > 1e-4 {
                let more = (angle * AHEAD.0 / step).clamp(-AHEAD.1, AHEAD.1);
                joint.turn = (Quat::from_axis_angle(axis, more) * joint.turn).normalize();
            }
        }
        soon.update();
        Some(soon)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Arms {
    ahead: [Ahead; 2],
    pushed: [Pushed; 2],
    turned: [Turned; 2],
    begun: [bool; 2],
}

/// `was` turned towards `wanted`, by `most` (radians) at most.
pub(crate) fn towards(was: Quat, wanted: Quat, most: f32) -> Quat {
    let angle = was.angle_between(wanted);
    if angle <= most {
        wanted
    } else {
        was.slerp(wanted, most / angle)
    }
}

/// How much faster than the clip a correction turns the joints of an arm
/// (radians each second).
const FASTER: f32 = 7.0;
/// The same for a hand that holds the other one's weapon. It goes where that
/// does.
const HOLDS_ON: f32 = 12.0;

/// How the joints of both arms are turned in the model, from pose to pose. A
/// hand that takes a weapon anew, or a weapon that turns round in it, may want
/// the arm somewhere else at once. The arm goes there little faster than the
/// clip moves it.
#[derive(Debug, Clone, Default)]
pub struct Follow {
    clip: Option<[[Quat; 3]; 2]>,
    drawn: [Option<[Quat; 3]>; 2],
    /// How far the clip has turned each joint since the last pose (radians).
    went: [[f32; 3]; 2],
}

impl Follow {
    fn turns(physique: &Physique, pose: &Pose) -> [[Quat; 3]; 2] {
        std::array::from_fn(|side| {
            let arm = &physique.arms[side];
            [arm.upper, arm.fore, arm.hand].map(|j| pose.global[j].turn)
        })
    }

    /// How far the clip has turned each arm since the last pose (radians).
    pub fn went(&self) -> [f32; 2] {
        self.went.map(|arm| arm[0].max(arm[1]))
    }

    /// Notes the clip's own pose.
    pub fn clip(&mut self, physique: &Physique, pose: &Pose) {
        let now = Self::turns(physique, pose);
        if let Some(was) = self.clip {
            self.went = std::array::from_fn(|s| {
                std::array::from_fn(|i| was[s][i].angle_between(now[s][i]))
            });
        }
        self.clip = Some(now);
    }

    /// Notes how the arm of `side` is drawn after all.
    pub fn drawn(&mut self, physique: &Physique, pose: &Pose, side: Side) {
        let s = side.index();
        self.drawn[s] = Some(Self::turns(physique, pose)[s]);
    }

    /// Holds a corrected arm back. `on`: its hand holds the other one's weapon.
    /// Returns whether the arm is late.
    pub fn hold(
        &self,
        physique: &Physique,
        pose: &mut Pose,
        (side, on): (Side, bool),
        step: f32,
    ) -> bool {
        let s = side.index();
        let arm = &physique.arms[s];
        let mut late = false;
        if let Some(was) = self.drawn[s] {
            let wanted = Self::turns(physique, pose)[s];
            let faster = if on { HOLDS_ON } else { FASTER };
            let most = self.went[s].map(|clip| clip + faster * step);
            late = (0..3).any(|i| was[i].angle_between(wanted[i]) > most[i]);
            if late {
                for (i, joint) in [arm.upper, arm.fore, arm.hand].into_iter().enumerate() {
                    pose.turn(joint, towards(was[i], wanted[i], most[i]));
                    pose.update();
                }
            }
        }
        late
    }
}

impl Arms {
    /// Pushes the arm of `side` out of the body. A hand that is `held` (the
    /// second hand on a weapon) keeps its place and only its elbow moves.
    /// `bears` (0 to 1) is how much the floor is at 0.
    pub fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        step: f32,
        (side, held, bears): (Side, bool, f32),
    ) {
        let side = side.index();
        let arm = &physique.arms[side];
        let begun = std::mem::replace(&mut self.begun[side], true);
        let soon = self.ahead[side].of(pose, step);
        let joints = [arm.upper, arm.fore];
        let clip = joints.map(|j| pose.local[j].turn);
        let hand = pose.global[arm.hand].turn;
        let mut wanted = way_out(physique, arm, pose, (held, bears));
        if let Some(soon) = &soon {
            // The floor is left out: a body that rolls on it seems to go
            // through it.
            let then = way_out(physique, arm, soon, (held, 0.0));
            let far = |p: &Pushed| p.elbow.length() + p.wrist.length();
            if far(&then) > far(&wanted) {
                wanted = then;
            }
        }
        let now = &mut self.pushed[side];
        let share = if begun { eased(step, EASE_S) } else { 1.0 };
        now.elbow += (wanted.elbow - now.elbow) * share;
        now.wrist += (wanted.wrist - now.wrist) * share;
        if now.elbow.length_squared() + now.wrist.length_squared() > 1e-8 {
            bend(arm, pose, *now);
        }
        // An arm that a lying body presses down stays over the floor.
        let quick = if !held && off_floor(arm, pose, bears) {
            QUICK.1
        } else {
            QUICK.0
        };
        // Another way out may turn up from one frame to the next. The arm
        // takes its time to get there.
        let turned: Turned = std::array::from_fn(|i| {
            let wanted = pose.local[joints[i]].turn * clip[i].inverse();
            if begun {
                towards(self.turned[side][i], wanted, quick * step.max(0.0))
            } else {
                wanted
            }
        });
        self.turned[side] = turned;
        for i in 0..2 {
            pose.local[joints[i]].turn = (turned[i] * clip[i]).normalize();
        }
        pose.update();
        pose.turn(arm.hand, hand);
        pose.update();
    }
}

/// An arm this deep in the body moves its elbow and its shoulder (metres).
const DEEP: f32 = 0.014;
/// How much farther each trial goes, and the most that the elbow swings and
/// the shoulder comes forward (degrees).
const TRIES: f32 = 8.0;
const ASIDE: [f32; 2] = [34.0, 28.0];
/// The most that the elbow of a hand on a weapon swings (degrees). Its wrist
/// bends less when the elbow goes out.
const GRIPS: f32 = 74.0;
/// How deep an arm may stay in the body for each degree that its elbow swings
/// less, that its shoulder stays back, and that its upper arm and its forearm
/// keep the clip's turns (metres). A straight arm bends far for a small move
/// of its shoulder.
const WORTH: [f32; 3] = [3e-4, 2e-4, 2e-4];
/// A wrist that is bent further than this is eased by the elbow (degrees), and
/// how deep an arm may stay in the body for each degree more, and for the
/// square of that (metres). No wrist bends much further than 70 degrees.
const BOWED: f32 = 58.0;
const EASES: [f32; 2] = [1.6e-3, 1.2e-4];
/// How deep an arm may stay in the body for each metre that its elbow rises
/// over its shoulder and over where the clip has it. A hand in front of the
/// chest looks wrong under a raised elbow.
const RAISED: f32 = 0.35;
/// An arm this near to the floor stays as it is (metres).
const LOW: f32 = 0.10;
/// What an arm that comes into the body tries first.
const WIDE: [[f32; 2]; 14] = [
    [-16.0, 0.0],
    [16.0, 0.0],
    [-32.0, 0.0],
    [32.0, 0.0],
    [0.0, 16.0],
    [-16.0, 16.0],
    [16.0, 16.0],
    [-32.0, 16.0],
    [32.0, 16.0],
    [0.0, 28.0],
    [-16.0, 28.0],
    [16.0, 28.0],
    [-32.0, 28.0],
    [32.0, 28.0],
];
/// What an arm with a bent wrist tries besides.
const WIDER: [[f32; 2]; 4] = [[-50.0, 0.0], [50.0, 0.0], [-70.0, 0.0], [70.0, 0.0]];
/// A forearm this deep in the other one moves its elbow (metres).
const CROSSED: f32 = 0.004;
/// How much every point in the body counts against the deepest one.
const ALL: f32 = 0.15;
/// How fast it moves (seconds, and radians each second at most in a clip that
/// is slower).
const ASIDE_S: f32 = 0.04;
const ASIDE_FAST: f32 = 3.5;

/// How far the wrist of an arm is bent further than is easy (degrees).
fn bowed(arm: &Arm, pose: &Pose) -> f32 {
    let fore = pose.at(arm.hand) - pose.at(arm.fore);
    let hand = pose.global[arm.hand].turn * arm.ahead;
    (hand.angle_between(fore).to_degrees() - BOWED).max(0.0)
}

/// Arms out of the body while both hands stay where they are. A swing across
/// the body lays the upper arm on the chest. A broad chest pushes it away: the
/// elbow goes round the line from the shoulder to the wrist, and the shoulder
/// comes forward.
#[derive(Debug, Clone, Default)]
pub struct Elbows {
    ahead: [Ahead; 2],
    /// The best way aside that has been found for each arm: how far its elbow
    /// swings and how far its shoulder comes forward (degrees).
    best: [[f32; 2]; 2],
    /// The way that it has gone (degrees).
    gone: [[f32; 2]; 2],
    /// How far that has turned the upper arm and the forearm.
    turned: [Turned; 2],
    begun: [bool; 2],
}

impl Elbows {
    /// The arm of `side`. `went` is how far the clip has turned it since the
    /// last pose (radians). The wrist of a hand that `grips` a weapon is bent
    /// as little as the elbow can help.
    pub fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (side, grips): (Side, bool),
        (step, went, bears): (f32, f32, f32),
    ) {
        let side = side.index();
        let arm = &physique.arms[side];
        let soon = self.ahead[side].of(pose, step);
        // Next to the floor an arm keeps the way that `Arms` found.
        let low = bears > 0.0
            && arm
                .reach
                .iter()
                .any(|r| Physique::spot(&pose.global, r.spot).z < LOW);
        // The skin round the shoulder goes along with the collar.
        let mut trunk = physique.solid.posed(pose);
        let mut then = soon.as_ref().map(|soon| physique.solid.posed(soon));
        // How deep the arm is, all its points together, and either hand.
        let is_arm = |r: &&Reach| r.along < 1.9;
        let deep = |trunk: &mut Trunk, pose: &Pose| {
            trunk.follow(pose, |joint| arm.limb.contains(&joint));
            let deep = |(side, reach): (Side, &Reach)| {
                trunk
                    .depth(side, Physique::spot(&pose.global, reach.spot))
                    .map_or(0.0, |d| d.0)
            };
            let [most, all] = (arm.reach.iter().filter(is_arm))
                .map(|r| deep((arm.side, r)))
                .fold([0.0f32; 2], |[most, all], d| {
                    [most.max(d), all + (d - TOUCH).max(0.0)]
                });
            let hand = (physique.arms.iter())
                .flat_map(|arm| arm.reach.iter().map(|r| (arm.side, r)))
                .filter(|(_, r)| !is_arm(r))
                .map(deep)
                .fold(0.0, f32::max);
            [most, all, hand]
        };
        let mut best = if low { [0.0; 2] } else { self.best[side] };
        let [mut worst, _, hand] = deep(&mut trunk, pose);
        let mut hands = [hand; 2];
        if let (Some(then), Some(soon)) = (&mut then, &soon) {
            let [arm, _, hand] = deep(then, soon);
            worst = worst.max(arm);
            hands[1] = hand;
        }
        let eases = grips && bowed(arm, pose) > 0.0;
        // The left forearm goes round the right one, which is in its place.
        let crossed = |pose: &Pose| {
            if side == Side::Left.index() {
                forearms(physique, pose).max(0.0)
            } else {
                0.0
            }
        };
        let crosses = crossed(pose) > CROSSED;
        let up = pose.global[arm.chest].turn
            * physique.skeleton.rest_global[arm.chest].turn.inverse()
            * Vec3::Z;
        let raised = |pose: &Pose| (pose.at(arm.fore) - pose.at(arm.upper)).dot(up);
        let clip_raised = raised(pose).max(0.0);
        if !low && (best != [0.0; 2] || worst > DEEP || eases || crosses) {
            let mut trial = pose.trial(&arm.limb);
            let mut later = soon.as_ref().map(|soon| soon.trial(&arm.limb));
            let mut cost = |[swing, forward]: [f32; 2]| {
                trial.again(pose);
                let turned = aside(physique, arm, &mut trial, [swing, forward]);
                let far: f32 = turned
                    .iter()
                    .map(|t| t.angle_between(Quat::IDENTITY).to_degrees())
                    .sum();
                let [mut most, mut all, hand] = deep(&mut trunk, &trial);
                // A shoulder that comes forward takes the chest to the hands.
                let mut into = (hand - hands[0]).max(0.0);
                if let (Some(then), Some(later), Some(soon)) = (&mut then, &mut later, &soon) {
                    later.again(soon);
                    aside(physique, arm, later, [swing, forward]);
                    let [a, b, hand] = deep(then, later);
                    (most, all) = (most.max(a), all.max(b));
                    into = into.max(hand - hands[1]);
                }
                (most - TOUCH).max(0.0)
                    + crossed(&trial)
                    + into
                    + ALL * all
                    + WORTH[0] * swing.abs()
                    + WORTH[1] * forward
                    + WORTH[2] * far
                    + RAISED * (raised(&trial) - clip_raised).max(0.0)
                    + if grips {
                        let bowed = bowed(arm, &trial);
                        EASES[0] * bowed + EASES[1] * bowed * bowed
                    } else {
                        0.0
                    }
            };
            let mut least = cost(best);
            let mut try_all = |ways: &[[f32; 2]], mut best: [f32; 2]| {
                for &way in ways {
                    let now = cost(way);
                    if now < least {
                        (least, best) = (now, way);
                    }
                }
                best
            };
            if best == [0.0; 2] {
                best = try_all(&WIDE, best);
                if eases || crosses {
                    best = try_all(&WIDER, best);
                }
            }
            let [swing, forward] = best;
            let most = if grips || crosses { GRIPS } else { ASIDE[0] };
            let near = [
                [-TRIES, 0.0],
                [TRIES, 0.0],
                [0.0, -TRIES],
                [0.0, TRIES],
                [-3.0 * TRIES, 0.0],
                [3.0 * TRIES, 0.0],
                // The arm may no longer need a way aside.
                [-swing, -forward],
                [-0.5 * swing, -0.5 * forward],
            ];
            let near = near.map(|[a, b]| {
                [
                    (swing + a).clamp(-most, most),
                    (forward + b).clamp(0.0, ASIDE[1]),
                ]
            });
            best = try_all(&near, best);
        }
        self.best[side] = best;
        let most = (ASIDE_FAST * step).max(0.6 * went).to_degrees();
        let was = self.gone[side];
        let mut gone = best;
        if self.begun[side] {
            // Neither may one of its joints go faster.
            let to = [0, 1].map(|i| ((best[i] - was[i]) * eased(step, ASIDE_S)).clamp(-most, most));
            let mut trial = pose.trial(&arm.limb);
            let mut share = 1.0;
            for _ in 0..4 {
                gone = [0, 1].map(|i| was[i] + to[i] * share);
                trial.again(pose);
                let now = aside(physique, arm, &mut trial, gone);
                let fast =
                    |i: usize| now[i].angle_between(self.turned[side][i]).to_degrees() > 1.3 * most;
                if !fast(0) && !fast(1) {
                    break;
                }
                share *= 0.4;
            }
        }
        self.gone[side] = gone;
        self.turned[side] = if gone.iter().any(|g| g.abs() > 0.05) {
            aside(physique, arm, pose, gone)
        } else {
            Default::default()
        };
        self.begun[side] = true;
    }
}

/// Brings a shoulder forward and swings the elbow round the line from the
/// shoulder to the wrist (degrees). The hand keeps its place and its turn.
/// Returns how far the upper arm and the forearm have turned.
fn aside(physique: &Physique, arm: &Arm, pose: &mut Pose, [swing, forward]: [f32; 2]) -> Turned {
    let hand = pose.global[arm.hand];
    let was = [arm.upper, arm.fore].map(|j| pose.global[j].turn);
    if forward > 0.0 {
        let chest =
            pose.global[arm.chest].turn * physique.skeleton.rest_global[arm.chest].turn.inverse();
        let collar = pose.global[arm.collar];
        let axis = (pose.at(arm.upper) - collar.at)
            .cross(chest * Vec3::Y)
            .normalize_or_zero();
        pose.turn(
            arm.collar,
            Quat::from_axis_angle(axis, forward.to_radians()) * collar.turn,
        );
        pose.update();
        move_wrist(arm, pose, hand.at, None);
    }
    let axis = (pose.at(arm.hand) - pose.at(arm.upper)).normalize_or_zero();
    let turn = Quat::from_axis_angle(axis, swing.to_radians());
    // The forearm rides on the upper arm.
    pose.turn(arm.upper, turn * pose.global[arm.upper].turn);
    pose.update();
    pose.turn(arm.hand, hand.turn);
    pose.update();
    let now = [arm.upper, arm.fore].map(|j| pose.global[j].turn);
    [0, 1].map(|i| (now[i] * was[i].inverse()).normalize())
}

/// How far the elbow and the wrist have to go.
fn way_out(physique: &Physique, arm: &Arm, pose: &Pose, (held, bears): (bool, f32)) -> Pushed {
    let mut pushed = Pushed::default();
    // The best of all tries. Another point may come into the body on the way.
    let mut best = (f32::MAX, pushed);
    let mut trial = pose.trial(&arm.limbs);
    let trunk = physique.solid.posed(pose);
    // The nearest way out of the middle of the chest may lead through the
    // back. An arm that the clip has in front of the shoulder comes out in
    // front.
    let chest = &pose.global[arm.chest];
    let ahead = chest.turn * physique.skeleton.rest_global[arm.chest].turn.inverse() * Vec3::Y;
    let front = [arm.fore, arm.hand]
        .iter()
        .any(|&j| (pose.at(j) - pose.at(arm.upper)).dot(ahead) > FRONT);
    // Fingers leave a head on the side of their own wrist. The nearest way out
    // may be on the left in one moment and on the right in the next.
    let aside = trunk.from_head(pose.at(arm.hand));
    // They leave the other upper arm on the side of their own wrist, too.
    let beside = {
        let other = &physique.arms[1 - arm.side.index()];
        let [top, end] = [other.upper, other.fore].map(|j| pose.at(j));
        let way = (end - top).normalize_or(Vec3::Z);
        let off = pose.at(arm.hand) - top;
        (off - way * off.dot(way)).normalize_or(ahead)
    };
    for time in 0..=TIMES {
        let mut deepest: Option<(Vec3, f32, Vec3, f32)> = None;
        for reach in &arm.reach {
            let p = Physique::spot(&trial.global, reach.spot);
            let floor = (bears > 0.5).then_some((TOUCH - p.z, Vec3::Z));
            for (depth, out) in trunk.depth(arm.side, p).into_iter().chain(floor) {
                if depth > TOUCH && deepest.is_none_or(|d| d.1 < depth) {
                    deepest = Some((p, depth, out, reach.along));
                }
            }
        }
        let Some((p, mut depth, mut out, along)) = deepest else {
            return pushed;
        };
        if depth < best.0 - BETTER {
            best = (depth, pushed);
        }
        if time == TIMES {
            break;
        }
        let astray = smooth(ASTRAY.0, ASTRAY.1, depth);
        // As far as the skin is this way.
        let to_skin = |out: Vec3, mut far: f32| {
            for _ in 0..8 {
                match trunk.depth(arm.side, p + out * far) {
                    Some((more, _)) if more > TOUCH && far < MOST => far += more,
                    _ => break,
                }
            }
            far
        };
        if let Some(far) = trunk.leaves_head(p, aside).filter(|_| along > 1.0) {
            (out, depth) = (aside, far.max(TOUCH));
        } else if front && astray > 0.0 && out.dot(ahead) < 0.7 {
            out = (out + ahead * astray * (1.0 - out.dot(ahead))).normalize_or(ahead);
            depth = to_skin(out, depth);
        } else if along > 1.0 && trunk.in_upper(arm.side, p) {
            out = beside;
            depth = to_skin(out, 0.5 * depth);
        }
        let way = out * (depth - TOUCH + 0.002);
        // How much of a move of the elbow and of the wrist arrives at the
        // point: the least of both that brings it out.
        let (elbow, wrist) = if along <= 1.0 {
            // The elbow of a straight arm only goes along with the wrist.
            let [a, b, c] = [arm.upper, arm.fore, arm.hand].map(|j| trial.at(j));
            let long = a.distance(b) + b.distance(c);
            let straight = smooth(STRAIGHT.0, STRAIGHT.1, a.distance(c) / long);
            (
                along.max(0.3) * (1.0 - 0.5 * straight),
                0.5 * along * straight,
            )
        } else {
            let t = (along - 1.0).min(1.0);
            (1.0 - t, t)
        };
        let wrist = if held { 0.0 } else { wrist };
        let sum = (elbow * elbow + wrist * wrist).max(0.15);
        pushed.elbow = (pushed.elbow + way * (elbow / sum)).clamp_length_max(MOST);
        pushed.wrist = (pushed.wrist + way * (wrist / sum)).clamp_length_max(MOST);
        trial.again(pose);
        bend(arm, &mut trial, pushed);
    }
    best.1
}

/// How far the points of an arm between `from` and `to` along it are under the
/// floor, and the deepest of them.
fn under(arm: &Arm, pose: &Pose, from: f32, to: f32) -> Option<(f32, Vec3)> {
    (arm.reach.iter())
        .filter(|r| r.along > from && r.along <= to)
        .map(|r| {
            let p = Physique::spot(&pose.global, r.spot);
            (r.round - p.z - LIES, p)
        })
        .filter(|(deep, _)| *deep > 0.0)
        .max_by(|a, b| a.0.total_cmp(&b.0))
}

/// Takes an arm out of the floor, which is at 0. The upper arm turns at the
/// shoulder, then the forearm at the elbow, and a hand that is still under the
/// floor is lifted by the arm. `bears` (0 to 1) is how much of that is done.
/// Returns whether the arm was in the floor.
fn off_floor(arm: &Arm, pose: &mut Pose, bears: f32) -> bool {
    if bears <= 0.0 {
        return false;
    }
    let mut was = false;
    for (joint, from, to) in [(arm.upper, 0.0, 1.0), (arm.fore, 1.0, 1.95)] {
        for _ in 0..2 {
            let Some((deep, p)) = under(arm, pose, from, to) else {
                break;
            };
            was = true;
            let rel = p - pose.at(joint);
            let long = rel.length().max(1e-3);
            let level = |z: f32| (z / long).clamp(-1.0, 1.0).asin();
            // An arm that points at the floor cannot turn away from it.
            let lever = smooth(LEVER.0, LEVER.1, rel.with_z(0.0).length());
            let turn = level(rel.z + deep * bears * lever) - level(rel.z);
            let axis = rel.cross(Vec3::Z).normalize_or_zero();
            let turned = pose.global[joint].turn;
            pose.turn(joint, Quat::from_axis_angle(axis, turn) * turned);
            pose.update();
        }
    }
    for _ in 0..2 {
        let Some((deep, _)) = under(arm, pose, 1.95, 3.0) else {
            break;
        };
        was = true;
        let goal = pose.at(arm.hand) + Vec3::Z * deep * bears;
        // The elbow of an arm that lies on the floor goes up.
        let side = pose.at(arm.fore) - pose.at(arm.upper) + Vec3::Z * 0.03;
        move_wrist(arm, pose, goal, Some((side, 1.0)));
    }
    was
}

/// Moves the wrist by `pushed.wrist` and swings the elbow towards where
/// `pushed.elbow` puts it. The hand keeps its turn.
fn bend(arm: &Arm, pose: &mut Pose, pushed: Pushed) {
    let points = [arm.upper, arm.fore, arm.hand].map(|j| pose.at(j));
    // The elbow of an arm that is pushed straight snaps when it bends again.
    let [a, b, c] = points;
    let most = (a.distance(b) + b.distance(c)) * PUSHED;
    let goal = a + (c + pushed.wrist - a).clamp_length_max(most.max(a.distance(c)));
    let side = points[1] + pushed.elbow - points[0];
    let pole = (pushed.elbow.length_squared() > 1e-8).then_some((side, 1.0));
    move_wrist(arm, pose, goal, pole);
}

/// The most that a shoulder comes forward for a hand that does not reach
/// (radians).
const SHOULDER: f32 = 0.35;
/// The share of its length that an arm stretches to.
const STRETCH: f32 = 0.985;

/// Whether the wrist gets to `goal` without the shoulder's help.
pub fn within(arm: &Arm, pose: &Pose, goal: Vec3) -> bool {
    let [a, b, c] = [arm.upper, arm.fore, arm.hand].map(|j| pose.at(j));
    a.distance(goal) <= (a.distance(b) + b.distance(c)) * STRETCH
}

/// Brings the shoulder nearer to `goal`, where the wrist is to go, if the arm
/// is too short. Returns how far it still is from it (metres).
pub fn reach_out(arm: &Arm, pose: &mut Pose, goal: Vec3) -> f32 {
    let long = |pose: &Pose| {
        let [a, b, c] = [arm.upper, arm.fore, arm.hand].map(|j| pose.at(j));
        (a.distance(b) + b.distance(c)) * STRETCH
    };
    let long = long(pose);
    let short = |shoulder: Vec3| (shoulder.distance(goal) - long).max(0.0);
    let miss = short(pose.at(arm.upper));
    if miss <= 0.0 {
        return 0.0;
    }
    let collar = pose.global[arm.collar];
    let shoulder = pose.at(arm.upper) - collar.at;
    let full = Quat::from_rotation_arc(
        shoulder.normalize_or(Vec3::Z),
        (goal - collar.at).normalize_or(Vec3::Z),
    );
    let angle = full.angle_between(Quat::IDENTITY);
    let part = |t: f32| Quat::IDENTITY.slerp(full, (t * SHOULDER / angle.max(1e-4)).min(1.0));
    // The least turn that is enough.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..8 {
        let middle = 0.5 * (low + high);
        if short(collar.at + part(middle) * shoulder) > 0.0 {
            low = middle
        } else {
            high = middle
        }
    }
    // The arm keeps its turn, and only its shoulder moves.
    let turn = pose.global[arm.upper].turn;
    pose.turn(arm.collar, part(high) * collar.turn);
    pose.update();
    pose.turn(arm.upper, turn);
    pose.update();
    short(pose.at(arm.upper))
}

/// The most that the chest turns for a hand that does not reach (radians).
const CHEST: f32 = 0.35;

/// How far the chest turns so that the wrist of `arm` gets to `goal`, in the
/// chest's space. The shoulder comes forward as well.
pub fn lean_in(arm: &Arm, pose: &Pose, goal: Vec3) -> Quat {
    let mut trial = pose.trial(&arm.limb);
    if reach_out(arm, &mut trial, goal) <= 0.0 {
        return Quat::IDENTITY;
    }
    let chest = pose.global[arm.chest];
    let shoulder = pose.at(arm.upper) - chest.at;
    let full = Quat::from_rotation_arc(
        shoulder.normalize_or(Vec3::Z),
        (goal - chest.at).normalize_or(Vec3::Z),
    );
    let angle = full.angle_between(Quat::IDENTITY);
    let most = (CHEST / angle.max(1e-4)).min(1.0);
    // The least turn that is enough. The goal turns back instead of the chest.
    let (mut low, mut high) = (0.0, most);
    for _ in 0..6 {
        let middle = 0.5 * (low + high);
        let back = Quat::IDENTITY.slerp(full, middle).inverse();
        trial.again(pose);
        if reach_out(arm, &mut trial, chest.at + back * (goal - chest.at)) > 0.0 {
            low = middle
        } else {
            high = middle
        }
    }
    let turn = Quat::IDENTITY.slerp(full, high);
    (chest.turn.inverse() * turn * chest.turn).normalize()
}

/// Turns the chest by `lean`, in its own space. The head keeps its turn and
/// the hand of `other` its place.
pub fn turn_chest(physique: &Physique, pose: &mut Pose, other: &Arm, lean: Quat) {
    let hand = pose.global[other.hand];
    let neck = physique.neck.map(|neck| (neck, pose.global[neck].turn));
    pose.turn(
        other.chest,
        (pose.global[other.chest].turn * lean).normalize(),
    );
    pose.update();
    if let Some((neck, turn)) = neck {
        pose.turn(neck, turn);
    }
    pose.turn(other.hand, hand.turn);
    pose.update();
    move_wrist(other, pose, hand.at, None);
}

/// An arm whose elbow is less than this off the line from the shoulder to the
/// wrist has no side of its own (metres).
const BENT: f32 = 0.01;

/// Bends an arm so that its wrist comes to `goal`, the hand keeping its turn
/// in the model's space. `pole` is the side that the elbow goes to.
pub fn move_wrist(arm: &Arm, pose: &mut Pose, goal: Vec3, pole: Option<(Vec3, f32)>) {
    let points = [arm.upper, arm.fore, arm.hand].map(|j| pose.at(j));
    let turns = [arm.upper, arm.fore, arm.hand].map(|j| pose.global[j].turn);
    let behind = turns[0] * arm.behind * BENT;
    let Some([first, second]) = two_bone(points, goal, behind, pole) else {
        return;
    };
    pose.turn(arm.upper, first * turns[0]);
    pose.update();
    // The forearm may hang from a joint between it and the upper arm.
    pose.turn(arm.fore, second * first * turns[1]);
    pose.update();
    pose.turn(arm.hand, turns[2]);
    pose.update();
}
