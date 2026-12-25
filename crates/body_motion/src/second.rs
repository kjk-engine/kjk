//! The left hand on the right hand's weapon.
//!
//! `Second` lets it take hold of the weapon while the clip has it there. On
//! a hilt the hand holds it the way it holds a hilt of its own. On a gun it
//! lies where `Support` has fitted it, or cups the shooting hand on a pistol.

use glam::{Affine3A, Quat, Vec3};

use crate::arms::{move_wrist, reach_out};
use crate::cup::Cup;
use crate::figure::Side;
use crate::finger::{Angles, PRESS};
use crate::grip::{Fist, Grasp, Kind, close, touch};
use crate::hold::{OPEN, in_wrist};
use crate::near::Field;
use crate::original::Near;
use crate::physique::Physique;
use crate::pose::{Joint, Pose, eased, smooth};
use crate::support::Support;

/// How the left hand takes the right hand's weapon.
#[derive(Debug, Clone, Copy)]
pub enum Takes<'a> {
    /// Like a hilt of its own, which it holds as in this grasp.
    Hilt(&'a Grasp),
    /// Under the front of a gun.
    Gun(&'a Support),
    /// Round the fist holding a pistol.
    Cup(&'a Cup),
}

impl Takes<'_> {
    /// How the fingers close round it from pose to pose. A hand round the
    /// other one stays as it was fitted.
    fn fits(self) -> Option<Kind> {
        match self {
            Takes::Hilt(_) => Some(Kind::Hilt),
            Takes::Gun(_) => Some(Kind::Support),
            Takes::Cup(_) => None,
        }
    }
}

/// How near the clip's hand comes to the weapon when it takes hold, and how
/// far off it is when it lets go (metres).
const NEAR: (f32, f32) = (0.045, 0.065);
/// In the first pose of all nothing is known of the way there, so the hand
/// may be this much farther off (metres).
const FIRST: f32 = 0.03;
/// How much the body that a pose was made for holds the hilt with both hands
/// when this one lets go, and when it takes hold.
const BOTH: (f32, f32) = (0.2, 0.4);
/// A hand that lies on the weapon with its palm is this much nearer to it than
/// one that holds it (metres). Its palm looks at the weapon: the least cosine.
const LIES: f32 = -0.01;
const LOOKS: f32 = 0.3;
/// How far past the end of a staff's hilt it may be (metres).
const STAFF: f32 = 0.15;
/// How much farther off it may be at the end of a straight arm that is too
/// short (metres), and from which share of its length an arm counts as
/// straight (none and all of it).
const SHORT: f32 = 0.05;
const STRAIGHT: (f32, f32) = (0.97, 0.995);
/// A hand that is off the weapon this far (metres) lets go at once. One that is
/// nearer lets go when it has been off for this long (seconds), because a fast
/// swing takes the clip's hand off for a moment.
const GONE: f32 = 0.13;
const OFF_S: f32 = 0.07;
/// How early a hand that will be at the weapon sets out (seconds).
const LEAD_S: f32 = 0.05;
/// How long the hand needs to take hold or to let go at least (seconds), and
/// how fast it turns (radians each second).
const TAKE_S: f32 = 0.12;
/// The pistol hand arrives in the time it looked ahead (seconds).
const CUP_S: f32 = 0.095;
const TURN: f32 = 10.0;
/// How fast it goes there (metres each second).
const GOES: f32 = 3.0;
/// How fast it slides on what it holds (seconds).
const SLIDE_S: f32 = 0.10;
/// The most that the hand turns away from the clip to lie on a hilt
/// (degrees).
const TURNS: f32 = 60.0;
/// The room that the first hand takes on the grip, to each side of its
/// weapon node, with half of the second hand (metres).
const FIST: f32 = 0.088;
/// A hilt that points this far the other way through the hand is taken anew.
const OTHER: f32 = 0.35;
/// The most that both hands move so that the second one reaches (metres),
/// and how fast (seconds).
const MEET: f32 = 0.04;
const MEET_S: f32 = 0.05;
/// How fast they can meet (metres each second).
const MEETS: f32 = 1.2;
/// How far from the fitted places a hand still goes to a gun (metres).
const PAST: f32 = 0.10;

/// Where the second hand is on a weapon: along it and, on a hilt, about it.
#[derive(Debug, Clone, Copy)]
struct Place {
    along: f32,
    about: f32,
    /// The hand holds the hilt the other way round.
    other_way: bool,
}

/// How deep a finger may stay in the weapon before the palm gives way
/// (metres).
const DEEP: f32 = 0.002;

/// The hand on its way from one hold to another, or to where the clip has it.
#[derive(Debug, Clone)]
struct Way {
    /// How long it has been on its way, and how long it needs (seconds).
    time: f32,
    long: f32,
    /// How far it was off the clip's hand before it set out: its palm in the
    /// chest's space, and its turn under the hand. It goes along with the
    /// clip's hand, which is often on its way to the weapon too.
    palm: Vec3,
    turn: Quat,
    fingers: Vec<[Quat; 2]>,
    /// The fingers open on the way.
    anew: bool,
}

/// The second hand on a weapon, from pose to pose.
#[derive(Debug, Clone, Default)]
pub struct Second {
    begun: bool,
    holding: bool,
    /// How long the clip has had it off the weapon (seconds).
    off: f32,
    /// Where the clip had the hand.
    hook: Option<Vec3>,
    /// `Near::both` of the last pose.
    both: Option<f32>,
    way: Option<Way>,
    /// The hand of the last pose in the chest's space, and the turns of its
    /// fingers.
    last: Option<(Joint, Vec<[Quat; 2]>)>,
    /// The clip's hand of the last pose in the chest's space.
    clip: Option<Joint>,
    /// How far both hands have come together.
    met: Vec3,
    place: Option<Place>,
    angles: Vec<Angles>,
    /// How far the hand is turned away from the clip's to lie on a hilt.
    turned: Option<Quat>,
    /// How much farther out of the palm the hilt is so that no finger is in
    /// it.
    give: f32,
    /// Where the hilt was when the fingers came to rest on it.
    rest: Option<Joint>,
}

impl Second {
    /// Whether the hand holds the weapon.
    pub fn holding(&self) -> bool {
        self.holding
    }

    /// Whether the hand holds the weapon and is not on its way to it.
    pub fn firm(&self) -> bool {
        self.holding && self.way.is_none()
    }

    /// The time that the hand has been off the weapon starts anew.
    pub(crate) fn waits(&mut self) {
        self.off = 0.0;
    }

    pub fn let_go(&mut self) {
        *self = Second::default();
    }

    /// Puts the second hand on `weapon`, which hangs from the other hand,
    /// while the clip has it there. `near` is where the clip has it.
    pub fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (takes, weapon, near): (Takes, &Field, Near),
        step: f32,
    ) {
        let arm = &physique.arms[Side::Left.index()];
        let main = &physique.arms[Side::Right.index()];
        let mut hangs = pose.global[main.weapon];
        let hand = pose.global[arm.hand];
        let own = || arm.fingers.iter().map(|f| f.joints);
        let middle = arm.palm_middle.0;
        // The hand goes along with the body.
        let chest = pose.global[arm.chest];

        // A hand that comes fast sets out early.
        let ahead = self.hook.map_or(Vec3::ZERO, |was| {
            (near.hook - was) * (LEAD_S / step.max(1e-3))
        });
        self.hook = Some(near.hook);
        let (held, weapon) = match takes {
            Takes::Cup(cup) => (Cup::takes(arm, near, ahead, self.holding), &cup.field),
            _ => {
                let hook = near.hook;
                let palm = near.hand.point(middle);
                let looks = near.hand.turn * arm.palm_middle.1;
                // KOTOR's clips have it on the blade of a staff whose hilt is
                // too short for them. It means to hold the hilt.
                let staff = (matches!(takes, Takes::Hilt(_)) && weapon.at(hook) < 2.0 * STAFF)
                    .then(|| ends(weapon))
                    .filter(|ends| -ends[0] > FIST && ends[1] > FIST);
                let onto = |p: Vec3| match staff {
                    Some([low, high]) => {
                        let past = (low - p.z).max(p.z - high).clamp(0.0, STAFF);
                        p - Vec3::Z * p.z.signum() * past
                    }
                    None => p,
                };
                let off = |by: Vec3| {
                    let [hook, palm] = [hook, palm].map(|p| onto(p + by));
                    let lies = weapon.slope(palm).dot(looks) < -LOOKS;
                    let palm = if lies {
                        weapon.at(palm).max(0.0) + LIES
                    } else {
                        f32::INFINITY
                    };
                    weapon.at(hook).min(palm)
                };
                let far = off(Vec3::ZERO);
                let far = if self.holding {
                    far
                } else {
                    far.min(off(ahead) + 0.02)
                };
                let [a, b, c] = [arm.upper, arm.fore, arm.hand].map(|j| pose.at(j));
                let straight = a.distance(c) / (a.distance(b) + b.distance(c)).max(1e-3);
                let short = SHORT * smooth(STRAIGHT.0, STRAIGHT.1, straight);
                let lets_go_at = NEAR.1 + short;
                let takes_at = if self.begun {
                    NEAR.0 + short
                } else {
                    lets_go_at + FIRST
                };
                self.off = if far < lets_go_at {
                    0.0
                } else {
                    self.off + step
                };
                let mut held = if self.holding {
                    far < lets_go_at || (far < GONE && self.off < OFF_S)
                } else {
                    far < takes_at
                };
                let was = std::mem::replace(&mut self.both, near.both);
                if let (Takes::Hilt(_), Some(both)) = (takes, near.both) {
                    let soon = both + was.map_or(0.0, |was| both - was) * LEAD_S / step.max(1e-3);
                    held = if self.holding {
                        both.max(soon) > BOTH.0
                    } else {
                        both.max(soon) > BOTH.1
                    };
                }
                if let Takes::Gun(support) = takes {
                    let [from, to] = support.range();
                    held &= (from - hook.y).max(hook.y - to) < PAST;
                }
                (held, weapon)
            }
        };
        let mut anew = false;
        if let Takes::Hilt(own) = takes {
            // The clip has turned the hand round on the hilt.
            let axis = near.hand.turn * own.hang.turn * Vec3::Z;
            let round = |p: Place| (if p.other_way { axis.z } else { -axis.z }) > OTHER;
            anew = held && self.holding && self.place.is_some_and(round);
        }
        let changed = held != self.holding || anew;
        self.holding = held;
        if changed {
            self.turned = None;
            self.place = None;
            self.rest = None;
            self.angles.clear();
        }
        // Where the hand goes, and its fingers there.
        let mut goal = hand;
        let mut fingers: Vec<[Quat; 2]> = own().map(|f| f.map(|j| pose.local[j].turn)).collect();
        if held {
            let there = match takes {
                Takes::Hilt(own) => {
                    if self.angles.is_empty() {
                        self.angles.clone_from(&own.angles);
                    }
                    self.on_hilt(physique, (near.hand, own, weapon), step)
                }
                Takes::Cup(cup) => {
                    self.angles.clone_from(&cup.angles);
                    cup.hand
                }
                Takes::Gun(support) => {
                    let (along, hand, angles) = support.at(self.slide(near.hook.y, step));
                    self.place = Some(Place {
                        along,
                        about: 0.0,
                        other_way: false,
                    });
                    if self.angles.is_empty() {
                        self.angles = angles;
                    }
                    let out = hand.turn * arm.palm_middle.1 * self.give;
                    Joint {
                        at: hand.at - out,
                        ..hand
                    }
                }
            };
            goal = hangs.then(there);
            if let Takes::Hilt(own) = takes {
                let palm = goal.point(middle);
                let angle = hand.turn.angle_between(goal.turn);
                let part = (TURNS.to_radians() / angle.max(1e-4)).min(1.0);
                let turned = Quat::IDENTITY.slerp(hand.turn.inverse() * goal.turn, part);
                let turned =
                    Quat::IDENTITY.slerp(turned, in_wrist(physique, Side::Left, pose, turned));
                let turned = match self.turned {
                    Some(was) => {
                        let most = TURN * step / was.angle_between(turned).max(1e-4);
                        was.slerp(turned, most.min(1.0))
                    }
                    None => turned,
                };
                self.turned = Some(turned);
                goal.turn = (hand.turn * turned).normalize();
                // A hand that does not turn all the way still has its palm
                // there.
                goal.at = palm - goal.turn * middle;
                // Its edge does not go into the hilt.
                let near = hangs.inverse().then(goal);
                let out = touch(arm, weapon, near.inverse(), 0.0) + own.swell + self.give;
                goal.at -= goal.turn * arm.palm_middle.1 * out.max(0.0);
            }
        }
        // It sets out from where it was.
        let clip = self.clip.replace(chest.inverse().then(hand));
        if changed
            && self.begun
            && let (Some((was, turns)), Some(clip)) = (&self.last, clip)
        {
            let [was, clip] = [*was, clip].map(|hand| chest.then(hand));
            let angle = was.turn.angle_between(goal.turn);
            self.way = Some(Way {
                time: 0.0,
                long: if held && matches!(takes, Takes::Cup(_)) {
                    CUP_S
                } else {
                    TAKE_S
                        .max(1.5 * angle / TURN)
                        .max(1.5 * was.point(middle).distance(goal.point(middle)) / GOES)
                },
                palm: chest.turn.inverse() * (was.point(middle) - clip.point(middle)),
                turn: (clip.turn.inverse() * was.turn).normalize(),
                fingers: turns.clone(),
                anew,
            });
        }
        let first = !std::mem::replace(&mut self.begun, true);
        let mut left = 0.0;
        if let Some(way) = &mut self.way {
            way.time += step;
            left = smooth(way.long, 0.0, way.time);
            let from = Joint {
                at: hand.point(middle) + chest.turn * way.palm,
                turn: hand.turn * way.turn,
            };
            let palm = goal.point(middle).lerp(from.at, left);
            goal.turn = goal.turn.slerp(from.turn, left).normalize();
            goal.at = palm - goal.turn * middle;
            if left > 0.0 && held {
                // On its way it stays out of the weapon.
                let near = hangs.inverse().then(goal);
                let out = touch(arm, weapon, near.inverse(), 0.0).max(0.0);
                goal.at -= goal.turn * arm.palm_middle.1 * out;
            }
        }
        if !held && self.way.is_none() && self.met == Vec3::ZERO {
            self.last = Some((chest.inverse().then(hand), fingers));
            return;
        }

        // An arm that is too short brings its shoulder forward. Then both
        // hands meet.
        let miss = reach_out(arm, pose, goal.at + self.met);
        let meet = if held {
            let way = (pose.at(arm.upper) - goal.at).normalize_or_zero();
            (self.met + way * miss).clamp_length_max(MEET)
        } else {
            Vec3::ZERO
        };
        let more = meet - self.met;
        // They meet as fast as they have to, and part slowly.
        let at_least = if meet.length() > self.met.length() {
            MEETS * step / more.length().max(1e-4)
        } else {
            0.0
        };
        self.met += more
            * if first {
                1.0
            } else {
                eased(step, MEET_S).max(at_least).min(1.0)
            };
        if self.met.length() < 5e-4 {
            self.met = Vec3::ZERO;
        } else {
            let wrist = pose.at(main.hand) + self.met;
            move_wrist(main, pose, wrist, None);
            hangs = pose.global[main.weapon];
            if held {
                goal.at += self.met;
            }
        }
        pose.turn(arm.hand, goal.turn);
        pose.update();
        move_wrist(arm, pose, goal.at, None);

        if held {
            if let Some(kind) = takes.fits() {
                // The fingers close from where the hand has come to.
                let mut nodes: Vec<Affine3A> = pose.global.iter().map(|j| j.affine()).collect();
                let fist = |hand: Joint| Fist {
                    physique,
                    arm,
                    hand,
                    back: hangs.inverse(),
                    weapon,
                    guard: None,
                    kind,
                };
                // A hand that starts here has had the time to close.
                let (times, most) = if first {
                    (4, 1.0)
                } else {
                    (1, SPEED * step.max(1e-3))
                };
                let mut moved = false;
                for _ in 0..times {
                    moved |= fist(pose.global[arm.hand]).track(
                        &mut nodes,
                        &mut self.angles,
                        most,
                        &mut self.rest,
                    );
                }
                // The palm gives way where the fingers cannot.
                for _ in 0..if moved { times.max(2) } else { 0 } {
                    let hand = pose.global[arm.hand];
                    let more = fist(hand).deepest(&mut nodes, &self.angles) - DEEP;
                    let more = if more > 0.0 {
                        more
                    } else {
                        0.1 * eased(step, SLIDE_S) * more
                    };
                    let was = self.give;
                    self.give = (was + more).clamp(0.0, GIVES);
                    let given = self.give - was;
                    if given <= 0.0 {
                        break;
                    }
                    let out = hand.turn * arm.palm_middle.1 * given;
                    move_wrist(arm, pose, hand.at - out, None);
                    if given < 5e-4 {
                        break;
                    }
                    self.rest = None;
                    fist(pose.global[arm.hand]).follow(&mut nodes, &mut self.angles, most);
                }
            }
            // They are open while the hand takes hold.
            let shut = |a: &Angles| [0, 1, 2].map(|i| a[i] + (OPEN[i] - a[i]) * left);
            fingers = physique.finger_turns(arm, &self.angles.iter().map(shut).collect::<Vec<_>>());
        }
        if let Some(way) = &self.way {
            // A hand that lets go opens on its way to the clip's.
            let share = if held || way.anew {
                smooth(0.5, 1.0, left)
            } else {
                left
            };
            for (now, was) in fingers.iter_mut().zip(&way.fingers) {
                *now = [0, 1].map(|i| now[i].slerp(was[i], share).normalize());
            }
            if left <= 0.0 {
                self.way = None;
            }
        }
        close(arm, pose, &fingers, 1.0);
        pose.update();
        if held && left > 0.0 {
            out_of(physique, pose, weapon);
        }
        self.last = Some((chest.inverse().then(pose.global[arm.hand]), fingers));
    }

    /// The arm was too slow, so the hand is not where `settle` has put it on
    /// the weapon. Its palm comes out of the weapon and the fingers close from
    /// there.
    pub(crate) fn behind(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (takes, weapon): (Takes, &Field),
    ) {
        let Some(kind) = takes.fits() else {
            return;
        };
        let arm = &physique.arms[Side::Left.index()];
        let hangs = pose.global[physique.arms[Side::Right.index()].weapon];
        let hand = pose.global[arm.hand];
        let out = touch(arm, weapon, hand.inverse().then(hangs), 0.0).max(0.0);
        if out > 0.0 {
            let wrist = hand.at - hand.turn * arm.palm_middle.1 * out;
            move_wrist(arm, pose, wrist, None);
        }
        let mut nodes: Vec<Affine3A> = pose.global.iter().map(|j| j.affine()).collect();
        Fist {
            physique,
            arm,
            hand: pose.global[arm.hand],
            back: hangs.inverse(),
            weapon,
            guard: None,
            kind,
        }
        .follow(&mut nodes, &mut self.angles, 1.0);
        self.rest = None;
        let fingers = physique.finger_turns(arm, &self.angles);
        close(arm, pose, &fingers, 1.0);
        pose.update();
        self.last = Some((
            pose.global[arm.chest].inverse().then(pose.global[arm.hand]),
            fingers,
        ));
    }

    fn slide(&self, along: f32, step: f32) -> f32 {
        self.place.map_or(along, |was| {
            was.along + (along - was.along) * eased(step, SLIDE_S)
        })
    }

    /// Where the hand is in the weapon's space when it holds the hilt.
    /// `near` is where the clip has it.
    fn on_hilt(
        &mut self,
        physique: &Physique,
        (near, own, weapon): (Joint, &Grasp, &Field),
        step: f32,
    ) -> Joint {
        let hilt = own.hang;
        // Where a hilt in this hand would be against the weapon's own.
        let there = near.then(hilt);
        let axis = there.turn * Vec3::Z;
        let other_way = self.place.map_or(axis.z < 0.0, |p| p.other_way);
        let flip = if other_way {
            Quat::from_rotation_x(std::f32::consts::PI)
        } else {
            Quat::IDENTITY
        };
        let turn = there.turn * flip.inverse();
        let about = 2.0 * turn.z.atan2(turn.w);
        // The hilt between its ends, off the first hand's place.
        let ends = ends(weapon);
        let mut along = there.at.z;
        if along.abs() < FIST {
            // The side that the clip has it on, unless the hilt ends there.
            let wanted = if along < 0.0 || ends[1] < FIST {
                -1.0
            } else {
                1.0
            };
            along = wanted * FIST;
        }
        let along = along.clamp(ends[0].min(-0.04), ends[1].max(0.0));
        let about = match self.place {
            None => about,
            Some(was) => {
                let turned = (about - was.about + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                was.about + turned * eased(step, SLIDE_S)
            }
        };
        let along = self.slide(along, step);
        self.place = Some(Place {
            along,
            about,
            other_way,
        });
        // The hilt is not equally thick everywhere.
        let hang = Joint {
            at: Vec3::Z * along,
            turn: Quat::from_rotation_z(about) * flip,
        }
        .then(hilt.inverse())
        .inverse();
        let arm = &physique.arms[own.side.index()];
        let out = touch(arm, weapon, hang, 0.0) + own.swell + self.give;
        Joint {
            at: hang.at + arm.palm_middle.1 * out,
            ..hang
        }
        .inverse()
    }
}

/// The lowest and the highest place on a hilt where the middle of a fist is
/// still on it, along its blade.
fn ends(weapon: &Field) -> [f32; 2] {
    [-1.0f32, 1.0].map(|way| {
        let on = (1..80)
            .take_while(|i| weapon.at(Vec3::Z * way * *i as f32 * 0.005) < 0.004)
            .count();
        way * (on as f32 * 0.005 - 0.03).max(0.0)
    })
}

/// Moves the left hand until neither its palm nor a finger is in the right
/// hand's weapon.
pub(crate) fn out_of(physique: &Physique, pose: &mut Pose, weapon: &Field) {
    let arm = &physique.arms[Side::Left.index()];
    let hangs = pose.global[physique.arms[Side::Right.index()].weapon];
    if weapon.at(hangs
        .inverse()
        .point(pose.global[arm.hand].point(arm.palm_middle.0)))
        > SPAN
    {
        return;
    }
    // The last joints of the fingers follow the others.
    if let Some(drive) = &physique.drive {
        drive.drive(pose);
    }
    let nodes: Vec<Affine3A> = pose.global.iter().map(|j| j.affine()).collect();
    let back = hangs.inverse();
    let skin: Vec<Vec3> = (arm.palm.iter().copied())
        .chain(
            arm.fingers
                .iter()
                .flat_map(|f| f.skin.iter().map(|t| t.point)),
        )
        .map(|i| back.point(physique.figure.place(&nodes, i)))
        .collect();
    // The way out with the least of the hand left in the weapon.
    let mut by = Vec3::ZERO;
    let mut best = (f32::MIN, by);
    for _ in 0..OUT.0 {
        let Some((far, p)) = (skin.iter())
            .map(|&p| (weapon.at(p + by), p + by))
            .min_by(|a, b| a.0.total_cmp(&b.0))
        else {
            break;
        };
        if far > best.0 {
            best = (far, by);
        }
        if far > -2.0 * PRESS {
            break;
        }
        by = (by + weapon.slope(p) * (-far - PRESS)).clamp_length_max(OUT.1);
    }
    if best.1 != Vec3::ZERO {
        let wrist = pose.at(arm.hand) + hangs.turn * best.1;
        move_wrist(arm, pose, wrist, None);
    }
}

/// A hand with its palm this far from a weapon has no finger in it (metres).
const SPAN: f32 = 0.20;
/// How often it looks for a way out, and how far that may be (metres).
const OUT: (usize, f32) = (12, 0.035);
/// How far the palm gives way for a finger that has no room (metres). The hand
/// that carries the weapon gives way less.
const GIVES: f32 = 0.012;
/// How fast its fingers move (radians each second).
const SPEED: f32 = 20.0;
