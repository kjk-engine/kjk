//! One step of the cloth, 1/120 s of game time long.
//!
//! The guides are solved one after the other. A cape comes after the skirt
//! that it lies on, so it meets the skirt where the skirt is at the end of
//! the same step.

use glam::{Affine3A, Mat3A, Quat, Vec3, Vec3A, Vec4};
use wide::f32x4;

use super::cut::{LIMBS, NONE, Part};
use super::fine::Layer;
use super::limb::{CREASED, Crease, Swing, pieces, smooth};
use super::nearby::{Look, Room};
use super::pattern::{Carried, Pattern, line, walk};
use super::skin::{
    EXACT, Field, Found, QUICK, Seen, Trust, at_least, bend, dot, far_squared, measure, on_line,
    out, spread, unit, widen,
};
use super::web::{self, Web};
use super::{Drape, TICK, orthogonal};
use crate::Frame;

/// After this time without any movement, the cloth stops until the body
/// moves again (seconds).
pub(super) const ASLEEP: f32 = 0.5;

/// Cloth slower than this against the body counts as still (metres per
/// second).
const STILL: f32 = 0.012;

/// A body that moves faster than this keeps its cloth moving freely, in metres per
/// second. Below that, the threads rub against each other and slow the cloth down.
const STIRS: f32 = 0.25;

/// The time from the last movement of the body until the cloth rests, in seconds. The
/// cloth moves freely in the first half of it.
const CALMS: f32 = 1.8;

/// The largest acceleration of the anchor that the cloth feels, in metres per
/// second squared, and the same for its turn in radians per second squared.
/// A character that is moved by the game in one frame has a much larger one,
/// and the cloth goes along without feeling it.
const FELT: f32 = 45.0;
const FELT_TURN: f32 = 160.0;

/// The same for a sleeve and the arm in it. KOTOR's arms jump from one speed to
/// another in one frame.
const FELT_ARM: f32 = 150.0;

/// The largest speed of the cloth against the body, in metres per second.
const FASTEST: f32 = 9.0;

/// A skirt of which more than this share is folded up for longer than `OVER` seconds goes
/// back to its pose. This takes at most `FALLS` seconds, and no point moves faster than
/// `BACK`, in metres per second. When a part of it folds up again within `OVER` seconds after
/// that, the pose itself folds it. The next try comes only after `AGAIN` times the wait, so
/// that the skirt does not twitch. The body must be upright, as the cosine of its angle.
const MANY: f32 = 0.05;
const OVER: f32 = 0.5;
const AGAIN: f32 = 4.0;
const FALLS: f32 = 0.6;
const BACK: f32 = 1.5;

/// A skirt that goes back has arrived when all of it is slower than this against the body, in
/// metres per second. This counts after the first `STARTS` seconds.
const ARRIVED: f32 = 0.05;
const STARTS: f32 = 0.1;

/// How freely the skirt moves at the start of its way back, as `Drape::stirred`. A body that
/// only breathes would otherwise leave it stiff.
const WAKES: f32 = 0.75;

/// The latest time after the last fast movement of a body that then stands perfectly still at
/// which the cloth rests, in seconds, also when a skirt has to go back to its pose.
const LATEST: f32 = 1.9;

const UPRIGHT: f32 = 0.7;

/// A point is folded up when it is this much higher than the bones would carry it, and closer
/// than this to the held point next to it. Both are shares of the length of the cloth between
/// the two.
const HIGH: f32 = 0.5;
const NEAR_ROOT: f32 = 0.7;

/// Points of the skin farther than this from all cloth are left out, in
/// metres.
pub(super) const NEAR: f32 = 0.10;

/// A sample that comes this close to a surface gets a contact, because the
/// passes of the solver may push it in, in metres.
pub(super) const SLACK: f32 = 0.012;

/// The passes after the second look for contacts in one step. The cloth is nearly in its place
/// then.
const LATE_PASSES: u32 = 2;

/// A sample that the passes of the last step moved is looked at from that much farther away,
/// up to this, in metres. Cloth that is thrown around is pulled into a limb by its own edges
/// from more than a centimetre away, and it would swing in and out of it from step to step.
const HAULED: f32 = 0.03;

/// The share of this that is left after a step.
const FADES: f32 = 0.8;

/// The longest way of a sample against the body that is tested at once, in
/// metres. A longer way is cut into pieces, so that no sample jumps through
/// a thin arm.
const PIECE: f32 = 0.025;

/// A sample deeper than this below other cloth is on its other side for a
/// reason, and it is left there, in metres.
const THROUGH: f32 = 0.10;

/// Cloth that was below other cloth is brought back there from this height above it, in metres,
/// also when it turned over or slid out at the open edge.
const RISEN: f32 = 0.030;

/// The slope at which cloth that hangs away from the body leaves a weapon that presses on it, as
/// the sine and the cosine of its angle.
const VALLEY: [f32; 2] = [0.5, 0.866];

/// An arm or a weapon presses cloth toward the body up to this distance from it, and cloth that
/// is twice as far off toward the inner side of the cloth. In metres.
const NEXT: f32 = 0.03;

/// Cloth this far from a weapon tells on which side of the cloth the weapon lies, in metres.
const TELLS: f32 = 0.08;

/// A sample that a weapon went through goes back to its side of it, until the two are
/// this far apart, in metres.
const PARTED: f32 = 0.25;

/// A sample that starts a step this deep below a surface went through it, and
/// it comes out only on the side where the cloth belongs, in metres.
const CAUGHT: f32 = 0.012;

/// Cloth comes out of other cloth at this share of the speed at which it comes out of the
/// body. The lower cloth moves too, and the two would throw each other.
const ON_CLOTH: f32 = 0.5;

/// The same for two panels that face each other. A leg throws one of them against the other.
const FACING: f32 = 2.0;

/// How much closer to the cloth the skin may lie than its closest point, in metres.
const HOLLOW: f32 = 0.03;

/// Marks the place of a point of the skin that is not worked out.
pub(super) const AWAY: f32 = 1.0e6;

/// The rate at which a point that is held by half is pulled to its place, per
/// second.
const PULL: f32 = 20.0;

/// A point that is held by less than this is held weakly. A stiff skirt keeps its shape at rest
/// in this way, and it still gives way to the legs and to a hilt on the belt.
const WEAK: f32 = 0.5;

/// The bones pull a point that is held weakly with at most this acceleration times `held`, in
/// metres per second squared. The first number counts in motion, and the second one on a body
/// that stands still.
const WEAK_PULL: [f32; 2] = [5.0, 20.0];

/// The pull has its full strength once `Drape::stirred` fell by this much.
const SETTLES: f32 = 0.3;

/// The way out of an arm beside a skirt leads to the body. This is the least cosine between
/// the two.
const FACES: f32 = 0.5;

/// One of so many steps looks for all surfaces again. The others go on with what it found.
pub(super) const EVERY: u32 = 3;

/// The highest that a skirt can stand up around the waist, as the sine and the cosine of the
/// angle above the horizontal. A sample may be `ABOVE` metres higher at the belt, and it must
/// be up to `SINKS` metres lower when it hangs farther down.
const ROOF: [f32; 2] = [0.5, 0.866];
const ABOVE: f32 = 0.01;
/// A thigh that rises toward the knee lifts the roof above itself. It counts in full when it is
/// level, and not at all when it goes down by more than this, as the sine of its angle. The
/// second number is how thick it is, from its middle to its skin, in metres.
const LIFTED: f32 = 0.2;
const THIGH: f32 = 0.09;
const SINKS: f32 = 0.03;

/// How a skirt that was folded up goes back to its pose.
#[derive(Debug, Clone, Copy)]
pub(super) struct Back {
    /// For how long it still goes back, in seconds.
    left: f32,
    /// How long a part of it must be folded up before it goes back, in seconds.
    waits: f32,
    /// For how long no part of it has been folded up, in seconds.
    open: f32,
}

impl Default for Back {
    fn default() -> Back {
        Back {
            left: 0.0,
            waits: OVER,
            open: 0.0,
        }
    }
}

/// The place on the body where a sample of a skirt rests.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bed {
    /// The way to the body.
    pub way: Vec3A,
    /// How far the sample can go this way until the cloth lies on the body, in metres.
    pub left: f32,
}

impl Bed {
    /// `way` and `left` lead to the next part of the body. `inner` is the way to the inner side of
    /// the cloth.
    ///
    /// For cloth that stands far off, the next part can lie beside it, as a leg beside the hem
    /// that is stretched between both legs. An arm or a weapon would push the cloth along
    /// itself there and go through it. So such cloth goes to its inner side, where it has room.
    pub(super) fn of(way: Vec3A, left: f32, inner: Vec3A) -> Bed {
        let alone = smooth((left - NEXT) / NEXT) * smooth(2.0 * inner.dot(way) + 1.0);
        if alone <= 0.0 {
            return Bed { way, left };
        }
        let own = way.lerp(inner, alone).normalize_or(way);
        Bed {
            way: own,
            left: (left / own.dot(way).max(FACES)).min(f32::MAX),
        }
    }
}

/// A surface that a sample must stay above.
#[derive(Debug, Clone, Copy)]
pub(super) struct Contact {
    pub normal: Vec3A,
    /// The place of the sample at the start of the step, moved along with the
    /// surface.
    pub from: Vec3A,
    pub sample: u32,
    /// Which push of the guide points moves the sample by 1.
    pub scale: f32,
    /// The least height along the normal.
    pub plane: f32,
    pub grip: f32,
    /// The side of the cloth that faces away from the body.
    pub outer: Vec3A,
    /// Whether this surface gives way where it presses the cloth against the
    /// part of the body that the cloth lies around.
    pub yields: bool,
    /// The limb with this surface, or `LIMBS` for everything else.
    pub limb: u8,
    /// Whether it is the skin of a foot.
    pub firm: bool,
    /// How far the sample comes out in this step before the passes start, in metres.
    pub eases: f32,
}

/// The heel of a character who sits on it goes several centimetres into the seat. The cloth
/// between them goes at most this deep into the seat, in metres. Nobody sees what lies deeper.
pub(super) const HIDDEN: f32 = 0.010;

/// Makes room for a sample between two surfaces that lie too close together, as
/// the hem of a sleeve between the hand and the hip. Without this, the two would
/// push the sample to and fro. The cloth then sinks into the surface that is not
/// its own, where nobody sees it. The sample is at `p`. The answer is the way by which the
/// surfaces gave way.
fn make_room(p: Vec3A, contacts: &mut [Contact], ceded: &mut [f32; LIMBS]) -> Vec3A {
    // How far a surface pushes the sample from where it is.
    let push = |contact: &Contact| contact.plane - p.dot(contact.normal);
    // Surfaces that face each other only by half leave the sample a way out at the side.
    let faces = |a: &Contact, b: &Contact| ((-0.3 - a.normal.dot(b.normal)) / 0.4).clamp(0.0, 1.0);
    let mut gave = Vec3A::ZERO;
    for at in 0..contacts.len() {
        let own = contacts[at];
        if !own.firm || own.yields {
            continue;
        }
        let over = (contacts
            .iter()
            .filter(|other| other.yields && other.limb < LIMBS as u8))
        .map(|other| (push(&own) + push(other) - HIDDEN) * faces(&own, other))
        .fold(0.0, f32::max);
        contacts[at].plane -= over;
        gave -= own.normal * over;
    }
    for at in 0..contacts.len() {
        let mut other = contacts[at];
        if !other.yields {
            continue;
        }
        let grip = other.grip;
        for own in contacts.iter().filter(|own| !own.yields) {
            let faces = faces(own, &other);
            if faces > 0.0 {
                let gives = (push(own) + push(&other)).max(0.0) * faces;
                other.plane -= gives;
                gave -= other.normal * gives;
                // Cloth that is pressed between the body and the floor goes along with the
                // body. If the floor held it too, the two would pull it apart.
                if gives > 0.0 {
                    other.grip = other.grip.min(grip * (1.0 - faces));
                }
                if let Some(ceded) = ceded.get_mut(usize::from(other.limb)) {
                    *ceded += gives;
                }
            }
        }
        contacts[at] = other;
    }
    gave
}

/// Of two parts of the body, one belongs to the inner side of the cloth when the two differ by
/// this much, as the difference of two cosines.
pub(super) const DIFFERS: f32 = 0.5;

/// Tells which of two parts of the body gives way that press on a skirt from both sides, as
/// the belly and the thigh of a character who crouches. `outer` is the outer side of the
/// cloth. The skirt lies on the part that its inner side faces, so it goes over the thigh and
/// disappears below the belly.
fn belong(outer: Vec3A, contacts: &mut [Contact]) {
    let own =
        |contact: &Contact| !contact.yields && !contact.firm && matches!(contact.limb, 0 | 3 | 4);
    for at in 0..contacts.len() {
        let other = contacts[at];
        let faces = |contact: &Contact| {
            contact.normal.dot(other.normal) < -0.3
                && (contact.normal - other.normal).dot(outer) > DIFFERS
        };
        contacts[at].yields |= own(&other)
            && contacts
                .iter()
                .any(|contact| own(contact) && faces(contact));
    }
}

