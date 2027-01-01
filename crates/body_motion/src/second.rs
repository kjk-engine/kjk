//! The left hand on the right hand's weapon.
//!
//! `Second` lets it take hold of the weapon while the clip has it there. On
//! a hilt the hand holds it the way it holds a hilt of its own. On a gun it
//! lies where `Support` has fitted it, or cups the shooting hand on a pistol.

use glam::{Affine3A, Quat, Vec3};

use crate::apart::slides;
use crate::arms::{lean_in, move_wrist, reach_out, turn_chest, within};
use crate::cup::Cup;
use crate::figure::Side;
use crate::finger::{Angles, PRESS};
use crate::grip::{Fist, Grasp, Kind, Lying, close, rests, touch};
use crate::hold::{BACK, BENT, OPEN, Slant, in_wrist};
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
/// How far past the end of a hilt it may be (metres).
const PAST_END: f32 = 0.15;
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
/// It lets go at once when its arm is this deep in the body (metres). The second
/// value is for a hand that the clip still has near the weapon, but farther off
/// than one that takes hold.
const THROUGH: (f32, f32) = (0.02, 0.035);
/// How long the body that the clip was made for has its left hand off a hilt
/// that is still near before this one lets go (seconds).
const DOUBT_S: f32 = 0.04;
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
/// How fast it goes round what it holds (seconds).
const ROUND_S: f32 = 0.05;
/// The most that the hand turns away from the clip to lie on a hilt
/// (degrees).
const TURNS: f32 = 60.0;
/// How far a hand on a hilt goes round it at most to each side so that its
/// wrist is bent less (radians), what that costs, and how many places it tries
/// on each side.
const ROUND: (f32, f32) = (1.2, 0.12);
const ROUNDS: usize = 12;
/// The room that the first hand takes on the grip, to each side of its
/// weapon node, with half of the second hand (metres).
const FIST: f32 = 0.088;
/// How much more room both hands take at most, where they would be in each
/// other (metres). With more room the left hand goes to the far end of a
/// double-bladed lightsaber's hilt and lets go of it.
const ROOM: f32 = 0.045;
/// How much of that goes past the end of a short hilt (metres).
const PAST_POMMEL: f32 = 0.015;
/// A hand is on the other side of the first one when it is this far from the
/// middle of it (metres).
const CROSSES: f32 = 0.05;
/// How much farther a hilt has to go on over the first hand for a second one
/// there. A blade comes out of its end (metres).
const EMITTER: f32 = 0.03;
/// A hilt that points this far the other way through the hand is taken anew.
const OTHER: f32 = 0.35;
/// The most that both hands move so that the second one reaches (metres),
/// and how fast (seconds).
const MEET: f32 = 0.04;
const MEET_S: f32 = 0.05;
/// How fast the chest turns for a hand that does not reach (seconds).
const LEANS_S: f32 = 0.05;
/// How fast they can meet (metres each second).
const MEETS: f32 = 1.2;
/// Sliding along the hilt must bring a hand that does not reach nearer by at
/// least this share of the way it slides.
const GAINS: f32 = 0.25;
/// How far from the fitted places a hand still goes to a gun (metres).
const PAST: f32 = 0.10;

/// Where the second hand is on a weapon: along it and, on a hilt, about it.
#[derive(Debug, Clone, Copy)]
struct Place {
    along: f32,
    about: f32,
    /// The hand holds the hilt the other way round.
    other_way: bool,
    /// How far the hilt lies slanted in it (radians).
    slant: f32,
}

/// How deep a finger may stay in the weapon before the palm gives way
/// (metres).
const DEEP: f32 = 0.002;

/// A hand whose palm is this near to the middle of a hilt goes round it when it
/// takes it anew (metres).
const BESIDE: f32 = 0.08;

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
    /// The hand takes the weapon in another way than before. This is where it
    /// was on the weapon, in that one's space. It goes round the weapon from
    /// there, and its fingers open on the way.
    anew: Option<Joint>,
    /// How far round a hilt it still has to go (radians).
    round: Option<f32>,
}

