//! Arms out of the body.
//!
//! A clip lays a hand on the hip of the body it was made for. On a body with
//! other hips the hand is in them, or the forearm. The points round the arm
//! and the hand (`Physique::arms`) are looked up in the body's inside
//! (`Solid`). The deepest one is pushed out, the elbow and the wrist sharing
//! the way by how near they are to it. The hand keeps its turn, so a weapon
//! keeps its direction.

use asset_ja::rig::two_bone;
use glam::{Quat, Vec3};

use crate::figure::Side;
use crate::physique::{Arm, Physique};
use crate::pose::{Pose, eased, smooth};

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
const QUICK: (f32, f32) = (7.0, 12.0);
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

#[derive(Debug, Clone, Default)]
pub struct Arms {
    pushed: [Pushed; 2],
    turned: [Turned; 2],
    begun: bool,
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

/// The fastest that a correction turns a joint of an arm in a clip that is
/// slower (radians each second).
const FASTEST: f32 = 11.0;
/// How much faster the left arm may go for each second that its hand has held
/// the right hand's weapon firmly (radians each second). A swing takes both
/// arms along.
const FIRMER: f32 = 60.0;

/// How the joints of both arms are turned, each under the joint above it, from
/// pose to pose. A hand that takes a weapon anew, or a weapon that turns round
/// in it, may want the arm somewhere else at once. The arm goes there no
/// faster than this, or than the clip moves it.
#[derive(Debug, Clone, Default)]
pub struct Follow {
    clip: Option<[[Quat; 3]; 2]>,
    drawn: [Option<[Quat; 3]>; 2],
    /// How far the clip has turned each joint since the last pose (radians).
    went: [[f32; 3]; 2],
    /// How long the left hand has held the right hand's weapon firmly
    /// (seconds).
    firm: f32,
}

impl Follow {
    fn joints(physique: &Physique) -> [[usize; 3]; 2] {
        std::array::from_fn(|side| {
            let arm = &physique.arms[side];
            [arm.upper, arm.fore, arm.hand]
        })
    }

    /// How far the clip has turned each arm since the last pose (radians).
    pub fn went(&self) -> [f32; 2] {
        self.went.map(|arm| arm[0].max(arm[1]))
    }

    /// Notes the clip's own pose.
    pub fn clip(&mut self, physique: &Physique, pose: &Pose) {
        let now = Self::joints(physique).map(|arm| arm.map(|j| pose.local[j].turn));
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
        self.drawn[s] = Some(Self::joints(physique)[s].map(|j| pose.local[j].turn));
    }

    /// Holds a corrected arm back. `firm` says that the hand holds the other
    /// hand's weapon and is not on its way to it. Returns whether the arm is
    /// late.
    pub fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        side: Side,
        (firm, step): (bool, f32),
    ) -> bool {
        let s = side.index();
        let [upper, fore, hand] = Self::joints(physique)[s];
        if side == Side::Left {
            self.firm = if firm { self.firm + step } else { 0.0 };
        }
        let mut late = false;
        if let Some(was) = self.drawn[s] {
            let firmer = if side == Side::Left {
                FIRMER * self.firm
            } else {
                0.0
            };
            let most = self.went[s].map(|clip| clip.max((FASTEST + firmer) * step));
            let turn = pose.global[hand].turn;
            for (i, joint) in [upper, fore].into_iter().enumerate() {
                let wanted = pose.local[joint].turn;
                late |= was[i].angle_between(wanted) > most[i];
                pose.local[joint].turn = towards(was[i], wanted, most[i]).normalize();
            }
            if late {
                pose.update();
                pose.turn(hand, turn);
            }
            let wanted = pose.local[hand].turn;
            late |= was[2].angle_between(wanted) > most[2];
            if late {
                pose.local[hand].turn = towards(was[2], wanted, most[2]).normalize();
                pose.update();
            }
        }
        self.drawn[s] = Some([upper, fore, hand].map(|j| pose.local[j].turn));
        late
    }
}