/// The group of the skin of one limb that is closest to each of four guide points: its
/// distance and its number, and the least distance between any point of the limb and the
/// cloth around the guide point.
#[derive(Debug, Clone, Copy)]
pub(super) struct Beside {
    far: f32x4,
    group: f32x4,
    gap: f32x4,
    /// The rows of boxes in `Nearby` that hold a group next to the cloth, one bit for each.
    rows: f32x4,
}

impl Default for Beside {
    fn default() -> Beside {
        Beside {
            far: f32x4::splat(f32::MAX),
            group: f32x4::splat(-1.0),
            gap: f32x4::splat(f32::MAX),
            rows: f32x4::ZERO,
        }
    }
}

/// The speed of a body that moves as the anchor does.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Stiff {
    middle: Vec3A,
    speed: Vec3A,
    turn: Vec3A,
}

impl Stiff {
    #[inline]
    fn at(&self, p: Vec3A) -> Vec3A {
        self.speed + self.turn.cross(p - self.middle)
    }
}

impl Contact {
    /// Whether the sample is caught on the wrong side of a layer below it.
    /// The way out would then lead to the front of an arm that the cloth
    /// belongs behind.
    #[inline]
    fn wrong(&self) -> bool {
        self.plane - self.from.dot(self.normal) > CAUGHT && self.normal.dot(self.outer) < 0.0
    }

    /// Lets a sample that started the step below the surface come out no faster than
    /// this.
    #[inline]
    pub(super) fn gently(mut self, speed: f32) -> Contact {
        let deep = self.plane - self.from.dot(self.normal);
        self.eases = deep.clamp(0.0, speed * TICK);
        self.plane -= deep.max(0.0) - self.eases;
        self
    }
}

/// An arm that presses a skirt, for the step between two searches.
#[derive(Debug, Clone, Copy)]
pub(super) struct Arm {
    /// The point of its skin next to the sample.
    point: u16,
    /// How far the sample may lie inside the arm, because the body is behind it, in metres.
    ceded: f32,
    contact: Contact,
}

/// `v`, no longer than `most`.
#[inline]
pub(super) fn limit(v: Vec3A, most: f32) -> Vec3A {
    let long = v.length_squared();
    if long > most * most {
        v * (most / long.sqrt())
    } else {
        v
    }
}

/// How freely a guide point moves.
#[inline]
pub(super) fn free(held: f32) -> f32 {
    if held >= 1.0 { 0.0 } else { 1.0 }
}

/// Between two searches, a limb that was away from a sample counts only when it may be this
/// close to touching it, in metres.
const BARELY: f32 = 0.003;

impl Drape {
    /// Takes one step to the pose in `self.world` and `self.bones`. `keep` is
    /// the share of the speed that the cloth keeps, 1 but for the steps that
    /// bring it to rest.
    pub(super) fn tick(&mut self, pattern: &Pattern, floor: f32, keep: f32) {
        self.clock = self.clock.wrapping_add(1);
        self.air.tick(TICK);
        let fresh = self.felt.fresh;
        let stiff = self.feel(pattern);
        std::mem::swap(&mut self.target, &mut self.before);
        pattern.aim(&self.bones, &mut self.target, &mut self.borne);
        self.carry(pattern, &stiff, fresh);
        self.predict(pattern);
        self.turn_back(pattern, floor);
        self.watch.lap(|spent| &mut spent.pose);
        self.body(pattern);
        self.watch.lap(|spent| &mut spent.skin);
        self.slide(pattern);
        let floor = self.ground(floor);
        self.turns(pattern);
        self.layers.clear();
        for part in &pattern.cut.parts {
            self.contacts.clear();
            self.touch(pattern, part, floor);
            self.touch_corners(pattern, part);
            self.touch_feet(pattern, part);
            self.touch_cores(pattern, part);
            self.ease(pattern);
            self.watch.lap(|spent| &mut spent.contacts);
            self.relax(pattern, part, self.wool.passes, floor);
            if self.catch(pattern, part) {
                self.relax(pattern, part, LATE_PASSES, floor);
            }
            self.leave(pattern, part);
            self.watch.lap(|spent| &mut spent.passes);
        }
        self.finish(pattern, keep);
    }

    /// The height of the floor for the cloth. A floor that the body itself is below
    /// holds no cloth up, as when Jedi Academy's jumps turn the body around a point
    /// that the game lifts.
    pub(super) fn ground(&self, floor: f32) -> f32 {
        let lowest = self.middles.iter().fold(f32::MAX, |low, p| low.min(p.z));
        floor - 1.5 * (floor - lowest - 0.04).max(0.0)
    }

    /// Finds how the anchor moves, and gives the cloth the part of a sudden
    /// change that it must not feel.
    fn feel(&mut self, pattern: &Pattern) -> Stiff {
        let new = self.world[usize::from(pattern.anchor)];
        let old = std::mem::replace(&mut self.anchor, new);
        let speed = Vec3A::from(new.translation - old.translation) / TICK;
        let mut way = new.rotation * old.rotation.inverse();
        if way.w < 0.0 {
            way = -way;
        }
        let turn = Vec3A::from(way.to_scaled_axis()) / TICK;
        let middle = Vec3A::from(old.translation);
        self.ride = Ride {
            from: middle,
            turn: Mat3A::from_quat(way),
            to: new.translation.into(),
        };
        let (mut push, mut twist) = (speed - self.felt.speed, turn - self.felt.turn);
        if !self.felt.fresh {
            push -= limit(push, FELT * TICK);
            twist -= limit(twist, FELT_TURN * TICK);
        }
        if push != Vec3A::ZERO || twist != Vec3A::ZERO {
            for (k, (v, p)) in self.speed.iter_mut().zip(&self.place).enumerate() {
                if !pattern.cut.on_arm(k) {
                    *v += push + twist.cross(*p - middle);
                }
            }
        }
        self.felt.speed = speed;
        self.felt.turn = turn;
        self.felt.fresh = false;
        Stiff {
            middle: new.translation.into(),
            speed,
            turn,
        }
    }

    /// Finds the speed of the body at each guide point. An arm takes its sleeve
    /// along, so a sleeve feels only a part of a sudden change of the arm.
    fn carry(&mut self, pattern: &Pattern, stiff: &Stiff, fresh: bool) {
        for k in 0..self.place.len() {
            if !pattern.cut.on_arm(k) {
                self.own[k] = stiff.at(self.place[k]);
                continue;
            }
            let own = (self.target[k] - self.before[k]) / TICK;
            let change = own - std::mem::replace(&mut self.own[k], own);
            self.speed[k] += if fresh {
                change
            } else {
                change - limit(change, FELT_ARM * TICK)
            };
        }
    }

    /// Moves every guide point on by its speed, gravity and the air.
    fn predict(&mut self, pattern: &Pattern) {
        let wool = self.wool;
        let still = self.air.is_still();
        let fall = Vec3A::new(0.0, 0.0, -wool.gravity * TICK);
        self.start.clone_from(&self.place);
        self.pushed.fill(Vec3A::ZERO);
        self.eased.fill(Vec3A::ZERO);
        let [moves, rests] = WEAK_PULL;
        let weak = moves + (rests - moves) * smooth((1.0 - self.stirred) / SETTLES);
        for k in 0..self.place.len() {
            let held = pattern.cut.held[k];
            if held >= 1.0 {
                self.place[k] = self.target[k];
                continue;
            }
            let p = self.place[k];
            let mut v = self.speed[k] + fall;
            let wind = if still {
                Vec3A::ZERO
            } else {
                self.air.at(out(p)).into()
            };
            let against = v - wind;
            let face = against.dot(self.normal[k]);
            let slow = 1.0 / (1.0 + wool.drag * face.abs() * TICK);
            v += self.normal[k] * (face * (slow - 1.0));
            // Air that slides along the cloth takes a tenth as much.
            let along = 0.1 * wool.drag * against.length() * TICK;
            v -= (v - wind) * (along / (1.0 + along));
            let own = self.own[k];
            v = own + limit(v - own, FASTEST);
            self.speed[k] = v;
            let mut next = p + v * TICK;
            if held > 0.0 {
                let pull = 1.0 - (-PULL * TICK * held / (1.0 - held)).exp();
                let way = (self.target[k] - next) * pull;
                next += if held < WEAK {
                    limit(way, weak * held * TICK * TICK)
                } else {
                    way
                };
            }
            self.place[k] = next;
        }
    }

    /// Brings a skirt down that a gust or a fast turn folded up. Cloth that lies folded on the
    /// hips stays there, because the ring of cloth is tight and does not slide over them.
    fn turn_back(&mut self, pattern: &Pattern, floor: f32) {
        let cut = &pattern.cut;
        let stands = self.stands();
        for g in 0..cut.hangs.len() {
            let own = usize::from(cut.first[g])..usize::from(cut.first[g + 1]);
            let up = self.waist(pattern, g).filter(|_| stands);
            let up = up.map(|(_, up)| up);
            let (mut some, mut stay, mut count, mut fast) = (false, 0.0, 0.0, 0.0f32);
            let mut back = self.back[g];
            for k in own.clone().filter(|&k| cut.held[k] < 1.0) {
                let folded = up.is_some_and(|up| self.folded_up(pattern, k, up, floor));
                self.folded[k] = if folded { self.folded[k] + TICK } else { 0.0 };
                some |= folded;
                stay += f32::from(u8::from(self.folded[k] > back.waits));
                count += 1.0;
                fast = fast.max((self.gone[k] / TICK - self.own[k]).length());
            }
            if back.left > 0.0 {
                back.left -= TICK;
                if fast < ARRIVED && back.left < FALLS - STARTS {
                    back.left = 0.0;
                }
                // All of it goes back to its pose, where no part of it is caught in a fold.
                for k in own.filter(|&k| cut.held[k] < 1.0) {
                    let way = self.target[k] - self.start[k];
                    self.place[k] = self.start[k] + limit(way, BACK * TICK);
                }
            } else if stay > MANY * count && (self.stirs || self.stirred > WAKES * 0.7) {
                // The cloth of a body that stands perfectly still comes to rest, and nothing
                // wakes it up again.
                let wakes = if self.stirs {
                    WAKES
                } else {
                    WAKES.min((LATEST - self.caught) / CALMS)
                };
                self.stirred = self.stirred.max(wakes);
                self.folded[own].fill(0.0);
                back = Back {
                    left: FALLS,
                    waits: AGAIN * back.waits,
                    open: 0.0,
                };
            } else {
                back.open = if some { 0.0 } else { back.open + TICK };
                if back.open > OVER {
                    back.waits = OVER;
                }
            }
            self.back[g] = back;
        }
    }

    /// Whether a point of a skirt lies much higher than the bones would carry it, and close to
    /// the place where the skirt hangs from. The skirt of a character who sits or kneels lies
    /// high too, but it is spread out over the thighs or lies on the floor.
    fn folded_up(&self, pattern: &Pattern, k: usize, up: Vec3A, floor: f32) -> bool {
        let long = pattern.hang[k];
        let root = self.target[usize::from(pattern.cut.root[k])];
        let mut usual = self.target[k];
        usual.z = usual.z.max(floor);
        (self.place[k] - usual).dot(up) > HIGH * long
            && self.place[k].distance(root) < NEAR_ROOT * long
    }

    /// The middle of the held row of a skirt, and the way up along the body there. None for
    /// other cloth, and for a body that lies or is upside down.
    pub(super) fn waist(&self, pattern: &Pattern, guide: usize) -> Option<(Vec3A, Vec3A)> {
        let cut = &pattern.cut;
        if !cut.skirt[guide] {
            return None;
        }
        let (mut up, mut waist, mut count) = (Vec3A::ZERO, Vec3A::ZERO, 0.0f32);
        for k in usize::from(cut.first[guide])..usize::from(cut.first[guide + 1]) {
            if cut.held[k] >= 1.0 {
                up += self.borne[k] * Vec3A::Z;
                waist += self.target[k];
                count += 1.0;
            }
        }
        (count > 0.0 && up.z >= UPRIGHT * count).then(|| (waist / count, up / count))
    }

    /// Whether the cloth around a guide point is turned inside out against the pose.
    pub(super) fn turned_over(&self, pattern: &Pattern, k: usize) -> bool {
        self.normal[k].dot(self.borne[k] * pattern.guide_normal[k]) < 0.0
    }