/// The second hand on a weapon, from pose to pose.
#[derive(Debug, Clone, Default)]
pub struct Second {
    begun: bool,
    holding: bool,
    /// How far the clip has it off the weapon (metres), and for how long it has
    /// been too far (seconds).
    far: f32,
    off: f32,
    /// The arm has gone into the body because of that.
    through: bool,
    /// How long `Near::both` has said that it is off (seconds).
    doubt: f32,
    /// Where the clip had the hand.
    hook: Option<Vec3>,
    /// `Near::both` of the last pose.
    both: Option<f32>,
    /// The clip has had the hand below the first one since it took hold, and has
    /// then led it past that one to the blade.
    below: bool,
    over: bool,
    way: Option<Way>,
    /// What is left of its way (in the model's space).
    ahead: Vec3,
    /// The hand of the last pose in the chest's space, and the turns of its
    /// fingers.
    last: Option<(Joint, Vec<[Quat; 2]>)>,
    /// The same hand in the weapon's space.
    on: Option<Joint>,
    /// The clip's hand of the last pose in the chest's space.
    clip: Option<Joint>,
    /// How far both hands have come together.
    met: Vec3,
    /// How far the chest has turned, in its own space, and where it was
    /// before that.
    leans: Option<Quat>,
    chest: Option<Joint>,
    place: Option<Place>,
    /// How far it has slid along the hilt towards the first hand, because the
    /// arm does not reach its place (metres).
    slid: f32,
    /// How much farther than `FIST` the hands are apart, so that neither is in
    /// the other (metres).
    room: f32,
    angles: Vec<Angles>,
    /// How far the hand is turned away from the clip's to lie on a hilt.
    turned: Option<Quat>,
    /// How much farther out of the palm the hilt is so that no finger is in
    /// it.
    give: f32,
    /// How the fingers lie on it.
    lying: Lying,
    /// How far it is moved out of the weapon on its way.
    past: Past,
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

