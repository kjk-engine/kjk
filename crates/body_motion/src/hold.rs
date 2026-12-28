//! A hand on the weapon that hangs from it, from pose to pose.
//!
//! The weapon stays where the clip has it, so a blade is where it hits and a
//! gun points where it shoots. An idle pistol that a clip spins farther than a
//! wrist can follow stays in the shooting hand (`pistol` in `Hold::settle`).
//! The hand comes to the weapon: the wrist turns towards
//! the way that the hand holds the weapon (`Grasp`) and moves until the palm
//! touches it. A clip may turn the weapon further in the hand than a wrist
//! goes. Then the fingers follow the weapon round.

use glam::{Affine3A, Quat, Vec3};

use crate::arms::move_wrist;
use crate::figure::Side;
use crate::finger::Angles;
use crate::grip::{Fist, Grasp, Kind, Lying, away, close, rests, touch};
use crate::near::Field;
use crate::physique::{Arm, Physique};
use crate::pose::{Joint, Pose, eased, smooth};

/// How fast a hand closes on a weapon that it is given, and how fast it lets
/// go (seconds).
const TAKE_S: f32 = 0.07;
/// The most that the wrist turns towards the weapon (radians): in KOTOR's
/// clips, which turn the hand with the weapon, and in Jedi Academy's, which
/// turn the hilt alone.
const TAKE: [f32; 2] = [0.95, 1.1];
/// A weapon turned this far in the hand is twirled in KOTOR's clips, and the
/// wrist takes no part (radians).
const TWIRL: (f32, f32) = (1.35, 1.75);
/// A hilt that is turned further than a right angle is held by its other end.
/// It must pass the right angle by this much before the hand changes (the
/// cosine).
const CHANGE: f32 = 0.26;
/// How fast the wrist turns towards the weapon (radians each second).
const WRIST_SPEED: f32 = 9.0;
/// How far a blade that hits may be from where it does, so that the arm moves
/// softly: its hilt (metres) and its way (radians, 5 cm at the tip).
const TETHER: (f32, f32) = (0.015, 0.02);
/// How deep a finger may stay in the weapon before the palm gives way, and
/// how far it gives way at most (metres).
const DEEP: f32 = 0.0023;
pub(crate) const GIVE: f32 = 0.007;
/// The same for a hand that is fitted to its weapon. It leaves room for the
/// small turns that a clip gives the weapon in the hand.
pub(crate) const FITS: f32 = 0.0014;
/// How far a wrist bends, and how far a forearm twists with the hand
/// (radians).
const WRIST: f32 = 1.1;
const WRUNG: f32 = 1.9;
/// A weapon that is this far from its place in the hand flies, and the hand
/// lets it go (metres).
const FLIES: (f32, f32) = (0.06, 0.14);
/// A weapon that has slid less than this through the hand takes the hand
/// along, and one that has moved less than the second in it has not moved
/// (metres).
const SLIDES: f32 = 0.02;
const STILL: f32 = 0.002;
/// A weapon that is turned less than this in the hand needs no other place
/// for the fingers (radians).
const SAME: f32 = 0.012;
/// The same for a hilt's spin about itself.
const SPUN: f32 = 0.1;
/// How fast the fingers move (radians each second), and how fast the hand
/// goes to another place on the weapon (seconds).
const SPEED: f32 = 20.0;
const EASE_S: f32 = 0.05;
/// How fast a weapon turns under the hand (radians each second) and how far it
/// is from how the hand holds it well (radians) when it turns over in the open
/// hand, and how fast the fingers open for that (seconds).
const OVER: ((f32, f32), (f32, f32)) = ((8.0, 14.0), (0.75, 1.05));
const LETS_S: f32 = 0.015;
/// A bent wrist brings the heel of the hand and the skin of the wrist to the
/// hilt. How deep it may be in them, how far the hand gives way for that at
/// most (metres), and how fast it does so and comes back (seconds).
const CREASE: (f32, f32) = (0.0015, 0.012);
const CREASE_S: (f32, f32) = (0.008, 0.03);
/// How deep the heel of the hand may still be in the weapon when the arm has
/// its place, and the most that the weapon moves out for that (metres).
const SPARE: (f32, f32) = (0.0022, 0.006);
/// How fast a palm that gave way comes back (metres each second).
pub(crate) const BACK: f32 = 0.02;