    /// Works out the skin near the cloth, and for each guide point the group
    /// of skin points next to it on each limb.
    fn body(&mut self, pattern: &Pattern) {
        let cut = &pattern.cut;
        let mut fastest = self.felt.speed.length();
        for (at, joints) in pattern.axes.iter().enumerate() {
            let now = line(joints, |bone, rest| {
                self.bones[usize::from(bone)].transform_point3a(rest)
            });
            let went = self.axes[at]
                .iter()
                .zip(&now)
                .map(|(a, b)| a.distance_squared(*b))
                .fold(0.0, f32::max);
            fastest = fastest.max(went.sqrt() / TICK);
            self.lines[at] = pieces(&self.axes[at], &now, &self.ride);
            self.axes[at] = now;
        }
        self.swings = [self.swings[1], Swing::of(&self.lines)];
        self.creases = std::array::from_fn(|arm| Crease::of(&self.axes[arm]));
        // Four guide points at a time.
        let rows = self.place.len().div_ceil(4);
        let row = |at: usize| -> [f32x4; 4] {
            let get = |k: usize| {
                self.place
                    .get(4 * at + k)
                    .map_or(Vec4::splat(AWAY), |p| p.extend(0.0))
            };
            f32x4::transpose(std::array::from_fn(|k| f32x4::new(get(k).to_array())))
        };
        let mut places = std::mem::take(&mut self.rows);
        places.clear();
        places.extend((0..rows).map(row));
        let mut best = std::mem::take(&mut self.best);
        best.clear();
        best.resize(rows, [Beside::default(); LIMBS]);
        widen(&self.bones, &mut self.wide);
        for (g, (middle, all)) in cut.skin.groups.iter().enumerate() {
            let m = usize::from(*middle);
            let load = pattern.skin_load.matrix(m, &self.bones);
            let place = load.transform_point3a(pattern.skin.place[m]);
            let limb = usize::from(cut.skin.limb[m]);
            let was = self.awake[g] != 0;
            if was {
                let went = std::mem::replace(&mut self.middles[g], place).distance(place);
                fastest = fastest.max(went / TICK);
            } else {
                self.middles[g] = place;
            }
            let size = f32x4::splat(pattern.group_size[g]);
            let [x, y, z] = [place.x, place.y, place.z].map(f32x4::splat);
            let number = f32x4::splat(g as f32);
            let own_row = f32x4::splat(f32::from_bits(1 << self.nearby.row(g, limb)));
            let mut near = false;
            for ((p, reach), best) in places.iter().zip(&pattern.guide_reach).zip(&mut best) {
                let far = dot(
                    [p[0] - x, p[1] - y, p[2] - z],
                    [p[0] - x, p[1] - y, p[2] - z],
                )
                .sqrt();
                let gap = far - size - *reach;
                let close = gap.simd_lt(f32x4::splat(NEAR));
                let best = &mut best[limb];
                best.gap = best.gap.fast_min(gap);
                if close.any() {
                    near = true;
                    best.rows |= close & own_row;
                    let better = close & far.simd_lt(best.far);
                    best.far = better.select(far, best.far);
                    best.group = better.select(number, best.group);
                }
            }
            self.awake[g] = u32::from(near);
            if near && !was {
                // Nothing that was known about it counts any more.
                self.skin.bent[g].iter_mut().for_each(|bent| *bent += 1.0);
            }
            if near {
                let turn = orthogonal(load.matrix3);
                self.skin.back[g] = turn.transpose();
                let carry = |row: usize| pattern.skin_rows.carry(row, &self.wide);
                self.nearby
                    .put(g, turn, was, carry, |ids, [place, normal, slid]| {
                        spread(&mut self.skin.place, ids, place);
                        spread(&mut self.skin.normal, ids, normal);
                        spread(&mut self.slid, ids, slid);
                    });
                self.nearby.slide(g, self.slid[m]);
            } else if was {
                self.nearby.leave(g);
                for &k in all {
                    self.skin.place[usize::from(k)] = Vec3A::splat(AWAY);
                    self.slid[usize::from(k)] = Vec3A::ZERO;
                }
            }
        }
        self.bent = false;
        if !self.is_quick() {
            self.bend_skin(pattern);
        }
        for (k, beside) in self.beside.iter_mut().enumerate() {
            for (limb, beside) in beside.iter_mut().enumerate() {
                let best = &best[k / 4][limb];
                let group = best.group.to_array()[k % 4];
                let gap = best.gap.to_array()[k % 4] - HOLLOW;
                let rows = best.rows.to_array()[k % 4].to_bits();
                self.room[k][limb] = Room { gap, rows };
                if group < 0.0 {
                    *beside = NONE;
                    continue;
                }
                *beside = cut.skin.groups[group as usize].0;
            }
        }
        self.best = best;
        self.rows = places;
        let stir = if self.air.is_still() {
            (fastest / STIRS).min(1.0)
        } else {
            1.0
        };
        // The bones of a body that stands still move by the rounding of their numbers.
        let stir = if stir < 0.01 { 0.0 } else { stir };
        self.stirs = stir > 0.0;
        self.stirred = stir.max(self.stirred - TICK / CALMS);
        self.caught = if stir >= 1.0 { 0.0 } else { self.caught + TICK };
    }

    /// Notes how the groups of the skin moved against each other since the last time. Only a
    /// step that looks for the skin needs this.
    pub(super) fn bend_skin(&mut self, pattern: &Pattern) {
        if std::mem::replace(&mut self.bent, true) {
            return;
        }
        if self.lay.0.len() == self.middles.len() {
            bend(
                &pattern.cut.skin,
                &pattern.group_size,
                &self.awake,
                (&self.lay.0, &self.lay.1),
                (&self.middles, &self.skin.back),
                &mut self.skin.bent,
            );
        }
        self.lay.0.clone_from(&self.middles);
        self.lay.1.clone_from(&self.skin.back);
    }

    /// Finds how the cloth around each guide point has turned.
    pub(super) fn turns(&mut self, pattern: &Pattern) {
        turns(
            pattern,
            &self.place,
            &self.borne,
            (&mut self.normal, &mut self.turn, &mut self.spin),
            smooth(2.0 * self.stirred),
        );
        let mut off = std::mem::take(&mut self.seams);
        off.resize(pattern.cut.sample_seams, Vec3A::ZERO);
        seams(pattern, &self.bones, (&self.spin, &self.place), &mut off);
        self.seams = off;
        // The drawn cloth between two guide points that are turned against each
        // other is an arc. It needs more length than the straight edge below it, so
        // the edge gets shorter.
        self.short.clear();
        self.short.extend(
            pattern
                .cut
                .fours
                .iter()
                .zip(&pattern.fours)
                .map(|(four, rest)| {
                    let bend = f32x4::new(four.pairs.map(|k| {
                        let Some(edge) = pattern.cut.edges.get(usize::from(k)) else {
                            return 0.0;
                        };
                        let (a, b) = (usize::from(edge.a), usize::from(edge.b));
                        let way = pattern.guide[b] - pattern.guide[a];
                        (self.spin[a].0 * way - self.spin[b].0 * way).length_squared() * 0.25
                    }));
                    let rest = *rest * *rest;
                    (rest - bend).fast_max(rest * f32x4::splat(0.2)).sqrt()
                }),
        );
    }

    /// The part of a sample's place that its guide points do not move in this step, and
    /// how they turn its normal.
    #[inline]
    pub(super) fn hold(&self, pattern: &Pattern, s: usize) -> (Vec3A, Vec3A) {
        let own = &pattern.sample_rest[s];
        let (turn, way) = own.turned(&self.spin, |(turn, way)| (turn, *way));
        let offset = turn * own.hung + way;
        (
            offset + held_on(own, &pattern.cut.sample_seam[s], &self.seams),
            turn * own.normal,
        )
    }

    /// How far this step trusts what the last one found.
    pub(super) fn trust(&self) -> Trust {
        if self.is_quick() { QUICK } else { EXACT }
    }

    /// Whether this step goes on with what the last one found.
    pub(super) fn is_quick(&self) -> bool {
        self.clock % EVERY != EVERY - 1
    }