    /// What is left of the way that the hand is on, `None` where it follows the
    /// clip.
    pub fn ahead(&self) -> Option<Vec3> {
        (self.holding || self.way.is_some()).then_some(self.ahead)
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
        let (mut held, weapon) = match takes {
            Takes::Cup(cup) => {
                self.far = 0.0;
                (Cup::takes(arm, near, ahead, self.holding), &cup.field)
            }
            _ => {
                let hook = near.hook;
                let palm = near.hand.point(middle);
                let looks = near.hand.turn * arm.palm_middle.1;
                // A clip that was made for a longer hilt has it on the blade. It
                // means to hold the hilt.
                let hilt = (matches!(takes, Takes::Hilt(_)) && weapon.at(hook) < 2.0 * PAST_END)
                    .then(|| ends(weapon));
                let onto = |p: Vec3| match hilt {
                    Some([low, high]) => {
                        let past = (low - p.z).max(p.z - high).clamp(0.0, PAST_END);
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
                    // A very fast hand is past the hilt by then.
                    let far = far.min(off(ahead) + 0.02);
                    let between = [0.67, 0.33].into_iter().filter(|_| hilt.is_some());
                    between.map(|share| off(ahead * share)).fold(far, f32::min)
                };
                self.far = far;
                let [a, b, c] = [arm.upper, arm.fore, arm.hand].map(|j| pose.at(j));
                let straight = a.distance(c) / (a.distance(b) + b.distance(c)).max(1e-3);
                let short = SHORT * smooth(STRAIGHT.0, STRAIGHT.1, straight);
                let lets_go_at = NEAR.1 + short;
                let takes_at = if self.begun {
                    NEAR.0 + short
                } else {
                    lets_go_at + FIRST
                };
                // One that is about to go, and pulls its arm through a leg until
                // then, does not wait so long.
                let lets_go_at = if self.through && off(ahead) > GONE {
                    NEAR.0
                } else {
                    lets_go_at
                };
                self.off = if far < lets_go_at {
                    0.0
                } else {
                    self.off + step
                };
                let mut held = if self.holding {
                    far < lets_go_at || (far < GONE && self.off < OFF_S && !self.through)
                } else {
                    far < takes_at
                };
                let was = std::mem::replace(&mut self.both, near.both);
                if let (Takes::Hilt(_), Some(both)) = (takes, near.both) {
                    let soon = both + was.map_or(0.0, |was| both - was) * LEAD_S / step.max(1e-3);
                    held = if self.holding {
                        self.doubt = if both.max(soon) > BOTH.0 {
                            0.0
                        } else {
                            self.doubt + step
                        };
                        self.doubt == 0.0 || (self.doubt < DOUBT_S && far < lets_go_at)
                    } else {
                        self.doubt = 0.0;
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
            // The clip has turned the hand round on the hilt, or it has gone to
            // the other side of the first hand.
            let there = near.hand.then(own.hang);
            let axis = there.turn * Vec3::Z;
            let round = |p: Place| {
                (if p.other_way { axis.z } else { -axis.z }) > OTHER
                    || crosses(p.along, there.at.z)
                        && (p.along > 0.0 || ends(weapon)[1] >= FIST + EMITTER)
            };
            anew = held && self.holding && self.place.is_some_and(round);
        }
        if let Takes::Hilt(own) = takes {
            // The clip has led it past the first hand to the blade, where there
            // is nothing to hold.
            let along = near.hand.then(own.hang).at.z;
            if along < 0.0 || self.far > GONE {
                self.over = false;
            } else if self.below && along > CROSSES && ends(weapon)[1] < FIST + EMITTER {
                self.over = true;
            }
            held &= !self.over;
            self.below = held && (self.below || along < -CROSSES);
        }
        let changed = held != self.holding || anew;
        self.holding = held;
        if changed {
            self.turned = None;
            self.place = None;
            self.slid = 0.0;
            self.room = 0.0;
            self.lying = Lying::default();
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
                    let near = (near.hand, own, weapon);
                    self.roomy(physique, pose, near, step)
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
                        slant: 0.0,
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
                anew: self
                    .on
                    .filter(|on| anew && on.point(middle).truncate().length() < BESIDE),
                round: None,
            });
        }
        let first = !std::mem::replace(&mut self.begun, true);
        let mut left = 0.0;
        self.ahead = Vec3::ZERO;
        if let Some(way) = &mut self.way {
            way.time += step;
            left = smooth(way.long, 0.0, way.time);
            let from = Joint {
                at: match way.anew {
                    Some(was) => hangs.point(was.point(middle)),
                    None => hand.point(middle) + chest.turn * way.palm,
                },
                turn: hand.turn * way.turn,
            };
            let palm = if way.anew.is_some() {
                // It goes round the hilt, and not through it.
                let [to, from] = [goal.point(middle), from.at].map(|p| hangs.inverse().point(p));
                hangs.point(round(to, from, left, &mut way.round))
            } else {
                goal.point(middle).lerp(from.at, left)
            };
            self.ahead = goal.point(middle) - palm;
            goal.turn = goal.turn.slerp(from.turn, left).normalize();
            goal.at = palm - goal.turn * middle;
            if left > 0.0 && held {
                // On its way it stays out of the weapon.
                let near = hangs.inverse().then(goal);
                let out = touch(arm, weapon, near.inverse(), 0.0).max(0.0);
                goal.at -= goal.turn * arm.palm_middle.1 * out;
            }
        }
        self.chest = Some(chest);
        if !held && self.way.is_none() && self.met == Vec3::ZERO && self.leans.is_none() {
            self.last = Some((chest.inverse().then(hand), fingers));
            self.on = Some(hangs.inverse().then(hand));
            return;
        }

        // An arm that is too short brings its shoulder forward and turns the
        // chest. Then both hands meet.
        let leans = if held {
            lean_in(arm, pose, goal.at + self.met)
        } else {
            Quat::IDENTITY
        };
        let was = self.leans.unwrap_or(Quat::IDENTITY);
        let leans = was.slerp(leans, if first { 1.0 } else { eased(step, LEANS_S) });
        self.leans = (leans.angle_between(Quat::IDENTITY) > 2e-3).then_some(leans.normalize());
        if let Some(leans) = self.leans {
            let there = hangs.inverse().then(goal);
            turn_chest(physique, pose, main, leans);
            if held {
                hangs = pose.global[main.weapon];
                goal = hangs.then(there);
            }
        }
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
                let well: &[Angles] = match takes {
                    Takes::Hilt(own) => &own.angles,
                    _ => &[],
                };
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
                    well,
                    over: None,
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
                        &mut self.lying,
                    );
                }
                // The palm gives way where the fingers cannot.
                for _ in 0..if moved { times.max(2) } else { 0 } {
                    let hand = pose.global[arm.hand];
                    let more = fist(hand).deepest(&mut nodes, &self.angles) - DEEP;
                    let more = if more > 0.0 {
                        more
                    } else {
                        (0.5 * more).max(-BACK * step)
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
                    self.lying.wakes();
                    fist(pose.global[arm.hand]).follow_on(
                        &mut nodes,
                        &mut self.angles,
                        most,
                        Some(&mut self.lying),
                    );
                }
            }
            // They are open while the hand takes hold.
            let shut = |a: &Angles| [0, 1, 2].map(|i| a[i] + (OPEN[i] - a[i]) * left);
            fingers = physique.finger_turns(arm, &self.angles.iter().map(shut).collect::<Vec<_>>());
        }
        if let Some(way) = &self.way {
            // A hand that lets go opens on its way to the clip's.
            let share = if held || way.anew.is_some() {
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
        if held {
            if left > 0.0 {
                let gun = !matches!(takes, Takes::Hilt(_));
                self.past.settle(physique, pose, (weapon, gun));
            } else {
                out_of(physique, pose, weapon, HOLDS);
                if matches!(takes, Takes::Hilt(_)) && self::lost(physique, pose, weapon) {
                    self.past.settle(physique, pose, (weapon, false));
                } else {
                    self.past = Past::default();
                }
            }
        }
        let much = if self.off > 0.0 { THROUGH.0 } else { THROUGH.1 };
        self.through = held && self.far > NEAR.0 && {
            let trunk = physique.solid.posed(pose);
            (arm.reach.iter().filter(|r| r.along > 1.0))
                .filter_map(|r| trunk.depth(arm.side, Physique::spot(&pose.global, r.spot)))
                .any(|(deep, _)| deep > much)
        };
        self.last = Some((chest.inverse().then(pose.global[arm.hand]), fingers));
        self.on = Some(hangs.inverse().then(pose.global[arm.hand]));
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
        let kind = takes.fits().unwrap_or(Kind::Cup);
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
            well: &[],
            over: None,
        }
        .follow(&mut nodes, &mut self.angles, 1.0);
        self.lying = Lying::default();
        let fingers = physique.finger_turns(arm, &self.angles);
        close(arm, pose, &fingers, 1.0);
        pose.update();
        if let Takes::Cup(_) = takes {
            out_of(physique, pose, weapon, CUPS);
        }
        let chest = self.chest.unwrap_or(pose.global[arm.chest]);
        self.last = Some((chest.inverse().then(pose.global[arm.hand]), fingers));
        self.on = Some(hangs.inverse().then(pose.global[arm.hand]));
    }