/// How much of `turned` the hand of `side` can turn under itself before its
/// wrist or its forearm goes further than they do (0 to 1). One that is there
/// already turns no further.
pub(crate) fn in_wrist(physique: &Physique, side: Side, pose: &Pose, turned: Quat) -> f32 {
    let arm = &physique.arms[side.index()];
    let hand = pose.global[arm.hand];
    let fore = (hand.at - pose.at(arm.fore)).normalize_or(Vec3::Z);
    let strain = |share: f32| {
        let turned = Quat::IDENTITY.slerp(turned, share);
        let bent = (hand.turn * turned * arm.ahead).angle_between(fore) / WRIST;
        let wrung = physique
            .drive
            .as_ref()
            .map_or(0.0, |d| d.wrung(side.index(), pose, turned) / WRUNG);
        bent.max(wrung)
    };
    let most = strain(0.0).max(1.0);
    if strain(1.0) <= most {
        return 1.0;
    }
    let (mut can, mut cannot) = (0.0, 1.0);
    for _ in 0..7 {
        let share = 0.5 * (can + cannot);
        if strain(share) <= most {
            can = share
        } else {
            cannot = share
        }
    }
    can
}

/// A wrist that a clip bends further than this turns back with its weapon
/// (radians), and the most that it turns.
pub(crate) const RELIEF: (f32, f32) = (1.25, 0.8);

/// Turns a hand and its weapon back towards the forearm when the wrist is bent
/// further than a real one. The weapon keeps its place. `from` is how far the
/// wrist may bend, and `most` how far the hand may turn (radians). Returns
/// whether the hand has turned.
pub(crate) fn relieve(arm: &Arm, pose: &mut Pose, (from, most): (f32, f32)) -> bool {
    let mut left = most;
    for _ in 0..4 {
        let hand = pose.global[arm.hand];
        let fore = (hand.at - pose.at(arm.fore)).normalize_or(Vec3::Z);
        let ahead = (hand.turn * arm.ahead).normalize_or(Vec3::Z);
        let bent = ahead.angle_between(fore);
        let over = (bent - from).min(left);
        if over < 5e-3 {
            break;
        }
        left -= over;
        let weapon = pose.at(arm.weapon);
        let straight = Quat::from_rotation_arc(ahead, fore);
        let back = Quat::IDENTITY.slerp(straight, over / bent);
        pose.turn(arm.hand, (back * hand.turn).normalize());
        pose.update();
        let wrist = hand.at + weapon - pose.at(arm.weapon);
        move_wrist(arm, pose, wrist, None);
    }
    left < most
}

/// How far the fingers of a hand that takes a weapon are bent.
pub(crate) const OPEN: Angles = [0.25, 0.35, 0.0];
/// The same for the two joints of its thumb.
const THUMB: [f32; 2] = [-0.35, 0.1];

/// From how far on a wrist is bent so far that the hand holds its hilt in
/// another way (radians).
pub(crate) const BENT: f32 = 0.85;

/// How a hilt lies slanted in a hand. A person whose forearm points along the
/// hilt lets it lie across the palm, from the forefinger to the heel under the
/// little finger.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Slant {
    /// The way out of the palm, so that a turn about it takes the hilt's end
    /// at the thumb towards the fingers.
    axis: Vec3,
}

impl Slant {
    /// How far a hilt slants to that side at most, and to the other one
    /// (radians), how many ways it tries, and what they cost.
    const MOST: [f32; 2] = [0.6, 0.15];
    const TRIES: usize = 10;
    const COSTS: f32 = 0.2;

    /// `hilt` is how the hilt is turned in the hand when it is not slanted.
    pub(crate) fn of(arm: &Arm, hilt: Quat) -> Slant {
        let out = arm.palm_middle.1;
        let to_fingers = out.cross(hilt * Vec3::Z).dot(arm.ahead);
        Slant {
            axis: out * to_fingers.signum(),
        }
    }

    pub(crate) fn all() -> impl Iterator<Item = f32> {
        let [there, back] = Self::MOST;
        (0..=Self::TRIES).map(move |i| (there + back) * i as f32 / Self::TRIES as f32 - back)
    }

    pub(crate) fn costs(slant: f32) -> f32 {
        Self::COSTS * slant * slant
    }

    /// The slanted hilt in the hand's space.
    pub(crate) fn hilt(self, hilt: Joint, slant: f32) -> Joint {
        Joint {
            turn: Quat::from_axis_angle(self.axis, slant) * hilt.turn,
            ..hilt
        }
    }