    /// Finds every surface that the samples of a guide may meet in this step.
    fn touch(&mut self, pattern: &Pattern, part: &Part, floor: f32) {
        let cut = &pattern.cut;
        let over = &cut.over[usize::from(part.guide)];
        let thick = cut.thickness[usize::from(part.guide)];
        let ground = floor + thick + 0.002;
        let waist = self.waist(pattern, usize::from(part.guide));
        self.find_roof(pattern, part, waist);
        let rods: Vec<Rods> = self.capsules.chunks(4).map(Rods::of).collect();
        let skirt = cut.skirt[usize::from(part.guide)];
        let any_bent = skirt && (3..LIMBS).any(|limb| self.is_bent(limb));
        if skirt && !any_bent {
            self.found_beyond[part.samples.clone()].fill(Found::NOTHING);
        }
        let (trust, quick) = (self.trust(), self.is_quick());
        let rules = pattern.rules[usize::from(part.guide)];
        let web = if skirt && rules.web {
            if self.caught > web::STAYS {
                self.near_web[part.samples.clone()].fill(web::Near::NOTHING);
                None
            } else {
                Web::of(&self.lines)
            }
        } else {
            None
        };
        if skirt && rules.arm && !quick {
            self.turned[usize::from(part.guide)] = self.is_turned(pattern, part);
        }
        if skirt && rules.hilt && !rods.is_empty() {
            self.find_over(pattern, part, &rods);
        }
        let props = self.props_of(pattern, usize::from(part.guide));
        let mut arms = std::mem::take(&mut self.kept_arms[usize::from(part.guide)]);
        if quick {
            arms.iter_mut().for_each(|arm| {
                let slid = self.slid[usize::from(arm.point)];
                arm.contact.plane += slid.dot(arm.contact.normal);
            });
        } else {
            arms.clear();
            std::mem::swap(&mut arms, &mut self.kept_arms[usize::from(part.guide)]);
        }
        let mut arms_left = &arms[..];
        self.behind.clear();
        self.behind.resize(self.place.len(), f32::NAN);
        for s in part.samples.clone() {
            let sample = &cut.samples[s];
            let (offset, normal) = self.hold(pattern, s);
            self.offsets[s] = offset;
            if part.faces {
                self.cloth.normal[s] = unit(normal) * sample.outer;
            }
            let p = offset + pattern.sample_rest[s].sum(|k| self.place[k]);
            let stiff = pattern.sample_free[s];
            if stiff < 0.02 {
                // The body carries this sample. Only the drawn points around
                // it need the skin next to it.
                let near = self.beside[usize::from(sample.main)];
                for (seed, middle) in self.seeds[s].iter_mut().zip(near) {
                    let start = if middle == NONE || *seed == NONE {
                        middle
                    } else {
                        *seed
                    };
                    *seed = start;
                    if start != NONE {
                        *seed = walk(&cut.skin.near, &self.skin.place, start, p, 12);
                    }
                }
                let outer =
                    self.normal[usize::from(sample.main)] * cut.outward[usize::from(part.guide)];
                self.ways[s] = [outer.into(); LIMBS];
                self.cloth.place[s] = p;
                continue;
            }
            let was = self.cloth.place[s];
            let base = Contact {
                normal: Vec3A::Z,
                from: was,
                sample: s as u32,
                scale: (1.0 / stiff).min(4.0),
                plane: 0.0,
                // Cloth that is laid out slides to its place.
                grip: if self.haste > 1.0 {
                    0.0
                } else {
                    self.wool.grip
                },
                outer: if part.faces {
                    self.cloth.normal[s]
                } else {
                    self.normal[usize::from(sample.main)] * cut.outward[usize::from(part.guide)]
                },
                yields: false,
                limb: LIMBS as u8,
                firm: false,
                eases: 0.0,
            };
            if let Some(web) = &web {
                let front = cut.front[usize::from(sample.main)];
                self.touch_web(web, (s, thick, front), (was, p), &base);
            }
            let first = self.contacts.len();
            self.ceded[s] = [0.0; LIMBS];
            self.gave[s] = Vec3A::ZERO;
            let arm = cut.arm[usize::from(part.guide)];
            let near = self.beside[usize::from(sample.main)];
            let guide = usize::from(part.guide);
            while arms_left
                .first()
                .is_some_and(|arm| arm.contact.sample < s as u32)
            {
                arms_left = &arms_left[1..];
            }
            // The roof can push a sample several centimetres down in this step. So the body is
            // searched on the way down to the roof, and not where the sample is above it.
            let main = usize::from(sample.main);
            let roof = (waist.filter(|_| self.below_roof[main] < 0.0))
                .and_then(|waist| self.touch_roof(pattern, waist, p, &base));
            let down = roof.map_or(0.0, |roof| roof.plane - p.dot(roof.normal));
            let p = match roof {
                Some(roof) if down > SLACK => p + roof.normal * down,
                _ => p,
            };
            self.sample_free[s] = p;
            // The limbs that are too far away, one bit for each.
            let (rooms, slack) = (&pattern.sample_room[s], self.slack[s]);
            let mut far_away = 0u32;
            for (limb, (own, room)) in self.room[main].iter().zip(rooms).enumerate() {
                far_away |= u32::from(own.gap > room + slack) << limb;
            }
            for (limb, &middle) in near.iter().enumerate() {
                if middle == NONE || !self.wool.on_body {
                    self.seeds[s][limb] = NONE;
                    self.ways[s][limb] = Vec3::ZERO;
                    continue;
                }
                if far_away & (1 << limb) != 0 {
                    self.ways[s][limb] = Vec3::ZERO;
                    continue;
                }
                let touches = rooms[limb] + slack;
                let found = self.found[s][limb];
                let mut seen = found.seen_with(&self.skin, p, touches, &trust);
                let presses = self.presses(pattern, guide, limb);
                if quick {
                    // The step between two searches takes the arms that the last one found. And
                    // a limb that was away is still away when it does not touch the sample.
                    if presses && !matches!(seen, Seen::Away) {
                        let own = |arm: &&Arm| arm.contact.sample == s as u32;
                        while let Some(arm) = arms_left.first().filter(own) {
                            arms_left = &arms_left[1..];
                            let slid = self.slid[usize::from(arm.point)];
                            let outer = base.outer;
                            let contact = Contact {
                                from: was + slid,
                                outer,
                                ..arm.contact
                            };
                            self.ceded[s][usize::from(contact.limb)] = arm.ceded;
                            self.contacts
                                .push(contact.gently(self.wool.out * self.haste));
                        }
                        continue;
                    }
                    if matches!(seen, Seen::Lost) && found.is_away() {
                        let room = pattern.sample_room[s][limb] + BARELY;
                        seen = found.seen_with(&self.skin, p, room, &trust);
                    }
                }
                if let Seen::Perhaps(far, normal) = seen {
                    let near = self.near(pattern, s, limb);
                    let k = usize::from(self.nearby.next_to(near, found.point, p));
                    let own = usize::from(found.point);
                    let reach = cut.skin.reach[own];
                    let gap = self.skin.place[k].distance_squared(self.skin.place[own]);
                    seen = if gap < reach * reach {
                        Seen::At(far, normal)
                    } else {
                        Seen::Lost
                    };
                }
                // An arm presses the skirt toward the body and not away from itself, and only a
                // search finds that way. A fast hand arrives in any step.
                if presses && matches!(seen, Seen::At(far, _) if far <= touches) {
                    seen = Seen::Lost;
                }
                if let Seen::Away = seen {
                    self.ways[s][limb] = Vec3::ZERO;
                    continue;
                }
                // The side of the limb turns with the limb.
                if self.ways[s][limb] != Vec3::ZERO
                    && let Some(way) = found.way_out(&self.skin)
                {
                    self.ways[s][limb] = way.into();
                }
                if let Seen::At(far, normal) = seen {
                    // A limb that was out of reach for a moment has no first point any more, and
                    // the other searches of this step need one.
                    if self.seeds[s][limb] == NONE {
                        self.seeds[s][limb] = found.point;
                    }
                    let mut room = pattern.sample_room[s][limb];
                    if far <= touches {
                        if limb == arm {
                            room -= CREASED * self.creases[limb - 1].at(p);
                        }
                        let contact = Contact {
                            normal,
                            from: was + self.slid[usize::from(found.point)],
                            plane: p.dot(normal) - far + room,
                            limb: limb as u8,
                            firm: pattern.skin_firm[usize::from(found.point)],
                            yields: limb != arm && (arm < LIMBS || matches!(limb, 1 | 2)),
                            ..base
                        };
                        self.contacts
                            .push(contact.gently(self.wool.out * self.haste));
                    }
                    continue;
                }
                self.found[s][limb] = Found::NOTHING;
                if limb == arm {
                    self.touch_own_arm(pattern, s, limb, middle, was, p, &base);
                } else {
                    // Next to the seam of a sleeve, the arm itself lies against the
                    // trunk, and the cloth between them has no room.
                    let near_seam = arm < LIMBS && pattern.prime[sample.prime as usize].loose < 0.5;
                    if near_seam {
                        self.ways[s][limb] = Vec3::ZERO;
                        continue;
                    }
                    let yields = arm < LIMBS || matches!(limb, 1 | 2);
                    self.touch_limb(
                        pattern,
                        s,
                        limb,
                        middle,
                        was,
                        p,
                        &Contact { yields, ..base },
                    );
                }
            }
            if arm < LIMBS && near[arm] != NONE && self.wool.on_body {
                self.touch_other_half(pattern, s, arm, was, p, &base);
            }
            if any_bent && self.wool.on_body {
                self.touch_bent_leg(pattern, s, first, was, p, &base);
            }
            for (at, &lower) in over.iter().enumerate() {
                if !self.wool.on_cloth {
                    break;
                }
                let slot = part.below + (s - part.samples.start) * over.len() + at;
                self.touch_cloth(
                    pattern,
                    s,
                    slot,
                    lower,
                    was,
                    p,
                    &Contact {
                        yields: arm < LIMBS,
                        ..base
                    },
                );
            }
            self.contacts.extend(roof);
            // A body that lies on the floor presses its cloth into it.
            if p.z < ground + SLACK {
                let floor = Contact {
                    plane: ground,
                    yields: true,
                    ..base
                };
                self.contacts.push(floor.gently(self.wool.out * self.haste));
            }
            // An arm or a weapon presses the skirt against the body. Cloth that is pinched there
            // slides. With friction, each swing of the arm would lift it a little, the
            // body would hold it there, and the skirt would climb up.
            let mut pinched = skirt
                && self.contacts[first..]
                    .iter()
                    .any(|c| matches!(c.limb, 1 | 2));
            if !self.capsules.is_empty() {
                let before = self.contacts.len();
                self.touch_props(pattern, (s, &props), (&rods, was, p), &base);
                pinched |= skirt && self.contacts.len() > before;
            }
            if pinched {
                self.contacts[first..]
                    .iter_mut()
                    .for_each(|contact| contact.grip = 0.0);
            }
            // The heel of a character who sits on it sinks into the thigh and the seat, and the
            // skirt between them stays outside of the boot.
            if skirt && self.contacts[first..].iter().any(|contact| contact.firm) {
                for contact in &mut self.contacts[first..] {
                    contact.yields |= !contact.firm && matches!(contact.limb, 0 | 3 | 4);
                }
            }
            if skirt {
                belong(base.outer, &mut self.contacts[first..]);
            }
            if self.contacts.len() > first + 1 {
                self.gave[s] = make_room(p, &mut self.contacts[first..], &mut self.ceded[s]);
            }
        }
        if quick {
            self.kept_arms[usize::from(part.guide)] = arms;
        }
    }

    /// Looks again where the passes hauled a sample farther than its contacts were looked for.
    /// When the body suddenly gets faster, the belt pulls the skirt after it by several
    /// centimetres in one step, and the skirt could land inside a thigh that was far away.
    /// The answer is whether a limb is there.
    fn catch(&mut self, pattern: &Pattern, part: &Part) -> bool {
        let cut = &pattern.cut;
        let guide = usize::from(part.guide);
        if !self.wool.on_body || cut.arm[guide] < LIMBS {
            return false;
        }
        let trust = self.trust();
        let first = self.contacts.len();
        let mut meets = false;
        for s in part.samples.clone() {
            let stiff = pattern.sample_free[s];
            let p = self.offsets[s] + pattern.sample_rest[s].sum(|k| self.place[k]);
            let hauled = p.distance(self.sample_free[s]);
            if stiff < 0.02 || hauled <= self.slack[s] {
                continue;
            }
            let main = usize::from(cut.samples[s].main);
            for limb in [0, 3, 4] {
                let middle = self.beside[main][limb];
                let room = pattern.sample_room[s][limb];
                if middle == NONE
                    || self.room[main][limb].gap > room + hauled
                    || matches!(
                        self.found[s][limb].seen_with(&self.skin, p, room, &trust),
                        Seen::Away
                    )
                    || (self.contacts[..first].iter())
                        .any(|c| c.sample as usize == s && usize::from(c.limb) == limb)
                {
                    continue;
                }
                let was = self.cloth.place[s];
                let base = Contact {
                    normal: Vec3A::Z,
                    from: was,
                    sample: s as u32,
                    scale: (1.0 / stiff).min(4.0),
                    plane: 0.0,
                    grip: self.wool.grip,
                    outer: if part.faces {
                        self.cloth.normal[s]
                    } else {
                        self.normal[main] * cut.outward[guide]
                    },
                    yields: false,
                    limb: LIMBS as u8,
                    firm: false,
                    eases: 0.0,
                };
                let before = self.contacts.len();
                self.found[s][limb] = Found::NOTHING;
                self.touch_limb(pattern, s, limb, middle, was, p, &base);
                meets |= (self.contacts[before..].iter())
                    .any(|contact| contact.plane - p.dot(contact.normal) > 0.001);
            }
        }
        meets
    }

    /// The limb, and the rows of boxes around its skin that are close to a sample.
    pub(super) fn near(&self, pattern: &Pattern, s: usize, limb: usize) -> (usize, u32) {
        let main = usize::from(pattern.cut.samples[s].main);
        (limb, self.room[main][limb].rows)
    }