    /// Where the hand is in the weapon's space when it holds the hilt, so far
    /// from the first hand that neither is in the other.
    fn roomy(
        &mut self,
        physique: &Physique,
        pose: &Pose,
        near: (Joint, &Grasp, &Field),
        step: f32,
    ) -> Joint {
        let anew = self.place.is_none();
        if anew {
            self.room = 0.0;
        }
        let there = self.reaches(physique, pose, near, step);
        let Some(place) = self.place else {
            return there;
        };
        let arm = &physique.arms[Side::Left.index()];
        let hangs = pose.global[physique.arms[Side::Right.index()].weapon];
        let goal = hangs.then(there);
        let mut trial = pose.clone();
        trial.turn(arm.hand, goal.turn);
        trial.update();
        move_wrist(arm, &mut trial, goal.at, None);
        close(
            arm,
            &mut trial,
            &physique.finger_turns(arm, &self.angles),
            1.0,
        );
        trial.update();
        let along = place.along.abs() - self.slid;
        let way = hangs.turn * Vec3::Z * place.along.signum();
        let least = (FIST - along).min(0.0);
        let needs = along + slides(physique, &trial, way, least..FIST + ROOM - along) - FIST;
        let needs = needs.clamp(0.0, ROOM);
        if anew {
            self.room = needs;
            self.place = None;
            self.turned = None;
            return self.reaches(physique, pose, near, step);
        }
        self.room += (needs - self.room) * eased(step, ROUND_S);
        there
    }