impl Arms {
    /// Pushes both arms of `pose` out of the body. A hand that is `held`
    /// (the second hand on a weapon) keeps its place and only its elbow
    /// moves. `bears` (0 to 1) is how much the floor is at 0.
    pub fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        step: f32,
        (held, bears): ([bool; 2], f32),
    ) {
        for (side, arm) in physique.arms.iter().enumerate() {
            let joints = [arm.upper, arm.fore];
            let clip = joints.map(|j| pose.local[j].turn);
            let hand = pose.global[arm.hand].turn;
            let wanted = way_out(physique, arm, pose, (held[side], bears));
            let now = &mut self.pushed[side];
            let share = if self.begun { eased(step, EASE_S) } else { 1.0 };
            now.elbow += (wanted.elbow - now.elbow) * share;
            now.wrist += (wanted.wrist - now.wrist) * share;
            if now.elbow.length_squared() + now.wrist.length_squared() > 1e-8 {
                bend(arm, pose, *now);
            }
            // An arm that a lying body presses down stays over the floor.
            let quick = if !held[side] && off_floor(arm, pose, bears) {
                QUICK.1
            } else {
                QUICK.0
            };
            // Another way out may turn up from one frame to the next. The arm
            // takes its time to get there.
            let turned: Turned = std::array::from_fn(|i| {
                let wanted = pose.local[joints[i]].turn * clip[i].inverse();
                if self.begun {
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
        self.begun = true;
    }
}

/// An arm this deep in the body moves its elbow and its shoulder (metres).
const DEEP: f32 = 0.018;
/// How much farther each trial goes, and the most that the elbow swings and
/// the shoulder comes forward (degrees).
const TRIES: f32 = 8.0;
const ASIDE: [f32; 2] = [34.0, 28.0];
/// How deep an arm may stay in the body for each degree that its elbow swings
/// less, that its shoulder stays back, and that its upper arm and its forearm
/// keep the clip's turns (metres). A straight arm bends far for a small move
/// of its shoulder.
const WORTH: [f32; 3] = [3e-4, 2e-4, 2e-4];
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
/// How much every point in the body counts against the deepest one.
const ALL: f32 = 0.15;
/// How fast it moves (seconds, and radians each second at most in a clip that
/// is slower).
const ASIDE_S: f32 = 0.04;
const ASIDE_FAST: f32 = 3.5;

/// Arms out of the body while both hands stay where they are. A swing across
/// the body lays the upper arm on the chest. A broad chest pushes it away: the
/// elbow goes round the line from the shoulder to the wrist, and the shoulder
/// comes forward.
#[derive(Debug, Clone, Default)]
pub struct Elbows {
    /// The best way aside that has been found for each arm: how far its elbow
    /// swings and how far its shoulder comes forward (degrees).
    best: [[f32; 2]; 2],
    /// The way that it has gone (degrees).
    gone: [[f32; 2]; 2],
    /// How far that has turned the upper arm and the forearm.
    turned: [Turned; 2],
    begun: bool,
}

impl Elbows {
    /// `went` is how far the clip has turned each arm since the last pose
    /// (radians).
    pub fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (step, went): (f32, [f32; 2]),
        bears: f32,
    ) {
        for (side, arm) in physique.arms.iter().enumerate() {
            // Next to the floor an arm keeps the way that `Arms` found.
            let low = bears > 0.0
                && arm
                    .reach
                    .iter()
                    .any(|r| Physique::spot(&pose.global, r.spot).z < LOW);
            // The skin round the shoulder goes along with the collar.
            let mut trunk = physique.solid.posed(pose);
            let mut deep = |pose: &Pose| {
                trunk.follow(pose, |joint| arm.limb.contains(&joint));
                (arm.reach.iter().filter(|r| r.along < 1.9))
                    .map(|reach| {
                        trunk
                            .depth(Physique::spot(&pose.global, reach.spot))
                            .map_or(0.0, |d| d.0)
                    })
                    .fold([0.0f32; 2], |[most, all], d| {
                        [most.max(d), all + (d - TOUCH).max(0.0)]
                    })
            };
            let mut best = if low { [0.0; 2] } else { self.best[side] };
            if !low && (best != [0.0; 2] || deep(pose)[0] > DEEP) {
                let mut trial = pose.trial(&arm.limb);
                let mut cost = |[swing, forward]: [f32; 2]| {
                    trial.again(pose);
                    let turned = aside(physique, arm, &mut trial, [swing, forward]);
                    let far: f32 = turned
                        .iter()
                        .map(|t| t.angle_between(Quat::IDENTITY).to_degrees())
                        .sum();
                    let [most, all] = deep(&trial);
                    (most - TOUCH).max(0.0)
                        + ALL * all
                        + WORTH[0] * swing.abs()
                        + WORTH[1] * forward
                        + WORTH[2] * far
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
                }
                let [swing, forward] = best;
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
                        (swing + a).clamp(-ASIDE[0], ASIDE[0]),
                        (forward + b).clamp(0.0, ASIDE[1]),
                    ]
                });
                best = try_all(&near, best);
            }
            self.best[side] = best;
            let most = (ASIDE_FAST * step).max(0.6 * went[side]).to_degrees();
            let was = self.gone[side];
            let mut gone = best;
            if self.begun {
                // Neither may one of its joints go faster.
                let to =
                    [0, 1].map(|i| ((best[i] - was[i]) * eased(step, ASIDE_S)).clamp(-most, most));
                let mut trial = pose.trial(&arm.limb);
                let mut share = 1.0;
                for _ in 0..4 {
                    gone = [0, 1].map(|i| was[i] + to[i] * share);
                    trial.again(pose);
                    let now = aside(physique, arm, &mut trial, gone);
                    let fast = |i: usize| {
                        now[i].angle_between(self.turned[side][i]).to_degrees() > 1.3 * most
                    };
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
        }
        self.begun = true;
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
    for time in 0..=TIMES {
        let mut deepest: Option<(Vec3, f32, Vec3, f32)> = None;
        for reach in &arm.reach {
            let p = Physique::spot(&trial.global, reach.spot);
            let floor = (bears > 0.5).then_some((TOUCH - p.z, Vec3::Z));
            for (depth, out) in trunk.depth(p).into_iter().chain(floor) {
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
        if front && astray > 0.0 && out.dot(ahead) < 0.7 {
            out = (out + ahead * astray * (1.0 - out.dot(ahead))).normalize_or(ahead);
            // As far as the skin is this way.
            let mut far = depth;
            for _ in 0..8 {
                match trunk.depth(p + out * far) {
                    Some((more, _)) if more > TOUCH && far < MOST => far += more,
                    _ => break,
                }
            }
            depth = far;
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