    /// Finds the skin of one limb below a sample.  The sample goes from `was`
    /// to `p` in this step.
    #[allow(clippy::too_many_arguments)]
    fn touch_limb(
        &mut self,
        pattern: &Pattern,
        s: usize,
        limb: usize,
        middle: u16,
        was: Vec3A,
        p: Vec3A,
        base: &Contact,
    ) {
        /// A sample that is less deep in the skin than this counts as outside, in metres. The
        /// second depth is for a sample that touched this side of the limb in the last step.
        const STARTS_IN: [f32; 2] = [0.003, 0.025];
        let skin = &pattern.cut.skin;
        let near = self.near(pattern, s, limb);
        let room = pattern.sample_room[s][limb];
        let touches = room + self.slack[s];
        let mut way = Vec3A::from(self.ways[s][limb]);
        let mut seed = self.seeds[s][limb];
        // Most samples are far from the limb, and then its groups tell enough.
        if seed == NONE || self.skin.place[usize::from(seed)].x > 0.5 * AWAY {
            (seed, way) = (middle, Vec3A::ZERO);
        }
        let nearest = if way != Vec3A::ZERO {
            None
        } else {
            let body = (&self.skin, &self.slid[..], &skin.reach[..]);
            match self.nearby.look(near, (was, p), touches, body, seed) {
                Look::Apart(point, clear) => {
                    self.found[s][limb] = Found::away(&self.skin, point, p, clear.min(0.8 * NEAR));
                    self.seeds[s][limb] = point;
                    return;
                }
                Look::Near(k) => Some((k, usize::from(k))),
            }
        };
        let mut touched = Vec3A::ZERO;
        let mut clear = 0.0;
        // An arm lies outside of a skirt, so the way out of it leads to the body. The legs
        // lie inside, so the way out of them leads away from the body. It may go a little
        // to the wrong side in a fold.
        let guide = usize::from(pattern.cut.samples[s].guide);
        let bed = (self.presses(pattern, guide, limb)).then(|| self.bed(pattern, s, p));
        let mut side = if let Some(bed) = &bed {
            Facing {
                way: bed.way,
                least: FACES,
                hem: f32::MIN,
                top: f32::MAX,
            }
        } else if pattern.cut.encloses(guide, limb) && !self.flipped(pattern, s) {
            Facing {
                way: base.outer,
                least: -0.3,
                hem: pattern.hem[guide],
                top: pattern.top[guide],
            }
        } else {
            Facing::ANY
        };
        // Folded cloth can lie on the body with its outer side. So the side of the cloth tells
        // only where a sample belongs that is in the limb already. One that starts the step
        // outside of the skin stays there.
        if bed.is_none() && !side.any() {
            let (k, inside) = match nearest {
                Some((k, _)) => (k, STARTS_IN[0]),
                None => (seed, STARTS_IN[1]),
            };
            let own = usize::from(k);
            let normal = self.skin.normal[own];
            if side.wrong(pattern, k, normal) > 0.0 {
                let gap = was + self.slid[own] - self.skin.place[own];
                let reach = skin.reach[own];
                if below(gap, normal, touches + 0.02, BELOW * reach)
                    && pattern
                        .height(&self.skin, guide, own, gap + self.skin.place[own])
                        .0
                        > -inside
                {
                    (seed, side) = (k, Facing::ANY);
                }
            }
        }
        if way != Vec3A::ZERO && side.wrong(pattern, seed, way) > 0.0 {
            way = Vec3A::ZERO;
        }
        // The path of the sample as the skin next to it sees it. A foot that swings moves much
        // faster than the shin above it.
        let last = match nearest {
            _ if way != Vec3A::ZERO => seed,
            Some((k, own))
                if side.any() || side.wrong(pattern, k, self.skin.normal[own]) <= 0.0 =>
            {
                k
            }
            _ => self.nearby.nearest(near, side, seed, p),
        };
        let from = was + self.slid[usize::from(last)];
        let path = p - from;
        let long = path.length();
        let pieces = ((long / PIECE).ceil() as u32).clamp(1, 6);
        for piece in 1..=pieces {
            let q = if piece == pieces {
                p
            } else {
                from + path * (piece as f32 / pieces as f32)
            };
            seed = if way == Vec3A::ZERO && piece == pieces {
                last
            } else if way == Vec3A::ZERO {
                self.nearby.nearest(near, side, seed, q)
            } else {
                walk_side(&skin.near, &self.skin, seed, q, way)
            };
            let k = usize::from(seed);
            let gap = q - self.skin.place[k];
            clear = 0.0;
            if !below(
                gap,
                self.skin.normal[k],
                touches + 0.02,
                BELOW * skin.reach[k],
            ) {
                way = Vec3A::ZERO;
                clear = at_least(gap.length(), skin.reach[k]);
                if clear < 0.6 * NEAR && gap.dot(self.skin.normal[k]) > 0.0 {
                    let (far, _) = pattern.height(&self.skin, guide, k, q);
                    clear = clear.max(0.8 * far);
                }
                clear = clear.min(0.8 * NEAR);
                continue;
            }
            // The search may end on the wrong side of the body. A sample that touched the limb
            // before keeps its side, however deep it lies now.
            let deepest = match side.any() {
                true => pattern.skin_deep[k],
                false => 2.0 * pattern.skin_deep[k],
            };
            if way == Vec3A::ZERO && -gap.dot(self.skin.normal[k]) > deepest {
                seed = middle;
                continue;
            }
            let (far, normal) = pattern.height(&self.skin, guide, k, q);
            let normal =
                (normal + side.way * side.wrong(pattern, seed, normal)).normalize_or(side.way);
            if far > touches {
                if piece == pieces {
                    self.found[s][limb] = Found::new(&self.skin, seed, p, (far, normal));
                }
                clear = (0.8 * far).min(0.8 * NEAR);
                way = Vec3A::ZERO;
                continue;
            }
            way = normal;
            touched = normal;
            // The sample may come out of a limb again at the far side, so the
            // first surface on its way counts.
            if far < room || piece == pieces {
                if let Some(bed) = &bed {
                    let out = q.dot(bed.way) + (room - far) / normal.dot(bed.way).max(FACES);
                    let here = p.dot(bed.way);
                    let most = here + self.give_way(pattern, s, out - here, bed.left);
                    let ceded = (out - most).max(0.0);
                    self.ceded[s][limb] = ceded;
                    let contact = Contact {
                        normal: bed.way,
                        from: was + self.slid[k],
                        plane: most,
                        limb: limb as u8,
                        ..*base
                    };
                    self.kept_arms[guide].push(Arm {
                        point: seed,
                        ceded,
                        contact,
                    });
                    self.contacts
                        .push(contact.gently(self.wool.out * self.haste));
                    break;
                }
                if piece == pieces {
                    self.found[s][limb] = Found::new(&self.skin, seed, p, (far, normal));
                }
                self.contacts.push(
                    Contact {
                        normal,
                        from: was + self.slid[k],
                        plane: q.dot(normal) - far + room,
                        limb: limb as u8,
                        firm: pattern.skin_firm[k],
                        ..*base
                    }
                    .gently(self.wool.out * self.haste),
                );
                break;
            }
        }
        if clear > 0.0 && self.found[s][limb].point == NONE {
            self.found[s][limb] = Found::away(&self.skin, seed, p, clear);
        }
        self.seeds[s][limb] = seed;
        self.ways[s][limb] = touched.into();
    }

    /// Finds how far the cloth around each guide point is below the roof at least.
    fn find_roof(&mut self, pattern: &Pattern, part: &Part, waist: Option<(Vec3A, Vec3A)>) {
        /// The cloth reaches a little farther than at rest, by this factor and this length in
        /// metres.
        const WIDER: f32 = 1.1;
        const SPARE: f32 = 0.01;
        let cut = &pattern.cut;
        let guide = usize::from(part.guide);
        self.below_roof.resize(self.place.len(), 0.0);
        let Some((waist, up)) = waist else {
            return;
        };
        let [sin, cos] = ROOF;
        let split = |p: Vec3A| {
            let way = p - waist;
            let high = way.dot(up);
            (high, (way - up * high).length())
        };
        for k in usize::from(cut.first[guide])..usize::from(cut.first[guide + 1]) {
            let (high, far) = split(self.place[k]);
            let (from, seam) = split(self.target[usize::from(cut.root[k])]);
            let over = (high - from - ABOVE + SINKS) * cos - (far - seam) * sin;
            let reach = pattern.guide_reach[k / 4].to_array()[k % 4];
            self.below_roof[k] = -over - reach * WIDER - SPARE - SLACK;
        }
    }

    /// Keeps a skirt from folding up over the belt that it hangs from.
    ///
    /// The ring of cloth around the hips is tight. When a kick or a jump throws it up over the
    /// waist, it does not come down again on its own, because it would have to get wider on the
    /// way. A real skirt has a stiff seam at the belt, and no part of it stays above. So each
    /// sample stays below a cone around the waist that opens upwards. A skirt that flies out in
    /// a turn does not reach it, and neither does the lap of a character who sits.
    fn touch_roof(
        &self,
        pattern: &Pattern,
        (waist, up): (Vec3A, Vec3A),
        p: Vec3A,
        base: &Contact,
    ) -> Option<Contact> {
        let main = usize::from(pattern.cut.samples[base.sample as usize].main);
        let split = |p: Vec3A| {
            let way = p - waist;
            let high = way.dot(up);
            (high, way - up * high)
        };
        let ((high, way), (from, seam)) = (
            split(p),
            split(self.target[usize::from(pattern.cut.root[main])]),
        );
        let [sin, cos] = ROOF;
        // The first row of the cloth must not lie level on the belt, so the cone starts a
        // little below it for the cloth farther down.
        let sample = &pattern.cut.samples[base.sample as usize];
        let hangs = pattern.guide[usize::from(pattern.cut.root[main])].z
            - pattern.prime[sample.prime as usize].place.z;
        let sinks = (0.5 * hangs).clamp(0.0, SINKS);
        let far = way.length();
        // How far a place is above the cone.
        let above =
            |high: f32, far: f32| (high - from - ABOVE + sinks) * cos - (far - seam.length()) * sin;
        let over = above(high, far);
        if over < -SLACK || far < 1e-4 {
            return None;
        }
        // A thigh that is lifted higher than the cone takes the cloth along.
        let thighs = (self.lines[2..].iter().flatten())
            .map(|piece| {
                let lifted = smooth((piece.along.dot(up) + LIFTED) / LIFTED);
                let on = on_line(p, piece.now);
                let near = smooth((2.0 * THIGH + 0.02 - p.distance(on)) / (0.5 * THIGH));
                let (high, way) = split(on);
                lifted * near * (above(high, way.length()) + THIGH).max(0.0)
            })
            .fold(0.0, f32::max);
        let over = over - thighs;
        if over < -SLACK || far < 1e-4 {
            return None;
        }
        let normal = way * (sin / far) - up * cos;
        let roof = Contact {
            normal,
            plane: p.dot(normal) + over,
            grip: 0.0,
            // A thigh that is lifted higher than the cone takes the cloth along.
            yields: true,
            ..*base
        };
        Some(roof.gently(self.wool.out * self.haste))
    }

    /// Where a sample of a skirt goes when an arm or a weapon on the belt presses on it.
    ///
    /// The body tells this and not the cloth. The normal of crumpled cloth points anywhere,
    /// and the arm would push the skirt out to its front and to its back. The ring of cloth
    /// around the hips gets too narrow then, and it climbs up to the waist.
    fn bed(&self, pattern: &Pattern, s: usize, p: Vec3A) -> Bed {
        self.bed_at(pattern, s, usize::from(pattern.cut.samples[s].main), p)
    }

    /// How far an arm or a weapon that wants to push a sample by `push` toward the body may
    /// push it. `left` is the room behind the sample.
    ///
    /// Only the guide points move, and a sample between two of them has more room behind it
    /// than they have. Next to the belt, one of the two is held, and the other one goes twice
    /// as far as the sample. So none of them may go into the body for the sample either. The
    /// body would push it back, and the cloth between the two would climb up.
    fn give_way(&mut self, pattern: &Pattern, s: usize, push: f32, left: f32) -> f32 {
        let mut most = push.min(left);
        if most <= 0.0 {
            return most;
        }
        let own = &pattern.sample_rest[s];
        let scale = (1.0 / pattern.sample_free[s]).min(4.0);
        for (&k, &w) in own.links.iter().zip(&own.carry) {
            let k = usize::from(k);
            let gives = w * free(pattern.cut.held[k]) * scale;
            let nearest = pattern.guide_sample[k] as usize;
            if gives < 0.1 || nearest >= pattern.cut.samples.len() {
                continue;
            }
            if self.behind[k].is_nan() {
                self.behind[k] = self.bed_at(pattern, nearest, k, self.place[k]).left;
            }
            most = most.min(self.behind[k] / gives);
        }
        most
    }

    /// As `bed`, for a single place with the room of the sample `s`. `main` is the guide
    /// point next to it.
    fn bed_at(&self, pattern: &Pattern, s: usize, main: usize, p: Vec3A) -> Bed {
        let cut = &pattern.cut;
        let guide = usize::from(cut.samples[s].guide);
        let below = cut.below(guide, super::pattern::LAYER);
        let mut best: Option<(f32, Vec3A)> = None;
        for limb in (0..LIMBS).filter(|&limb| cut.encloses(guide, limb)) {
            let known = |&k: &u16| k != NONE && self.skin.place[usize::from(k)].x < 0.5 * AWAY;
            let starts = [self.seeds[s][limb], self.beside[main][limb]];
            let Some(start) = starts.into_iter().find(known) else {
                continue;
            };
            // No part of this limb is as close as the one that was found.
            let room = pattern.sample_room[s][limb];
            if best.is_some_and(|(left, _)| self.room[main][limb].gap - room > left.max(0.0)) {
                continue;
            }
            let most = best.map_or(AWAY, |(left, _)| left.max(0.0) + room);
            let found = &self.found[s][limb];
            let (k, (far, normal)) = match found.seen_with(&self.skin, p, most, &QUICK) {
                Seen::Away => continue,
                Seen::At(far, normal) | Seen::Perhaps(far, normal) => {
                    (usize::from(found.point), (far, normal))
                }
                Seen::Lost => {
                    let k = usize::from(walk(&cut.skin.near, &self.skin.place, start, p, 12));
                    (k, pattern.height(&self.skin, guide, k, p))
                }
            };
            if pattern.is_above(guide, k) {
                continue;
            }
            let left = far - room - below;
            if best.is_none_or(|(least, _)| left < least) {
                best = Some((left, normal));
            }
        }
        let inner = self.normal[main] * -cut.outward[guide];
        match best {
            Some((left, normal)) => Bed::of(-normal, left.max(0.0), inner),
            // The skirt flies far from the body.
            None => {
                let way = self.borne[main] * pattern.guide_normal[main] * -cut.outward[guide];
                Bed::of(way, f32::MAX, inner)
            }
        }
    }

    /// Whether a skirt is turned inside out around a sample. This happens when a turn of the
    /// body throws it up over the waist. The trunk is on its outer side then.
    fn flipped(&self, pattern: &Pattern, s: usize) -> bool {
        let cut = &pattern.cut;
        let k = usize::from(cut.samples[s].main);
        cut.skirt[usize::from(cut.samples[s].guide)] && self.turned_over(pattern, k)
    }

    /// Whether a flip or a fall has turned a skirt inside out over the waist.
    ///
    /// The whole skirt tells this. It is crumpled then, and single places of it face any way.
    fn is_turned(&self, pattern: &Pattern, part: &Part) -> bool {
        let all = part.samples.len();
        let turned = (part.samples.clone()).filter(|&s| self.flipped(pattern, s));
        // It counts as turned until five sixths of it hang again.
        let share = if self.turned[usize::from(part.guide)] {
            6
        } else {
            3
        };
        share * turned.count() > all
    }

    /// Whether an arm presses a loose part against the body, as beside a skirt that hangs. A
    /// skirt that is turned over the waist can lie on any side of an arm, so the arm is an
    /// obstacle like any other there.
    pub(super) fn presses(&self, pattern: &Pattern, guide: usize, limb: usize) -> bool {
        pattern.cut.stays_out(guide, limb) && !self.turned[guide]
    }