    /// Where the hand is in the weapon's space when it holds the hilt. If the
    /// arm is too short for its place there, the hand slides along the hilt
    /// towards the first hand.
    fn reaches(
        &mut self,
        physique: &Physique,
        pose: &Pose,
        near: (Joint, &Grasp, &Field),
        step: f32,
    ) -> Joint {
        let arm = &physique.arms[Side::Left.index()];
        let hangs = pose.global[physique.arms[Side::Right.index()].weapon];
        self.slid -= self.slid * eased(step, SLIDE_S);
        let mut there = self.lies(physique, pose, near, step);
        for _ in 0..4 {
            let goal = hangs.then(there).at;
            if within(arm, pose, goal) {
                break;
            }
            let mut trial = pose.clone();
            let miss = reach_out(arm, &mut trial, goal) - MEET;
            let along = self.place.map_or(0.0, |p| p.along);
            let room = along.abs() - self.slid - FIST - self.room;
            if miss < 5e-4 || room < 1e-3 {
                break;
            }
            let inwards = hangs.turn * Vec3::Z * -along.signum();
            let gain = inwards.dot((trial.at(arm.upper) - goal).normalize_or_zero());
            if gain <= 0.0 {
                break;
            }
            self.slid += (miss / gain.max(GAINS)).min(room);
            there = self.lies(physique, pose, near, 0.0);
        }
        there
    }

    /// Where the hand is in the weapon's space when it holds the hilt at its
    /// place, turned no farther from the clip's hand than a wrist goes.
    fn lies(
        &mut self,
        physique: &Physique,
        pose: &Pose,
        (near, own, weapon): (Joint, &Grasp, &Field),
        step: f32,
    ) -> Joint {
        let arm = &physique.arms[Side::Left.index()];
        let hangs = pose.global[physique.arms[Side::Right.index()].weapon];
        let hand = pose.global[arm.hand];
        let middle = arm.palm_middle.0;
        let bent = |hand: Joint| {
            let hand = hangs.then(hand);
            let fore = hand.at - pose.at(arm.fore);
            (hand.turn * arm.ahead).angle_between(fore)
        };
        let mut goal = hangs.then(self.on_hilt(physique, (near, own, weapon), &bent, step));
        let palm = goal.point(middle);
        let angle = hand.turn.angle_between(goal.turn);
        let part = (TURNS.to_radians() / angle.max(1e-4)).min(1.0);
        let turned = Quat::IDENTITY.slerp(hand.turn.inverse() * goal.turn, part);
        let turned = Quat::IDENTITY.slerp(turned, in_wrist(physique, Side::Left, pose, turned));
        let turned = match self.turned {
            Some(was) => {
                let most = TURN * step / was.angle_between(turned).max(1e-4);
                was.slerp(turned, most.min(1.0))
            }
            None => turned,
        };
        self.turned = Some(turned);
        goal.turn = (hand.turn * turned).normalize();
        // A hand that does not turn all the way still has its palm there.
        goal.at = palm - goal.turn * middle;
        // Its edge does not go into the hilt.
        let near = hangs.inverse().then(goal);
        let out = rests(arm, weapon, (near.inverse(), own.hang), 0.0) + own.swell + self.give;
        goal.at -= goal.turn * arm.palm_middle.1 * out.max(0.0);
        hangs.inverse().then(goal)
    }

