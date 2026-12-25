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
use crate::hold::{DEEP, GIVE, in_wrist};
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

/// How near the clip's hand comes to the weapon when it takes hold, and how
/// far off it is when it lets go (metres).
const NEAR: (f32, f32) = (0.045, 0.065);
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
/// How far the fingers of a hand that takes hold anew are bent.
const OPEN: Angles = [0.25, 0.35, 0.0];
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

/// The hand on its way from one hold to another, or to where the clip has it.
#[derive(Debug, Clone)]
struct Way {
    /// How long it has been on its way, and how long it needs (seconds).
    time: f32,
    long: f32,
    /// How far it was off when it set out: its palm in the chest's space, and
    /// its turn under the hand.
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
    way: Option<Way>,
    /// The hand of the last pose in the chest's space, and the turns of its
    /// fingers.
    last: Option<(Joint, Vec<[Quat; 2]>)>,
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
                let far = weapon.at(near.hook);
                let far = if self.holding {
                    far
                } else {
                    far.min(weapon.at(near.hook + ahead) + 0.02)
                };
                self.off = if far < NEAR.1 { 0.0 } else { self.off + step };
                let mut held = if self.holding {
                    far < NEAR.1 || (far < GONE && self.off < OFF_S)
                } else {
                    far < NEAR.0
                };
                if let Takes::Gun(support) = takes {
                    let [from, to] = support.range();
                    held &= (from - near.hook.y).max(near.hook.y - to) < PAST;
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
                Takes::Hilt(own) => self.on_hilt(physique, (near.hand, own, weapon), step),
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
                    self.angles = angles;
                    hand
                }
            };
            goal = hangs.then(there);
            if matches!(takes, Takes::Hilt(_)) {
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
            }
        }
        // It sets out from where it was.
        if changed
            && self.begun
            && let Some((was, turns)) = &self.last
        {
            let was = chest.then(*was);
            let turn = (goal.turn.inverse() * was.turn).normalize();
            let angle = turn.angle_between(Quat::IDENTITY);
            self.way = Some(Way {
                time: 0.0,
                long: if held && matches!(takes, Takes::Cup(_)) {
                    CUP_S
                } else {
                    TAKE_S
                        .max(1.5 * angle / TURN)
                        .max(1.5 * was.point(middle).distance(goal.point(middle)) / GOES)
                },
                palm: chest.turn.inverse() * (was.point(middle) - goal.point(middle)),
                turn,
                fingers: turns.clone(),
                anew,
            });
        }
        let first = !std::mem::replace(&mut self.begun, true);
        let mut left = 0.0;
        if let Some(way) = &mut self.way {
            way.time += step;
            left = smooth(way.long, 0.0, way.time);
            let palm = goal.point(middle) + chest.turn * way.palm * left;
            goal.turn = (goal.turn * Quat::IDENTITY.slerp(way.turn, left)).normalize();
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
        self.met += (meet - self.met) * eased(step, MEET_S);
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
            if let Takes::Hilt(own) = takes {
                // The fingers close from where the hand has come to.
                let hand = pose.global[arm.hand];
                let mut nodes: Vec<Affine3A> = pose.global.iter().map(|j| j.affine()).collect();
                let fist = Fist {
                    physique,
                    arm,
                    hand,
                    back: hangs.inverse(),
                    weapon,
                    guard: None,
                    kind: Kind::Hilt,
                };
                if self.angles.is_empty() {
                    self.angles = own.angles.clone();
                }
                // A hand that starts here has had the time to close.
                let most = if first { 1.0 } else { SPEED * step.max(1e-3) };
                let mut moved = false;
                for _ in 0..if first { 4 } else { 1 } {
                    moved |= fist.track(&mut nodes, &mut self.angles, most, &mut self.rest);
                }
                let more = if moved {
                    fist.deepest(&mut nodes, &self.angles) - DEEP
                } else {
                    0.0
                };
                let was = self.give;
                let more = if more > 0.0 {
                    more
                } else {
                    0.1 * eased(step, SLIDE_S) * more
                };
                self.give = (was + more).clamp(0.0, GIVE);
                if self.give > was {
                    let out = pose.global[arm.hand].turn * arm.palm_middle.1 * (self.give - was);
                    move_wrist(arm, pose, pose.at(arm.hand) - out, None);
                }
            }
            // They are open while the hand takes hold.
            let shut = |a: &Angles| [0, 1, 2].map(|i| a[i] + (OPEN[i] - a[i]) * left);
            fingers = physique.finger_turns(arm, &self.angles.iter().map(shut).collect::<Vec<_>>());
        }
        if let Some(way) = &self.way {
            let share = if way.anew {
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
    /// the hilt. Its palm comes out of the hilt and the fingers close from
    /// there.
    pub(crate) fn behind(&mut self, physique: &Physique, pose: &mut Pose, weapon: &Field) {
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
            kind: Kind::Hilt,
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
        let ends = [-1.0f32, 1.0].map(|way| {
            let on = (1..80)
                .take_while(|i| weapon.at(Vec3::Z * way * *i as f32 * 0.005) < 0.004)
                .count();
            way * (on as f32 * 0.005 - 0.03).max(0.0)
        });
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
    let mut by = Vec3::ZERO;
    for _ in 0..8 {
        let Some((far, p)) = (skin.iter())
            .map(|&p| (weapon.at(p + by), p + by))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|deepest| deepest.0 < -2.0 * PRESS)
        else {
            break;
        };
        by += weapon.slope(p) * (-far - PRESS);
    }
    if by != Vec3::ZERO {
        let wrist = pose.at(arm.hand) + hangs.turn * by.clamp_length_max(0.03);
        move_wrist(arm, pose, wrist, None);
    }
}

/// A hand with its palm this far from a weapon has no finger in it (metres).
const SPAN: f32 = 0.20;
/// How fast its fingers move (radians each second).
const SPEED: f32 = 20.0;