    /// Finds the other cloth below a sample.
    #[allow(clippy::too_many_arguments)]
    fn touch_cloth(
        &mut self,
        pattern: &Pattern,
        s: usize,
        slot: usize,
        lower: u16,
        was: Vec3A,
        p: Vec3A,
        base: &Contact,
    ) {
        let cut = &pattern.cut;
        let room = pattern.sample_layer[s];
        let found = self.found_below[slot];
        let seen = found.seen(&self.cloth, p, room + SLACK);
        // The lower cloth was so far away that it cannot be here yet.
        if let Seen::Away = seen {
            return;
        }
        if let Seen::At(far, normal) = seen {
            let contact = Contact {
                normal,
                from: was + self.sample_slid[usize::from(found.point)],
                plane: p.dot(normal) - far + room,
                grip: 0.6 * base.grip,
                ..*base
            };
            if far <= room + SLACK && !contact.wrong() {
                self.lies_on(&contact, found.point, room);
                self.contacts
                    .push(contact.gently(self.wool.out * ON_CLOTH * self.haste));
            }
            return;
        }
        let Some(own) = cut.parts.iter().find(|part| part.guide == lower) else {
            return;
        };
        let away = std::mem::replace(&mut self.found_below[slot], Found::NOTHING).is_away();
        let mut seed = self.below[slot];
        // The distance of a sample far away must be right, so the nearest one
        // of all is looked for.
        let turn = self.clock as usize + s;
        let lost = away && turn.is_multiple_of(4);
        if seed == NONE || lost || turn.is_multiple_of(16) {
            let far = |k: u16| self.cloth.place[usize::from(k)].distance_squared(p);
            let starts = own
                .beacons
                .iter()
                .copied()
                .chain([seed])
                .filter(|&k| k != NONE);
            match starts.min_by(|&a, &b| far(a).total_cmp(&far(b))) {
                Some(best) => seed = best,
                None => return,
            }
        }
        let path = p - (was + self.sample_slid[usize::from(seed)]);
        let pieces = ((path.length() / PIECE).ceil() as u32).clamp(1, 6);
        for piece in 1..=pieces {
            let q = p - path * (1.0 - piece as f32 / pieces as f32);
            seed = walk(&cut.sample_near, &self.cloth.place, seed, q, 16);
            let k = usize::from(seed);
            let way = q - self.cloth.place[k];
            let apart = cut.samples[k].apart;
            let reach = 1.55 * apart;
            if !below(way, self.cloth.normal[k], room + SLACK + 0.02, reach) {
                let far = way.length() - 0.7 * apart;
                if far > room + SLACK && piece == pieces {
                    self.found_below[slot] = Found::away(&self.cloth, seed, p, far);
                }
                continue;
            }
            let (far, normal) = measure(&self.cloth, &cut.sample_patch[k], reach, q);
            if far > room + SLACK || far < -THROUGH {
                if far > 0.0 && piece == pieces {
                    self.found_below[slot] = Found::new(&self.cloth, seed, p, (far, normal));
                }
                continue;
            }
            if cut.at_edge[k] && self.beyond(pattern, k, way) {
                continue;
            }
            if far < room || piece == pieces {
                let contact = Contact {
                    normal,
                    from: was + self.sample_slid[k],
                    plane: q.dot(normal) - far + room,
                    grip: 0.6 * base.grip,
                    ..*base
                };
                if piece == pieces {
                    self.found_below[slot] = Found::new(&self.cloth, seed, p, (far, normal));
                }
                if !contact.wrong() {
                    self.lies_on(&contact, seed, room);
                    self.contacts
                        .push(contact.gently(self.wool.out * ON_CLOTH * self.haste));
                }
                break;
            }
        }
        self.below[slot] = seed;
    }

    /// Keeps in mind that a sample lies on a sample of other cloth, for the frames before the
    /// next step. `room` is the distance that the contact keeps between the two.
    fn lies_on(&mut self, contact: &Contact, lower: u16, room: f32) {
        let below = self.cloth.place[usize::from(lower)];
        self.layers.push(Layer {
            upper: contact.sample as u16,
            lower,
            normal: contact.normal,
            height: below.dot(contact.normal) - contact.plane + room,
            room,
            scale: contact.scale,
        });
    }

    /// Finds the samples of the cloth below a guide that come close to it from the inside.
    /// The samples of the guide itself leave gaps between them, and a corner or a fold of
    /// the lower cloth would come out there.
    fn touch_corners(&mut self, pattern: &Pattern, part: &Part) {
        let cut = &pattern.cut;
        let guide = usize::from(part.guide);
        if cut.arm[guide] < LIMBS || !self.wool.on_cloth {
            return;
        }
        let mut slot = part.above;
        let over = cut.over[guide].iter().map(|&lower| (lower, false));
        let facing = cut.facing[guide].iter().map(|&other| (other, true));
        for (lower, faces) in over.chain(facing) {
            let Some(own) = cut.parts.iter().find(|part| part.guide == lower) else {
                continue;
            };
            // A skirt that is turned over the waist lies on any side of the other one.
            let hang = [part.guide, lower]
                .iter()
                .all(|&g| !self.turned[usize::from(g)]);
            for low in own.samples.clone() {
                let slot = slot + low - own.samples.start;
                if hang || !faces {
                    self.touch_corner(pattern, part, slot, low, faces);
                } else {
                    self.beneath[slot] = false;
                }
            }
            slot += own.samples.len();
        }
    }

    /// `faces` is for cloth that shows this guide its inner side.
    fn touch_corner(
        &mut self,
        pattern: &Pattern,
        part: &Part,
        slot: usize,
        low: usize,
        faces: bool,
    ) {
        let cut = &pattern.cut;
        let field = &self.cloth;
        let p = field.place[low];
        let room = cut.thickness[usize::from(part.guide)] + super::pattern::LAYER;
        let found = self.found_above[slot];
        let turn = self.clock as usize + low;
        // Another fold of the cloth above may have come closer than the one that was found, so
        // the nearest one of all is looked for now and then.
        let away = matches!(found.seen(field, p, room + SLACK), Seen::Away);
        if away && !turn.is_multiple_of(4) {
            return;
        }
        let far = |k: u16| field.place[usize::from(k)].distance_squared(p);
        let mut seed = found.point;
        if seed == NONE || away || turn.is_multiple_of(16) {
            let starts = part.beacons.iter().copied().chain([seed]);
            seed = (starts.filter(|&k| k != NONE))
                .min_by(|&a, &b| far(a).total_cmp(&far(b)))
                .unwrap_or(NONE);
            if seed == NONE {
                return;
            }
        }
        let seed = walk(&cut.sample_near, &field.place, seed, p, 16);
        let k = usize::from(seed);
        let way = p - field.place[k];
        let apart = cut.samples[k].apart;
        let (reach, away) = (1.55 * apart, way.length() - 0.7 * apart);
        self.found_above[slot] = Found::away(field, seed, p, away.max(0.0));
        let up = way.dot(field.normal[k]);
        let aside = way.length_squared() - up * up;
        let was_under = std::mem::replace(&mut self.beneath[slot], false);
        if aside > reach * reach {
            return;
        }
        // Only cloth that faces the same way belongs below it, and only as far as it reaches.
        // Cloth that was below it stays there when it turns over, or when it slides out at the
        // open edge.
        let same = field.normal[low].dot(field.normal[k]);
        // A panel gets its place inside of the other one only face to face. It keeps the place
        // when a leg throws both of them to the same side.
        let turned = if faces {
            same > if was_under { 0.5 } else { -0.3 }
        } else {
            same < 0.3
        };
        if turned && !was_under {
            return;
        }
        let (far, normal) = measure(field, &cut.sample_patch[k], reach, p);
        let beyond = cut.at_edge[k] && self.beyond(pattern, k, way);
        self.beneath[slot] = if faces && beyond {
            // Beside the open edge, two panels have no order.
            false
        } else if turned || beyond {
            was_under && far < RISEN
        } else {
            far < if was_under { THROUGH } else { 0.0 }
        };
        if turned && far.abs() >= RISEN {
            return;
        }
        if -far > room + SLACK {
            self.found_above[slot] = Found::away(field, seed, p, (-0.8 * far).min(0.8 * NEAR));
            return;
        }
        let stiff = pattern.sample_free[k];
        if far > THROUGH || stiff < 0.02 || beyond && !self.beneath[slot] {
            return;
        }
        let from = field.place[k];
        let contact = Contact {
            normal,
            from: from + self.sample_slid[low],
            sample: seed.into(),
            scale: (1.0 / stiff).min(4.0),
            plane: from.dot(normal) + far + room,
            grip: 0.0,
            outer: normal,
            yields: false,
            limb: LIMBS as u8,
            firm: false,
            eases: 0.0,
        };
        self.lies_on(&contact, low as u16, room);
        let speed = if faces { FACING } else { ON_CLOTH };
        self.contacts
            .push(contact.gently(self.wool.out * speed * self.haste));
    }

    /// Whether a place at the way `way` from the sample `k` lies beyond the
    /// open edge of its cloth.
    fn beyond(&self, pattern: &Pattern, k: usize, way: Vec3A) -> bool {
        let own = self.cloth.place[k];
        let (mut middle, mut count) = (Vec3A::ZERO, 0.0);
        for &near in pattern.cut.sample_near[k]
            .iter()
            .take_while(|&&near| near != NONE)
        {
            middle += self.cloth.place[usize::from(near)] - own;
            count += 1.0;
        }
        let normal = self.cloth.normal[k];
        let inner = middle / f32::max(count, 1.0);
        let inner = inner - normal * normal.dot(inner);
        let side = way - normal * normal.dot(way);
        -side.dot(inner) > 0.3 * pattern.cut.samples[k].apart * inner.length()
    }

    /// Finds the cloth of a skirt that lies over a weapon. A skirt that flies up in a jump comes
    /// down again over the hilt at the hip or in the hand. Most of the time a weapon lies outside
    /// of the skirt.
    fn find_over(&mut self, pattern: &Pattern, part: &Part, rods: &[Rods]) {
        let guide = usize::from(part.guide);
        let count = self.capsules.len();
        let mut votes = vec![[0u32; 2]; count];
        // The samples that have no side yet, with their weapon and the side where they lie.
        let mut open: Vec<(usize, usize, i8)> = Vec::new();
        for s in part.samples.clone() {
            let p = self.cloth.place[s];
            let sample = &pattern.cut.samples[s];
            let outer = self.normal[usize::from(sample.main)] * pattern.cut.outward[guide];
            for (first, rods) in rods.iter().enumerate() {
                let near = rods.near(p, Vec3A::ZERO, TELLS);
                for (at, votes) in votes.iter_mut().enumerate().skip(4 * first).take(4) {
                    let slot = s * count + at;
                    if near & (1 << (at % 4)) == 0 || self.props[at].on_belt {
                        self.over[slot] = 0;
                        continue;
                    }
                    // The sample is still where the last step left it, and so is this weapon.
                    let ends = self.capsules[at].was;
                    let a = on_line(p, ends);
                    let (out, far) = ((p - a).dot(outer), (p - a).length());
                    // Cloth beside the weapon does not tell a side.
                    let side = if out.abs() > 0.7 * far {
                        out.signum() as i8
                    } else {
                        0
                    };
                    // A weapon that swings meets cloth from further away, which has no vote.
                    let close = far < self.capsules[at].radius + TELLS;
                    let [over, below] = match self.over[slot] {
                        0 => [side > 0, out < 0.0],
                        known => [known > 0, known < 0],
                    };
                    votes[0] += u32::from(close && over);
                    votes[1] += u32::from(close && below);
                    // Cloth changes its side only around an end of the weapon.
                    let around = side != 0 && (a == ends[0] || a == ends[1]);
                    if self.over[slot] == 0 || around {
                        open.push((slot, at, side));
                    }
                }
            }
        }
        for (slot, at, side) in open {
            // New cloth goes with the skirt when most of it lies over the weapon, or the weapon
            // would stand between two pieces of the skirt. A single fold over the weapon does not
            // count when most of the skirt lies below it. Cloth beside the weapon has no side
            // until the skirt clearly has one.
            let [over, below] = votes[at];
            let most = over > 2 * below;
            let falls = over > 2 && most;
            let new = self.over[slot] == 0;
            // Cloth that lies on the body has no room for a weapon below it.
            let s = slot / count;
            let fits = || {
                let bed = self.bed(pattern, s, self.cloth.place[s]);
                bed.left > 2.0 * self.capsules[at].radius
            };
            if side < 0 && !(new && falls && fits()) {
                self.over[slot] = -1;
            } else if falls || new && side > 0 && most {
                self.over[slot] = 1;
            }
        }
        for (at, &[over, below]) in votes.iter().enumerate() {
            // The last folds over a weapon come down when the skirt hangs below it again.
            let hangs = below > 2 && below > 2 * over;
            let mut under = false;
            for s in part.samples.clone() {
                let side = &mut self.over[s * count + at];
                if hangs {
                    *side = (*side).min(0);
                }
                under |= *side > 0;
            }
            self.under[guide * count + at] = under;
        }
    }