    /// How the hand turns under itself for that.
    fn hand(self, slant: f32) -> Quat {
        Quat::from_axis_angle(self.axis, -slant)
    }
}

/// What a hand holds: the weapon's shape, and the hand closed round it.
#[derive(Debug, Clone, Copy)]
pub struct Holding<'a> {
    pub weapon: &'a Field,
    pub grasp: &'a Grasp,
}

/// How a hand holds its weapon well, by the end that it has at the thumb.
#[derive(Clone, Copy)]
struct Well<'a> {
    other_end: bool,
    turn: Quat,
    swell: f32,
    angles: &'a [Angles],
}

impl Well<'_> {
    fn of(grasp: &Grasp, other_end: bool) -> Well<'_> {
        match grasp.other_end.as_ref().filter(|_| other_end) {
            Some(other) => Well {
                other_end,
                turn: other.turn,
                swell: other.swell,
                angles: &other.angles,
            },
            None => Well {
                other_end: false,
                turn: grasp.hang.turn,
                swell: grasp.swell,
                angles: &grasp.angles,
            },
        }
    }
}

/// What the hand did in the last pose, for a hand that lets go.
#[derive(Debug, Clone)]
struct Last {
    fingers: Vec<[Quat; 2]>,
    /// How far the wrist turned, under the hand, and how far it moved.
    turned: Quat,
    moved: Vec3,
}

#[derive(Debug, Clone, Default)]
pub struct Hold {
    /// How much the hand holds the weapon (0 to 1).
    share: f32,
    last: Option<Last>,
    /// How far the weapon is out of the palm and where the fingers are,
    /// while the weapon is turned in the hand.
    turned: Option<(f32, Vec<Angles>)>,
    /// How much farther out it is so that no finger is in it.
    give: f32,
    /// How much farther out it is so that the bent wrist is not in it.
    crease: f32,
    /// The same for how the arm bends the wrist after that.
    spare: f32,
    /// How the fingers lie on it.
    lying: Lying,
    /// How far the wrist turns towards the weapon.
    taken: Option<Quat>,
    /// The weapon's turn under the hand in the last pose, and how much the
    /// fingers let it turn over (0 to 1).
    turn: Option<Quat>,
    lets: f32,
    /// How far the hand is open for a weapon that comes back to it (0 to 1).
    open: f32,
    /// The hilt lies in the hand with its other end by the thumb.
    other_end: Option<bool>,
    /// Where the clip has the weapon.
    there: Option<Joint>,
}

/// How deep the heel of the hand and the wrist are in the weapon (metres).
fn heel_in(physique: &Physique, pose: &mut Pose, (arm, weapon): (&Arm, &Field)) -> f32 {
    pose.update();
    if let Some(drive) = &physique.drive {
        drive.drive(pose);
    }
    let nodes: Vec<Affine3A> = pose.global.iter().map(|j| j.affine()).collect();
    let back = pose.global[arm.weapon].inverse();
    (arm.crease.iter())
        .map(|&i| -weapon.at(back.point(physique.figure.place(&nodes, i))))
        .fold(f32::MIN, f32::max)
}

/// The weapon gives way quickly and comes back slowly.
fn gives(now: &mut f32, wanted: f32, step: f32) {
    let quick = if wanted > *now {
        CREASE_S.0
    } else {
        CREASE_S.1
    };
    *now += (wanted - *now) * eased(step, quick);
}

impl Hold {
    /// A hand that has held its weapon for a while.
    pub fn held() -> Hold {
        Hold {
            share: 1.0,
            ..Hold::default()
        }
    }

    /// Brings the weapon back to where it hits, as far as the steps after
    /// `settle` have moved it farther than `TETHER`, and by more than `out`,
    /// which keeps it out of the body (metres). `hits` (0 to 1) is how much that
    /// place counts. Returns whether the arm has moved.
    pub fn tether(&self, arm: &Arm, pose: &mut Pose, (hits, out): (f32, f32)) -> bool {
        let Some(there) = self.there.filter(|_| hits > 0.0) else {
            return false;
        };
        let way = |turn: Quat| (turn * Vec3::Z).normalize_or(Vec3::Z);
        let arc = Quat::from_rotation_arc(way(pose.global[arm.weapon].turn), way(there.turn));
        let angle = arc.angle_between(Quat::IDENTITY);
        let over = (angle - TETHER.1).max(0.0) * hits;
        if over > 0.0 {
            let back = Quat::IDENTITY.slerp(arc, over / angle);
            pose.turn(arm.hand, (back * pose.global[arm.hand].turn).normalize());
            pose.update();
        }
        let off = there.at - pose.at(arm.weapon);
        let far = (off.length() - TETHER.0 - out).max(0.0) * hits;
        if far > 0.0 {
            let wrist = pose.at(arm.hand) + off.normalize_or_zero() * far;
            move_wrist(arm, pose, wrist, None);
        }
        over > 0.0 || far > 0.0
    }