    fn slide(&self, along: f32, step: f32) -> f32 {
        self.place.map_or(along, |was| {
            was.along + (along - was.along) * eased(step, SLIDE_S)
        })
    }

    /// Where the hand is in the weapon's space when it holds the hilt.
    /// `near` is where the clip has it, and `bent` how far the wrist of a hand
    /// is bent there.
    fn on_hilt(
        &mut self,
        physique: &Physique,
        (near, own, weapon): (Joint, &Grasp, &Field),
        bent: &dyn Fn(Joint) -> f32,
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
        // The side that the clip has it on. Where the hilt is too short for it
        // there it would be on the blade, so it goes to the other side.
        let mut along = there.at.z;
        if let Some(was) = self.place
            && was.along * along < 0.0
        {
            along = was.along.signum() * FIST;
        }
        let fist = FIST + self.room;
        if along >= 0.0 && ends[1] < fist + EMITTER {
            along = -fist;
        } else if along.abs() < fist {
            along = fist.copysign(along);
        }
        // The little finger may lie past the pommel.
        let low = ends[0].min(-0.04) - self.room.min(PAST_POMMEL);
        let along = along.clamp(low, ends[1].max(0.0));
        // The hand goes round the hilt and lies slanted on it until its wrist is
        // not bent too far.
        let arm = &physique.arms[own.side.index()];
        let slants = Slant::of(arm, hilt.turn);
        let slanted = |slant: f32| {
            let hilt = slants.hilt(hilt, slant);
            Joint {
                at: hilt.at + own.keeps(hilt.turn),
                ..hilt
            }
        };
        // A hilt can lie beside the weapon's origin. The hand goes round it.
        let beside = own.held.with_z(0.0);
        let on = |along: f32, about: f32, slant: f32| {
            let turn = Quat::from_rotation_z(about) * flip;
            Joint {
                at: Vec3::Z * along + beside - turn * beside,
                turn,
            }
            .then(slanted(slant).inverse())
        };
        let hangs = |about: f32, slant: f32| on(along, about, slant);
        let mut best = (f32::MAX, 0.0, 0.0);
        for i in 0..=2 * ROUNDS {
            let round = ROUND.0 * (i as f32 / ROUNDS as f32 - 1.0);
            for slant in Slant::all() {
                let past = (bent(hangs(about + round, slant)) - BENT).max(0.0);
                let costs = past * past + ROUND.1 * round * round + Slant::costs(slant);
                if costs < best.0 {
                    best = (costs, round, slant);
                }
            }
        }
        let (_, round, slant) = best;
        let slant = self.place.map_or(slant, |was| {
            was.slant + (slant - was.slant) * eased(step, ROUND_S)
        });
        let about = about + round;
        let about = match self.place {
            None => about,
            Some(was) => {
                let turned = (about - was.about + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                was.about + turned * eased(step, ROUND_S)
            }
        };
        let along = self.slide(along, step);
        self.place = Some(Place {
            along,
            about,
            other_way,
            slant,
        });
        let along = along - along.signum() * self.slid.min((along.abs() - fist).max(0.0));
        // The hilt is not equally thick everywhere.
        let hang = on(along, about, slant).inverse();
        let out = rests(arm, weapon, (hang, hilt), 0.0) + own.swell + self.give;
        Joint {
            at: hang.at + arm.palm_middle.1 * out,
            ..hang
        }
        .inverse()
    }
}

/// A place on the way round the middle of a hilt from `from` (1) to `to` (0).
/// `turn` is how far it goes round. The hand does not change over to the other
/// way round while it goes.
fn round(to: Vec3, from: Vec3, left: f32, turn: &mut Option<f32>) -> Vec3 {
    use std::f32::consts::{PI, TAU};
    let [to, from] = [to, from].map(|p| (p.y.atan2(p.x), p.truncate().length(), p.z));
    let was = turn.unwrap_or(0.0);
    let now = was + (from.0 - to.0 - was + PI).rem_euclid(TAU) - PI;
    *turn = Some(now);
    let (sin, cos) = (to.0 + now * left).sin_cos();
    let far = to.1 + (from.1 - to.1) * left;
    Vec3::new(cos * far, sin * far, to.2 + (from.2 - to.2) * left)
}

/// Whether a hand that was at `was` on a hilt has gone to the other side of the
/// first hand.
fn crosses(was: f32, now: f32) -> bool {
    was * now < 0.0 && now.abs() > CROSSES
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
pub(crate) fn out_of(physique: &Physique, pose: &mut Pose, weapon: &Field, way: Out) {
    let Some(skin) = beside(physique, pose, weapon, way) else {
        return;
    };
    let arm = &physique.arms[Side::Left.index()];
    let hangs = pose.global[physique.arms[Side::Right.index()].weapon];
    // The way out with the least of the hand left in the weapon.
    let mut by = Vec3::ZERO;
    let mut best = (f32::MIN, by);
    for _ in 0..OUT {
        let Some((far, p)) = (skin.iter())
            .map(|&p| (weapon.at(p + by), p + by))
            .min_by(|a, b| a.0.total_cmp(&b.0))
        else {
            break;
        };
        if far > best.0 {
            best = (far, by);
        }
        if far > -way.deep {
            break;
        }
        by = (by + weapon.slope(p) * (-far - way.left)).clamp_length_max(way.most);
    }
    if best.1 != Vec3::ZERO {
        let wrist = pose.at(arm.hand) + hangs.turn * best.1;
        move_wrist(arm, pose, wrist, None);
    }
}

/// Whether the back of the left hand or its wrist is in the weapon that the
/// hand holds.
fn lost(physique: &Physique, pose: &Pose, weapon: &Field) -> bool {
    let arm = &physique.arms[Side::Left.index()];
    let back = pose.global[physique.arms[Side::Right.index()].weapon].inverse();
    let nodes: Vec<Affine3A> = pose.global.iter().map(|j| j.affine()).collect();
    (arm.heel.iter()).any(|&i| weapon.at(back.point(physique.figure.place(&nodes, i))) < -LOST)
}

/// The skin of the left hand that can get into the right hand's weapon, in
/// that one's space. `None` where the hand is far from it.
fn beside(physique: &Physique, pose: &mut Pose, weapon: &Field, way: Out) -> Option<Vec<Vec3>> {
    let arm = &physique.arms[Side::Left.index()];
    let back = pose.global[physique.arms[Side::Right.index()].weapon].inverse();
    if weapon.at(back.point(pose.global[arm.hand].point(arm.palm_middle.0))) > SPAN {
        return None;
    }
    // The last joints of the fingers follow the others.
    if let Some(drive) = &physique.drive {
        drive.drive(pose);
    }
    let nodes: Vec<Affine3A> = pose.global.iter().map(|j| j.affine()).collect();
    // A hand that is on its way may be at the weapon with any part of it.
    let rest: [&[usize]; 2] = if way.fingers {
        [&arm.heel, &[]]
    } else {
        [&arm.heel_all, &arm.back_all]
    };
    let skin = (arm.palm.iter().chain(rest[0]).chain(rest[1]).copied()).chain(
        (arm.fingers.iter())
            .flat_map(|f| &f.skin)
            .filter(|t| way.fingers || t.part == 0)
            .map(|t| t.point),
    );
    Some(
        skin.map(|i| back.point(physique.figure.place(&nodes, i)))
            .filter(|&p| weapon.at(p) < way.most + way.deep)
            .collect(),
    )
}

/// The left hand on its way past the right hand's weapon.
///
/// A weapon that lies across the hand or its wrist has skin on both sides of
/// it, so the nearest way out of it is another one for each point. All of them
/// go the same way here, and the hand keeps to that way while it passes.
#[derive(Debug, Clone, Default)]
pub(crate) struct Past {
    /// How far the hand is moved, in the weapon's space.
    by: Vec3,
}

impl Past {
    pub(crate) fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (weapon, gun): (&Field, bool),
    ) {
        let arm = &physique.arms[Side::Left.index()];
        let hangs = pose.global[physique.arms[Side::Right.index()].weapon];
        let was = std::mem::take(&mut self.by);
        // The forearm turns while the hand goes, so its skin has to be looked
        // at again.
        for _ in 0..TIMES {
            let more = Self::way(physique, pose, (weapon, gun), was - self.by);
            if more == Vec3::ZERO {
                break;
            }
            self.by += more;
            let wrist = pose.at(arm.hand) + hangs.turn * more;
            move_wrist(arm, pose, wrist, None);
        }
    }

    /// How far the hand has to go. `was` is where it would be as in the last
    /// pose.
    fn way(physique: &Physique, pose: &mut Pose, (weapon, gun): (&Field, bool), was: Vec3) -> Vec3 {
        let Some(skin) = beside(physique, pose, weapon, MOVES) else {
            return Vec3::ZERO;
        };
        let into = |by: Vec3| {
            -skin
                .iter()
                .fold(f32::MAX, |far, &p| far.min(weapon.at(p + by)))
        };
        let deep = into(Vec3::ZERO);
        if deep < MOVES.deep {
            return Vec3::ZERO;
        }
        let along = if gun { Vec3::Y } else { Vec3::Z };
        let side = along.any_orthonormal_vector();
        let mut best = (f32::MAX, Vec3::ZERO);
        // Where no way leads out of it, the one with the least left in it.
        let mut least = (deep, Vec3::ZERO);
        for i in 0..WAYS {
            let turn = std::f32::consts::TAU * i as f32 / WAYS as f32;
            let way = Quat::from_axis_angle(along, turn) * side;
            let mut t = 0.0;
            // No point is out before the hand has gone as far as the deepest
            // one has to go.
            while t <= MOVES.most && t < best.0 {
                let deep = into(way * t);
                if deep < least.0 {
                    least = (deep, way * t);
                }
                if deep <= MOVES.left {
                    let cost = t + KEEPS * (way * t).distance(was);
                    if cost < best.0 {
                        best = (cost, way * t);
                    }
                    break;
                }
                t += (deep - MOVES.left).max(0.0005);
            }
        }
        if best.0 < f32::MAX { best.1 } else { least.1 }
    }
}

/// The heel, the back or the wrist of a hand that holds the weapon is this deep
/// in it when the hand is lost there (metres).
const LOST: f32 = 0.005;
/// How often it looks at the skin again.
const TIMES: usize = 3;
/// How many ways round the weapon it looks at.
const WAYS: usize = 16;
/// What it costs to leave the way of the last pose, as a share of the distance
/// from it.
const KEEPS: f32 = 0.7;

/// A hand with its palm this far from a weapon has no finger in it (metres).
const SPAN: f32 = 0.20;
/// How often it looks for a way out.
const OUT: usize = 12;

/// How a left hand gets out of a weapon: how deep it may be in it, how deep it
/// is afterwards, and how far it moves for that at most (metres).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Out {
    deep: f32,
    left: f32,
    most: f32,
    /// Its fingers do not get out of the way by themselves.
    fingers: bool,
}

/// A hand beside the weapon, or on its way to it.
pub(crate) const MOVES: Out = Out {
    deep: 2.0 * PRESS,
    left: PRESS,
    most: 0.10,
    fingers: false,
};
/// A hand that holds the weapon.
const HOLDS: Out = Out {
    deep: 0.0026,
    left: 0.002,
    most: 0.006,
    fingers: true,
};
/// A hand that turns away from the place where it was fitted round the other
/// one. That one has not quite the shape that it was fitted to.
const CUPS: Out = Out {
    deep: -0.001,
    left: -0.001,
    most: 0.006,
    fingers: true,
};
/// How far the palm gives way for a finger that has no room (metres). The hand
/// that carries the weapon gives way less.
const GIVES: f32 = 0.012;
/// How fast its fingers move (radians each second).
const SPEED: f32 = 20.0;