    /// What all samples of a guide have in common when they meet a weapon.
    fn props_of(&self, pattern: &Pattern, guide: usize) -> Props {
        let (cut, count) = (&pattern.cut, self.capsules.len());
        let above = cut.above(guide, super::pattern::LAYER);
        let thick = cut.thickness[guide] + 0.004 + above;
        let skirt = cut.skirt[guide];
        Props {
            thick,
            below: thick - above + cut.below(guide, super::pattern::LAYER),
            under: skirt && count > 0 && self.under[guide * count..][..count].contains(&true),
        }
    }

    /// Finds the weapons that a sample meets.
    fn touch_props(
        &mut self,
        pattern: &Pattern,
        (
            s,
            &Props {
                thick,
                below,
                under,
            },
        ): (usize, &Props),
        (rods, was, p): (&[Rods], Vec3A, Vec3A),
        base: &Contact,
    ) {
        let guide = usize::from(pattern.cut.samples[s].guide);
        let skirt = pattern.cut.skirt[guide];
        let mut bed = None;
        let count = self.capsules.len();
        let any_under = under;
        let (mut near, mut wide) = (0, 0);
        for at in 0..count {
            let under = skirt && self.over[s * count + at] > 0;
            if at % 4 == 0 {
                near = rods[at / 4].near(p, p - was, thick + SLACK);
                wide = if any_under {
                    rods[at / 4].near(p, p - was, TELLS)
                } else {
                    0
                };
            }
            let near = if under { wide } else { near };
            let slot = s * self.capsules.len() + at;
            if near & (1 << (at % 4)) == 0 || skirt && self.props[at].on_belt {
                self.aside[slot] = Vec3::ZERO;
                continue;
            }
            let Capsule {
                was: old,
                now: new,
                radius,
                ..
            } = self.capsules[at];
            let room = radius + if under { below } else { thick };
            let a = on_line(p, new);
            let far = (p - a).length();
            // The place that the sample had against the weapon.
            let b = on_line(was, old);
            let share = if old[0].distance_squared(old[1]) > 1e-9 {
                (b - old[0]).dot(old[1] - old[0]) / old[0].distance_squared(old[1])
            } else {
                0.0
            };
            let moved = new[0].lerp(new[1], share) - b;
            let from = was + moved;
            let mut way = Vec3A::from(self.aside[slot]);
            let start = from - on_line(from, new);
            // A weapon on the belt or in a hand is outside of a skirt, so it presses the skirt
            // against the body and never to its side. A skirt that fell over the weapon lies on
            // it like a tent.
            if skirt {
                let along = (new[1] - new[0]).normalize_or_zero();
                let gap = p - a;
                let bed = if under {
                    Bed {
                        way: base.outer,
                        left: f32::MAX,
                    }
                } else {
                    *bed.get_or_insert_with(|| self.bed(pattern, s, p))
                };
                let inner = (bed.way - along * along.dot(bed.way)).normalize_or_zero();
                if pattern.rules[guide].hilt && way.dot(inner) < 0.0 {
                    way = Vec3A::ZERO;
                }
                let up = gap.dot(inner);
                let beside = (gap - inner * up).length();
                // How high the cloth lies over the middle of the weapon. The weapon is thinner
                // than the way between two samples, so those beside it go down with it.
                let [sin, cos] = VALLEY;
                let high = if beside < room * sin {
                    (room * room - beside * beside).sqrt()
                } else {
                    (room - beside * sin) / cos
                };
                // Cloth that lies beyond the weapon went through it, when it was on this side
                // before.
                let beyond = up < 0.0 && (way != Vec3A::ZERO || start.dot(inner) > 0.0);
                if inner == Vec3A::ZERO
                    || beside * sin >= room
                    || far > PARTED
                    || (far >= room + SLACK && !beyond && !under)
                {
                    self.aside[slot] = Vec3::ZERO;
                    continue;
                }
                let out = high - up;
                let most = bed.left / inner.dot(bed.way).max(FACES);
                let push = if under {
                    out
                } else {
                    self.give_way(pattern, s, out, most)
                };
                self.aside[slot] = inner.into();
                self.contacts.push(
                    Contact {
                        normal: inner,
                        from,
                        plane: p.dot(inner) + push,
                        yields: true,
                        ..*base
                    }
                    .gently(self.wool.out * self.haste),
                );
                continue;
            }
            // Both ends of the sample's way lie far from the weapon, on the
            // same side of it.
            if far > room + SLACK && (p - a).dot(start) > 0.0 {
                self.aside[slot] = Vec3::ZERO;
                continue;
            }
            if way == Vec3A::ZERO {
                way = start.normalize_or(Vec3A::Z);
            } else {
                // The side changes slowly while the cloth slides around.
                let side = (p - a).normalize_or(way);
                way = if side.dot(way) > 0.3 { side } else { way };
            }
            if far > PARTED {
                self.aside[slot] = Vec3::ZERO;
                continue;
            }
            self.aside[slot] = way.into();
            self.contacts.push(
                Contact {
                    normal: way,
                    from,
                    plane: a.dot(way) + room,
                    grip: 0.15,
                    // Cloth between a weapon and the body goes into the weapon, where nobody
                    // sees it.
                    yields: true,
                    ..*base
                }
                .gently(self.wool.out * self.haste),
            );
        }
    }

    /// Moves cloth out of everything that it starts the step in. This changes only its
    /// place. A push would also give it speed and throw it.
    fn ease(&mut self, pattern: &Pattern) {
        for contact in self.contacts.iter().filter(|contact| contact.eases > 1e-4) {
            let own = &pattern.sample_rest[contact.sample as usize];
            let left = contact.eases - own.sum(|k| self.eased[k]).dot(contact.normal);
            if left <= 0.0 {
                continue;
            }
            let push = contact.normal * (left * contact.scale);
            for (&k, &w) in own.links.iter().zip(&own.carry) {
                let k = usize::from(k);
                let push = push * (w * free(pattern.cut.held[k]));
                self.eased[k] += push;
                self.place[k] += push;
            }
        }
    }

    /// Slows the cloth down on a body that stands still.
    pub(super) fn calm_down(&mut self, pattern: &Pattern, part: &Part) {
        let cut = &pattern.cut;
        let freely = smooth(2.0 * self.stirred);
        if freely < 1.0 {
            let first = cut.first[usize::from(part.guide)];
            let end = cut.first[usize::from(part.guide) + 1];
            for k in usize::from(first)..usize::from(end) {
                let along = self.start[k] + self.own[k] * TICK;
                if cut.held[k] < 1.0 {
                    self.place[k] = along + (self.place[k] - along) * freely;
                    // The pushes of this step count only for the way that is left. Their
                    // speed would otherwise stay, and the drawn cloth would shake.
                    self.pushed[k] *= freely;
                    self.eased[k] *= freely;
                }
            }
        }
    }

    /// Keeps the places of a guide's samples at the end of its step.
    pub(super) fn leave(&mut self, pattern: &Pattern, part: &Part) {
        let cut = &pattern.cut;
        for s in part.samples.clone() {
            let p = self.offsets[s] + pattern.sample_rest[s].sum(|k| self.place[k]);
            self.sample_slid[s] = p - self.cloth.place[s];
            let hauled = p.distance(self.sample_free[s]).min(HAULED);
            self.slack[s] = SLACK + hauled.max(FADES * (self.slack[s] - SLACK));
            self.cloth.place[s] = p;
        }
        let guide = usize::from(part.guide);
        for k in usize::from(cut.first[guide])..usize::from(cut.first[guide + 1]) {
            self.gone[k] = self.place[k] - self.start[k];
            self.strayed[k] = self.place[k] - self.ride.at(self.start[k]);
        }
    }

    /// Finds the new speeds.
    fn finish(&mut self, pattern: &Pattern, keep: f32) {
        let cut = &pattern.cut;
        let wool = self.wool;
        for k in 0..self.place.len() {
            self.speed[k] = (self.place[k] - self.start[k]) / TICK;
            // What brought the cloth out of the body has no speed. A push that only holds it
            // up is small and stays. The edges may have taken a push back in the same step.
            // Then it gave no speed, and none is taken away.
            let gave = [
                (self.eased[k] / TICK, 0.0, 1.0),
                (self.pushed[k] / TICK, 0.25, wool.cool),
            ];
            for (gave, stays, share) in gave {
                let much = gave.length() - stays;
                if much > 0.0 {
                    let way = gave.normalize_or_zero();
                    let along = (self.speed[k] - self.own[k]).dot(way).max(0.0);
                    self.speed[k] -= way * (much.min(along) * share);
                }
            }
        }
        let was = std::mem::take(&mut self.start);
        let mut fastest = 0.0f32;
        let mut next = was;
        for (k, next) in next.iter_mut().enumerate() {
            if free(cut.held[k]) == 0.0 {
                *next = self.speed[k];
                continue;
            }
            let own = self.own[k];
            let (start, end) = cut.rings[k];
            let ring = &cut.ring[start as usize..end as usize];
            let mut mean = Vec3A::ZERO;
            for &near in ring {
                mean += self.speed[usize::from(near)];
            }
            let mut v = self.speed[k];
            if !ring.is_empty() {
                v = v.lerp(mean / ring.len() as f32, wool.inner);
            }
            let mut against = v - own;
            // Cloth that has nearly stopped stops soon. Its threads rub
            // against each other.
            let slow = (1.0 - against.length() / 0.12).max(0.0);
            against *= keep * (-(wool.damping + 5.0 * slow) * TICK).exp();
            against = limit(against, FASTEST);
            fastest = fastest.max(against.length_squared());
            *next = own + against;
        }
        self.start = std::mem::replace(&mut self.speed, next);
        self.fastest = fastest.sqrt();
    }

    /// Whether the cloth and the body have been still for so long that the
    /// next steps would change nothing.
    pub(super) fn rests(&mut self, same: bool, time: f32) -> bool {
        if !same || self.fastest > STILL || !self.air.is_still() {
            self.calm = 0.0;
            return false;
        }
        self.calm += time;
        self.calm >= ASLEEP
    }
}

/// The width of the area below a place that still counts as below it, against the distance
/// between the points of the skin.
pub(super) const BELOW: f32 = 0.75;

/// Whether the nearest point of a surface lies below a place at the way `way`
/// from it, no farther than `most`. A place beside the open edge of a surface
/// has nothing below it. `reach` is the width of the area around the point.
#[inline]
pub(super) fn below(way: Vec3A, normal: Vec3A, most: f32, reach: f32) -> bool {
    let up = way.dot(normal);
    up <= most && way.length_squared() - up * up <= reach * reach
}

/// As `walk`, for a sample that touches the skin. It never goes to skin that
/// faces the other way, because that is the far side of a thin limb.
#[inline]
pub(super) fn walk_side(near: &[[u16; 8]], skin: &Field, start: u16, p: Vec3A, way: Vec3A) -> u16 {
    let mut at = start;
    let mut far = skin.place[usize::from(at)].distance_squared(p);
    for _ in 0..8 {
        let mut best = at;
        let ids = &near[usize::from(at)];
        let [a, b] = far_squared(&skin.place, ids, p);
        if a.fast_min(b).simd_ge(f32x4::splat(far)).all() {
            break;
        }
        for (&k, d) in ids.iter().zip([a, b].iter().flat_map(|d| d.to_array())) {
            if d < far && skin.normal[usize::from(k)].dot(way) > 0.1 {
                (far, best) = (d, k);
            }
        }
        if best == at {
            break;
        }
        at = best;
    }
    at
}

/// The side of a limb on which the cloth belongs: a direction, and the least cosine
/// between it and the way out of the limb. It counts only for the skin that lies between
/// `hem` and `top` at rest.
#[derive(Debug, Clone, Copy)]
pub(super) struct Facing {
    pub way: Vec3A,
    pub least: f32,
    pub hem: f32,
    pub top: f32,
}

impl Facing {
    /// The cloth may lie on every side.
    pub(super) const ANY: Facing = Facing {
        way: Vec3A::ZERO,
        least: -1.0,
        hem: f32::MIN,
        top: f32::MAX,
    };

    #[inline]
    fn any(&self) -> bool {
        self.way == Vec3A::ZERO
    }

    /// How much the way out at the point `k` of the skin leads to the wrong side.
    #[inline]
    fn wrong(&self, pattern: &Pattern, k: u16, normal: Vec3A) -> f32 {
        if !(self.hem..self.top).contains(&pattern.skin.place[usize::from(k)].z) {
            return 0.0;
        }
        (self.least - normal.dot(self.way)).max(0.0)
    }
}