    /// Lays the hand round its weapon. A clip may show the hand open. It
    /// still holds the weapon, which would hang in the air.
    /// `own` is how much the pose was made for this body's own arms. The
    /// weapon goes back to the place `back`, by a share (0 to 1), before the
    /// hand comes to it. `pistol` says
    /// that the weapon is a single pistol, which has no other end to take.
    pub fn settle(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (holding, own, back): (Holding, f32, Option<(Joint, f32)>),
        (step, pistol): (f32, bool),
    ) {
        let Holding { weapon, grasp } = holding;
        let arm = &physique.arms[grasp.side.index()];
        self.share += (1.0 - self.share) * eased(step, TAKE_S);
        if self.share > 0.98 {
            self.share = 1.0;
        }
        // A hilt that has been thrown up leaves the hand open.
        // One that slides through the hand is held at another place.
        let moved = pose.local[arm.weapon].at - physique.skeleton.rest[arm.weapon].at;
        let along = pose.local[arm.weapon].turn * Vec3::Z;
        let slid = moved.dot(along);
        let slid = (slid.signum() * (slid.abs() - SLIDES).max(0.0))
            .clamp(grasp.slides[0], grasp.slides[1]);
        let flies = (moved - along * slid).length();
        self.share = self.share.min(smooth(FLIES.1, FLIES.0, flies));
        let share = self.share;
        // It stays open until it has caught the weapon.
        let open = if flies > FLIES.0 {
            1.0
        } else if share < 1.0 {
            self.open
        } else {
            0.0
        };
        self.open += (open - self.open) * eased(step, EASE_S);
        let mut held = pose.global[arm.weapon];
        if let Some((place, share)) = back.filter(|(_, share)| *share > 0.0) {
            let turn = held.turn.slerp(place.turn, share).normalize();
            let turned = turn * held.turn.inverse() * pose.global[arm.hand].turn;
            pose.turn(arm.hand, turned.normalize());
            pose.update();
            held = Joint {
                at: held.at.lerp(place.at, share),
                turn,
            };
        }
        let hand = pose.global[arm.hand];
        self.there = Some(held);
        let now = pose.local[arm.weapon].turn;
        // From how the hand holds the weapon to how the clip has it.
        let most = TAKE[0] + (TAKE[1] - TAKE[0]) * own;
        let wanted = |other_end: bool| {
            let away = away(grasp.hang.turn, now, grasp.gun, other_end);
            let angle = away.angle_between(Quat::IDENTITY);
            let twirled = own + (1.0 - own) * smooth(TWIRL.1, TWIRL.0, angle);
            let take = if pistol {
                angle.min(most)
            } else {
                most * (angle / most).tanh()
            } * twirled;
            let part = |take: f32| {
                Quat::IDENTITY
                    .slerp(away, take / angle.max(1e-4))
                    .normalize()
            };
            let take = take * in_wrist(physique, grasp.side, pose, part(take));
            (part(take), angle - take)
        };
        let along = (grasp.hang.turn * Vec3::Z).dot(now * Vec3::Z);
        let other_end = match self.other_end {
            _ if grasp.gun => false,
            Some(true) => along < CHANGE,
            Some(false) => along < -CHANGE,
            // The way that the wrist can follow better.
            None if along.abs() < 2.0 * CHANGE => wanted(true).1 < wanted(false).1,
            None => along < 0.0,
        };
        self.other_end = Some(other_end);
        let (wanted, _) = wanted(other_end);
        let wanted = if grasp.gun {
            wanted
        } else {
            // It lies slanted in a hand whose wrist would be bent too far.
            let slants = Slant::of(arm, Well::of(grasp, other_end).turn);
            let fore = hand.at - pose.at(arm.fore);
            let costs = |slant: f32| {
                let ahead = hand.turn * wanted * slants.hand(slant) * arm.ahead;
                let past = (ahead.angle_between(fore) - BENT).max(0.0);
                past * past + Slant::costs(slant)
            };
            let slant = Slant::all()
                .min_by(|a, b| costs(*a).total_cmp(&costs(*b)))
                .unwrap_or(0.0);
            wanted * slants.hand(slant)
        };
        let taken = match self.taken {
            Some(was) => {
                let part = WRIST_SPEED * step / was.angle_between(wanted).max(1e-4);
                was.slerp(wanted, part.min(1.0)).normalize()
            }
            None => wanted,
        };
        self.taken = Some(taken);
        let taken = Quat::IDENTITY.slerp(taken, share);
        let turn = (taken.inverse() * now).normalize();
        let turn = if pistol {
            turn.slerp(grasp.hang.turn, share).normalize()
        } else {
            turn
        };

        // The hand round the weapon as it is turned now.
        let well = Well::of(grasp, other_end);
        let off = away(well.turn, turn, grasp.gun, false).angle_between(Quat::IDENTITY);
        // A hilt has buttons, and one that is spun about itself has them under
        // other fingers.
        let spun = turn.angle_between(well.turn);
        let off = if spun > SPUN { off.max(spun) } else { off };
        let place = grasp.hang.at + turn * Vec3::Z * slid + grasp.keeps(turn);
        if share <= 0.0 {
            // It closes anew on a weapon that comes back.
            self.turned = None;
            self.give = 0.0;
            self.lying = Lying::default();
        }
        let (shift, angles) = if share > 0.0 {
            self.fingers(physique, (weapon, grasp, well), (turn, off, place), step)
        } else {
            (0.0, grasp.angles.clone())
        };
        let hang = Joint {
            at: pose.local[arm.weapon]
                .at
                .lerp(place + arm.palm_middle.1 * shift, share),
            turn,
        };
        let goal = if pistol {
            held.at - hand.turn * taken * hang.at
        } else {
            held.then(hang.inverse()).at
        };
        pose.turn(arm.hand, hand.turn * taken);
        pose.update();
        move_wrist(arm, pose, goal, None);
        pose.local[arm.weapon] = hang;
        self.off_crease(physique, pose, (arm, weapon), share, step);
        let fingers = physique.finger_turns(arm, &angles);
        if share < 1.0 && self.open > 0.0 {
            let mut open = [OPEN; 5];
            open[0] = [THUMB[0], THUMB[1], angles[0][2]];
            let open = physique.finger_turns(arm, &open);
            close(arm, pose, &open, self.open);
        }
        close(arm, pose, &fingers, share);
        pose.update();
        self.last = Some(Last {
            fingers,
            turned: taken,
            moved: pose.at(arm.hand) - hand.at,
        });
    }

    /// The hand gives way where its bent wrist comes to the hilt.
    fn off_crease(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (arm, weapon): (&Arm, &Field),
        share: f32,
        step: f32,
    ) {
        let deep = heel_in(physique, pose, (arm, weapon));
        let wanted = (deep - CREASE.0).clamp(0.0, CREASE.1) * share;
        gives(&mut self.crease, wanted, step);
        if self.crease > 1e-4 {
            let hand = pose.global[arm.hand];
            let out = arm.palm_middle.1 * self.crease;
            move_wrist(arm, pose, hand.at - hand.turn * out, None);
            pose.local[arm.weapon].at += out;
            pose.update();
        }
    }

    /// The weapon goes out of the heel of the hand once the arm has its place.
    pub fn spares(&mut self, physique: &Physique, pose: &mut Pose, holding: Holding, step: f32) {
        let Holding { weapon, grasp } = holding;
        let arm = &physique.arms[grasp.side.index()];
        let deep = heel_in(physique, pose, (arm, weapon));
        let wanted = (deep - SPARE.0).clamp(0.0, SPARE.1) * self.share;
        gives(&mut self.spare, wanted, step);
        if self.spare > 1e-4 {
            pose.local[arm.weapon].at += arm.palm_middle.1 * self.spare;
            pose.update();
        }
    }

    /// Lets go of a weapon that is no longer there.
    pub fn let_go(&mut self, arm: &Arm, pose: &mut Pose, step: f32) {
        self.share -= self.share * eased(step, TAKE_S);
        let share = self.share;
        let Some(last) = self.last.as_ref().filter(|_| share > 0.02) else {
            *self = Hold::default();
            return;
        };
        let hand = pose.global[arm.hand];
        pose.turn(
            arm.hand,
            hand.turn * Quat::IDENTITY.slerp(last.turned, share),
        );
        pose.update();
        move_wrist(arm, pose, hand.at + last.moved * share, None);
        close(arm, pose, &last.fingers, share);
        pose.update();
    }