/// Finds how far the bones carry each seam point from the place that the guides give
/// it.
pub(super) fn seams(
    pattern: &Pattern,
    bones: &[Affine3A],
    (spin, place): (&[(Mat3A, Vec3A)], &[Vec3A]),
    seams: &mut [Vec3A],
) {
    for (off, &prime) in seams.iter_mut().zip(&pattern.cut.seams) {
        let own = &pattern.carried[prime as usize];
        let load = pattern.prime_load.matrix(own.bone as usize, bones);
        *off = load.transform_point3a(pattern.prime[prime as usize].place)
            - own.sum(|k| spin[k].0 * own.hung + spin[k].1 + place[k]);
    }
}

/// How far a point near a seam goes along with it. The cloth starts where the
/// bones carry the seam, and it goes over to the place that the guides give it.
#[inline]
pub(super) fn held_on(
    own: &Carried,
    (links, weights): &([u16; 3], [f32; 3]),
    seams: &[Vec3A],
) -> Vec3A {
    let mut off = Vec3A::ZERO;
    if own.bone != u32::MAX {
        for (&k, &w) in links.iter().zip(weights).filter(|(k, _)| **k != NONE) {
            off += seams[usize::from(k)] * w;
        }
        off *= 1.0 - own.share;
    }
    off
}

/// The axes of four turns.
#[inline]
fn axes_of([x, y, z, w]: &[f32x4; 4]) -> [[f32x4; 3]; 3] {
    let (x2, y2, z2) = (*x + *x, *y + *y, *z + *z);
    let (xx, xy, xz) = (*x * x2, *x * y2, *x * z2);
    let (yy, yz, zz) = (*y * y2, *y * z2, *z * z2);
    let (wx, wy, wz) = (*w * x2, *w * y2, *w * z2);
    let one = f32x4::ONE;
    [
        [one - (yy + zz), xy + wz, xz - wy],
        [xy - wz, one - (xx + zz), yz + wx],
        [xz + wy, yz - wx, one - (xx + yy)],
    ]
}

#[inline]
pub(super) fn cross(a: &[f32x4; 3], b: &[f32x4; 3]) -> [f32x4; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Turns four turns on around `way`, each by the angle of its length, which is at most 2.
#[inline]
fn turn_on(way: [f32x4; 3], [x, y, z, w]: &[f32x4; 4]) -> [f32x4; 4] {
    let same = f32x4::splat;
    let half = way.map(|v| v * same(0.5));
    let far = dot(half, half);
    // The first parts of the sums for the sine and the cosine. They are right to 0.0002.
    let sine =
        same(1.0) - far * (same(1.0 / 6.0) - far * (same(1.0 / 120.0) - far * same(1.0 / 5040.0)));
    let cosine = same(1.0)
        - far
            * (same(0.5)
                - far * (same(1.0 / 24.0) - far * (same(1.0 / 720.0) - far * same(1.0 / 40320.0))));
    let [a, b, c] = half.map(|v| v * sine);
    let turned = [
        cosine * *x + a * *w + b * *z - c * *y,
        cosine * *y - a * *z + b * *w + c * *x,
        cosine * *z + a * *y - b * *x + c * *w,
        cosine * *w - a * *x - b * *y - c * *z,
    ];
    let long = dot(
        [turned[0], turned[1], turned[2]],
        [turned[0], turned[1], turned[2]],
    ) + turned[3] * turned[3];
    let scale = same(1.0) / long.sqrt();
    turned.map(|v| v * scale)
}

/// Finds the normal and the turn of each guide point from the ways to its
/// neighbours, as the turn that fits them best (Müller and others, "A Robust
/// Method to Extract the Rotational Part of Deformations", 2016). The last
/// turn is the start of the search. In folded cloth it can take many steps, and the drawn cloth
/// moves with it. So it slows down together with the cloth, and `freely` is the share of its
/// speed that is left. At 0 the points keep their last turn.
pub(super) fn turns(
    pattern: &Pattern,
    place: &[Vec3A],
    borne: &[Quat],
    (normal, turn, spin): (&mut [Vec3A], &mut [Quat], &mut [(Mat3A, Vec3A)]),
    freely: f32,
) {
    /// How many times the search is made better at most, and the length of the last
    /// correction, in radians, that needs no other one.
    const ROUNDS: u32 = 3;
    const GOOD: f32 = 0.1;
    /// A correction up to this length is made at full speed, in radians, so that the cloth still
    /// turns with a body that moves very slowly.
    const LEAST: f32 = 0.0002;
    let cut = &pattern.cut;
    let freely = f32x4::splat(freely);
    normal.fill(Vec3A::ZERO);
    for &[a, b, c] in &cut.triangles {
        let [a, b, c] = [a, b, c].map(usize::from);
        let n = (place[b] - place[a]).cross(place[c] - place[a]);
        normal[a] += n;
        normal[b] += n;
        normal[c] += n;
    }
    // Four guide points at a time.
    for (at, turn) in turn.chunks_mut(4).enumerate() {
        let mut fits = [Mat3A::ZERO; 4];
        for ((lane, turn), fit) in turn.iter().enumerate().zip(&mut fits) {
            let k = 4 * at + lane;
            let own = place[k];
            let n = normal[k].normalize_or(*turn * pattern.guide_normal[k]);
            normal[k] = n;
            let up = pattern.guide_normal[k] * (0.4 * pattern.guide_size[k]);
            *fit = Mat3A::from_cols(n * up.x, n * up.y, n * up.z);
            let (start, end) = cut.rings[k];
            let range = start as usize..end as usize;
            for (&near, rest) in cut.ring[range.clone()].iter().zip(&pattern.ring[range]) {
                let way = place[usize::from(near)] - own;
                fit.x_axis += way * rest.x;
                fit.y_axis += way * rest.y;
                fit.z_axis += way * rest.z;
            }
        }
        if freely.to_array()[0] <= 0.0 {
            continue;
        }
        let side_by_side = |get: &dyn Fn(usize) -> Vec4| {
            f32x4::transpose(std::array::from_fn(|k| f32x4::new(get(k).to_array())))
        };
        let axis = |k: usize| {
            let [x, y, z, _] = side_by_side(&|lane| fits[lane].col(k).extend(0.0));
            [x, y, z]
        };
        let fit = [axis(0), axis(1), axis(2)];
        let get = |lane: usize| turn.get(lane).map_or(Vec4::W, |q| Vec4::from(*q));
        let mut q = side_by_side(&get);
        for _ in 0..ROUNDS {
            let (mut twist, mut size) = ([f32x4::ZERO; 3], f32x4::ZERO);
            for (r, fit) in axes_of(&q).iter().zip(&fit) {
                let part = cross(r, fit);
                twist = std::array::from_fn(|k| twist[k] + part[k]);
                size += dot(*r, *fit);
            }
            let per = f32x4::ONE / (size.abs() + f32x4::splat(1e-9));
            let way = twist.map(|v| v * per);
            let long = dot(way, way).sqrt();
            // A share of the way, and at most 2.
            let share = (freely.fast_max(f32x4::splat(LEAST) / (long + f32x4::splat(1e-9))))
                .fast_min(f32x4::ONE)
                * (f32x4::splat(2.0) / long.fast_max(f32x4::splat(2.0)));
            q = turn_on(way.map(|v| v * share), &q);
            if long.simd_lt(f32x4::splat(GOOD)).all() {
                break;
            }
        }
        for (turn, q) in turn.iter_mut().zip(f32x4::transpose(q)) {
            *turn = Quat::from_vec4(q.to_array().into());
        }
    }
    // The body turns the points that it holds. All others take a part of the
    // turns around them, so that the drawn cloth bends evenly.
    let half = |a: Quat, b: Quat| (a + b * a.dot(b).signum()).normalize();
    for (k, &q) in turn.iter().enumerate() {
        let q = if cut.held[k] >= 1.0 {
            half(borne[k], q)
        } else {
            let (start, end) = cut.rings[k];
            let ring = &cut.ring[start as usize..end as usize];
            let mut mean = glam::Vec4::ZERO;
            for &near in ring {
                let near = usize::from(near);
                let other = if cut.held[near] >= 1.0 {
                    borne[near]
                } else {
                    turn[near]
                };
                mean += glam::Vec4::from(other) * other.dot(q).signum();
            }
            let sum = glam::Vec4::from(q) + mean / ring.len().max(1) as f32;
            Quat::from_vec4(sum).normalize()
        };
        let r = Mat3A::from_quat(q);
        // Half of the way, as `Rest::hang` says.
        spin[k] = (r, r * pattern.guide[k] * -0.5);
    }
}

/// How the whole body moved in a step, by the bone that the cloth hangs from.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Ride {
    from: Vec3A,
    turn: Mat3A,
    to: Vec3A,
}

impl Ride {
    /// Where a place on the body went.
    #[inline]
    pub(super) fn at(&self, p: Vec3A) -> Vec3A {
        self.turn * (p - self.from) + self.to
    }
}

/// A weapon in motion: where the cloth met its two ends in the last step, and where it meets
/// them now.
#[derive(Debug, Clone, Copy)]
pub(super) struct Capsule {
    pub was: [Vec3A; 2],
    pub now: [Vec3A; 2],
    /// Where the ends really are.
    pub at: [Vec3A; 2],
    pub radius: f32,
}

impl Capsule {
    /// Where the cloth meets the weapon when its ends go to `at` in this step.
    ///
    /// A picture shows the weapon where it is at that time, which is up to one step after the
    /// last step here, and a blade goes up to 10 cm in one step. So the cloth makes way for a
    /// fast weapon one step early.
    pub(super) fn ahead(&self, at: [Vec3A; 2]) -> [Vec3A; 2] {
        /// A weapon runs ahead from the first number on, and all of its way from the second one
        /// on. In metres for each step.
        const FAST: [f32; 2] = [0.02, 0.04];
        let ways = [0, 1].map(|end| at[end] - self.at[end]);
        let most = ways[0].length().max(ways[1].length());
        let share = smooth((most - FAST[0]) / (FAST[1] - FAST[0]));
        [0, 1].map(|end| at[end] + ways[end] * share)
    }
}

/// What all samples of a guide have in common when they meet a weapon.
struct Props {
    /// The room that the cloth of the guide takes over a weapon, and below one, in metres.
    thick: f32,
    below: f32,
    /// Whether a part of the skirt lies over a weapon.
    under: bool,
}

/// Four weapons side by side, to find the ones that a sample may meet.
struct Rods {
    from: [f32x4; 3],
    way: [f32x4; 3],
    /// 1 divided by the square of the length.
    per: f32x4,
    /// How far the two ends went in this step.
    went: [[f32x4; 3]; 2],
    radius: f32x4,
}

impl Rods {
    fn of(capsules: &[Capsule]) -> Rods {
        let all = |get: &dyn Fn(&Capsule) -> f32, none: f32| {
            f32x4::new(std::array::from_fn(|k| capsules.get(k).map_or(none, get)))
        };
        let long = |c: &Capsule| c.now[0].distance_squared(c.now[1]);
        Rods {
            from: std::array::from_fn(|axis| all(&|c| c.now[0][axis], AWAY)),
            way: std::array::from_fn(|axis| all(&|c| c.now[1][axis] - c.now[0][axis], 0.0)),
            per: all(&|c| if long(c) > 1e-12 { 1.0 / long(c) } else { 0.0 }, 0.0),
            went: [0, 1].map(|end| {
                std::array::from_fn(|axis| all(&|c| c.now[end][axis] - c.was[end][axis], 0.0))
            }),
            radius: all(&|c| c.radius, 0.0),
        }
    }

    /// The weapons that are closer to the sample than `room`, or that moved so far against it
    /// that the two may have come past one another. Each has one bit in the answer. The sample
    /// is at `p` and came there by `path`.
    #[inline]
    fn near(&self, p: Vec3A, path: Vec3A, room: f32) -> u32 {
        let (p, path) = (p.to_array(), path.to_array());
        let from: [f32x4; 3] = std::array::from_fn(|k| f32x4::splat(p[k]) - self.from[k]);
        let at = (dot(from, self.way) * self.per)
            .fast_max(f32x4::ZERO)
            .fast_min(f32x4::ONE);
        let gap: [f32x4; 3] = std::array::from_fn(|k| from[k] - self.way[k] * at);
        let past = self.went.map(|went| {
            let way: [f32x4; 3] = std::array::from_fn(|k| f32x4::splat(path[k]) - went[k]);
            dot(way, way)
        });
        let room = self.radius + f32x4::splat(room);
        let most = (past[0].fast_max(past[1]) * f32x4::splat(4.0)).fast_max(room * room);
        dot(gap, gap).simd_le(most).to_bitmask()
    }
}

/// The ends of a prop that hangs on `frame`.
pub(super) fn ends(frame: Frame, ends: [Vec3; 2]) -> [Vec3A; 2] {
    ends.map(|end| frame.point(end).into())
}