    /// How far the weapon moves out of the palm against the grasp, and the
    /// fingers round it. `turn` is the weapon's turn under the hand, which is
    /// `off` away from the grasp's (radians), and `place` its place there.
    fn fingers(
        &mut self,
        physique: &Physique,
        (weapon, grasp, well): (&Field, &Grasp, Well),
        (turn, off, place): (Quat, f32, Vec3),
        step: f32,
    ) -> (f32, Vec<Angles>) {
        let arm = &physique.arms[grasp.side.index()];
        let ease = eased(step, EASE_S);
        let same = !well.other_end && off.abs() < SAME && place.distance(grasp.hang.at) < STILL;
        if same && self.turned.is_none() {
            return (0.0, grasp.angles.clone());
        }
        let begun = self.turned.is_some();
        let (shift, angles) = self
            .turned
            .get_or_insert_with(|| (0.0, grasp.angles.clone()));
        let hang = Joint { at: place, turn };
        let mut back = false;
        if same {
            // Back to the grasp.
            self.give -= self.give * ease;
            *shift -= *shift * ease;
            let mut far = shift.abs();
            for (now, to) in angles.iter_mut().zip(&grasp.angles) {
                for (now, to) in now.iter_mut().zip(to) {
                    *now += (to - *now) * ease;
                    far = far.max((to - *now).abs());
                }
            }
            back = far < 0.02;
        } else {
            let out = if grasp.gun {
                touch(arm, weapon, hang, *shift)
            } else {
                let held = Joint {
                    turn: well.turn,
                    ..grasp.hang
                };
                rests(arm, weapon, (hang, held), *shift)
            };
            let wanted = out + well.swell + self.give;
            // The weapon pushes the palm as fast as it comes.
            *shift = if begun && wanted < *shift {
                *shift + (wanted - *shift) * ease
            } else {
                wanted
            };
        }
        // A weapon that turns over in the hand has the fingers open.
        let speed = (self.turn.replace(turn)).map_or(0.0, |was| was.angle_between(turn)) / step;
        let lets = smooth(OVER.0.0, OVER.0.1, speed) * smooth(OVER.1.0, OVER.1.1, off);
        let ease_s = if lets > self.lets { LETS_S } else { EASE_S };
        self.lets += (lets - self.lets) * eased(step, ease_s);
        let hand = physique.skeleton.rest_global[arm.hand];
        let mut nodes: Vec<Affine3A> = physique
            .skeleton
            .rest_global
            .iter()
            .map(|j| j.affine())
            .collect();
        let fist = |shift: f32| Fist {
            physique,
            arm,
            hand,
            back: hand
                .then(Joint {
                    at: hang.at + arm.palm_middle.1 * shift,
                    turn,
                })
                .inverse(),
            weapon,
            guard: grasp.guard.as_ref(),
            kind: if grasp.gun { Kind::Gun } else { Kind::Hilt },
            well: well.angles,
            over: None,
        };
        // A hand that starts here has had the time to close.
        let (times, most) = if begun {
            (1, SPEED * step.max(1e-3))
        } else {
            (4, 1.0)
        };
        let mut moved = same;
        for _ in 0..if same { 0 } else { times } {
            moved |= fist(*shift).track(&mut nodes, angles, most, &mut self.lying);
        }
        if self.lets > 0.05 && begun {
            fist(*shift).opens(&mut nodes, angles, self.lets);
            moved = true;
            self.lying.wakes();
        }
        if same {
            self.lying = Lying::default();
        } else if !begun {
            self.lying.wakes();
        }
        // The palm gives way where the fingers cannot.
        for _ in 0..if moved { 2 } else { 0 } {
            let more = fist(*shift).deepest(&mut nodes, angles) - DEEP;
            let more = if more > 0.0 {
                more
            } else {
                (0.5 * more).max(-BACK * step)
            };
            let was = self.give;
            self.give = (was + more).clamp(0.0, GIVE);
            *shift += self.give - was;
            if self.give - was < 5e-4 {
                break;
            }
            self.lying.wakes();
            fist(*shift).follow_on(&mut nodes, angles, most, Some(&mut self.lying));
        }
        let found = (*shift, angles.clone());
        if back {
            self.turned = None;
            self.give = 0.0;
        }
        found
    }
}
