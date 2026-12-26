//! Feet on the ground.
//!
//! - A sole that stands still over the ground in the clip is planted. Its
//!   lowest edge is set on the floor, and what it slides is taken back, so it
//!   stands where it came down until the clip lifts it.
//! - The ground moves under the model while the character walks. `Ground`
//!   says how, so a planted foot stands on the ground and not on the model.
//! - A clip was made for a body with other legs, one of KOTOR's or Jedi
//!   Academy's. That body's sole tells when a foot stands, and while it is near
//!   the floor, the new sole is as high over the floor as it was.
//! - No sole goes under the floor, planted or not. No knee, hip, back or
//!   head does either: the whole body is raised by what is under it.
//! - A knee on the floor carries the body. The foot behind it turns about the
//!   knee, and what lies on the floor comes down onto it.
//! - A nearly flat sole lies flat. A foot that rolls over its toes bends them
//!   on the floor.
//! - The body takes a part of each foot's way up or down, so the knees keep
//!   the bend of the clip, and it comes down where a leg is too short.

use asset_ja::rig::two_bone;
use glam::{Quat, Vec3};

use crate::physique::{Leg, Physique};
use crate::pose::{Joint, Pose, eased, smooth};
use crate::settle::Stand;

/// A sole this fast over the ground is not planted, and one this slow is
/// (metres each second).
const FAST: f32 = 0.75;
const SLOW: f32 = 0.40;
/// How much of the ground's own speed under a walking or running model comes
/// on top of both: a stride that is too short or too long for it slides.
const PER_SPEED: f32 = 0.12;
/// A sole this high over the floor is not planted, and one this low is
/// (metres).
const HIGH: f32 = 0.05;
const LOW: f32 = 0.022;
/// The most a planted foot is moved from where the clip has it (metres).
const FARTHEST: f32 = 0.15;
/// How fast a lifted foot goes back to its place in the clip (seconds).
const BACK_S: f32 = 0.09;
/// How fast a foot takes the floor's height, and the body follows (seconds).
const PLANT_S: f32 = 0.035;
const BODY_S: f32 = 0.07;
/// How fast a lying body comes down to the floor (seconds).
const LAY_S: f32 = 0.02;
/// A sole tilted less than the first (degrees) lies flat when planted, one
/// tilted more than the second rolls.
const FLAT: (f32, f32) = (12.0, 26.0);
/// The ball of a foot this high over the floor leaves the toes as they are, and
/// one this low has them on the floor (metres).
const MEETS: (f32, f32) = (0.06, 0.015);
/// The most the toes bend up (degrees).
const TOES: f32 = 55.0;
/// Toes this far from the floor's own way do not turn to it, and toes this near
/// do (degrees).
const OVER: (f32, f32) = (130.0, 85.0);
/// How much of its length a leg may use.
const STRAIGHT: f32 = 0.999;
/// A knee joint this high over the floor carries nothing, and one this low
/// kneels (metres).
const KNEEL: (f32, f32) = (0.20, 0.12);
/// A foot tilted less than the first (degrees) carries the body under a low
/// knee, and one tilted more than the second lies or stands behind the knee.
const LUNGE: (f32, f32) = (25.0, 50.0);
/// A body whose lowest point is not a foot lies on the floor when it is this
/// low, and not when it is this high (metres).
const LIES: (f32, f32) = (0.16, 0.06);
/// How far that point is under both soles before the body rests on it alone
/// (metres).
const RESTS: f32 = 0.03;
/// A sole of the original body this high over the floor says nothing about the
/// new one's height, and one this low sets it (metres).
const FOLLOWS: (f32, f32) = (0.35, 0.12);
/// The same for how much the whole body follows that foot up or down.
const CARRIES: (f32, f32) = (0.10, 0.02);
/// The hands carry the body while both its soles and its trunk are this high
/// over the floor, and not when they are this low (metres).
const CARRIED: (f32, f32) = (0.10, 0.30);
/// The farthest that a foot behind a knee rolls to stand still (metres), and
/// how far it must be bent against its shin for that (degrees).
const ROLLS: f32 = 0.05;
const ROLLS_BENT: (f32, f32) = (20.0, 45.0);
/// How strongly a straight leg's knee leans forward (metres). A knee that the
/// clip bends the wrong way comes at least this far forward too.
const KNEE_HANG: f32 = 0.02;

/// How the ground has moved under the model since the last pose, in the
/// model's space: a point that stands on the ground was at `p` and is now at
/// `moved.point(p)`.
#[derive(Debug, Clone, Copy)]
pub struct Ground {
    pub moved: Joint,
}

impl Ground {
    pub const STILL: Ground = Ground {
        moved: Joint::IDENTITY,
    };

    /// The ground runs under a model that stands in place, `way` metres
    /// since the last pose.
    pub fn runs(way: Vec3) -> Ground {
        Ground {
            moved: Joint {
                at: way,
                turn: Quat::IDENTITY,
            },
        }
    }
}

/// One foot from pose to pose.
#[derive(Debug, Clone, Default)]
struct Foot {
    /// Its sole's points in the last pose, as the clip had them.
    last: Vec<Vec3>,
    /// The same on the bodies that the clips were made for, KOTOR's and Jedi
    /// Academy's.
    seen: [Vec<Vec3>; 2],
    /// The same on this body, once the foot had its own turn.
    stood: Vec<Vec3>,
    /// How much it stands in this pose (0 to 1).
    wanted: f32,
    /// Where along the sole the clip turns it, from the heel (0) to the
    /// toes (1).
    pivot: f32,
    /// How far it is moved from its place in the clip.
    moved: Vec3,
    /// How much it is planted (0 to 1).
    planted: f32,
    /// The sole's points in the last pose behind a knee on the floor, and how
    /// far the ball of that foot is moved to stand still.
    knelt: Vec<Vec3>,
    behind: Vec3,
}

/// Both feet from pose to pose.
#[derive(Debug, Clone, Default)]
pub struct Feet {
    feet: [Foot; 2],
    /// How far the whole body is raised (metres).
    raised: f32,
    /// How far a lying body is let down (metres).
    laid: f32,
}

/// The lowest of `points`, and each one's share of the weight: what is
/// lowest bears it.
fn bearing(points: &[Vec3]) -> (f32, Vec<f32>) {
    let low = points.iter().map(|p| p.z).fold(f32::MAX, f32::min);
    let mut shares: Vec<f32> = points
        .iter()
        .map(|p| (-(p.z - low) / 0.008).exp())
        .collect();
    let sum: f32 = shares.iter().sum();
    shares.iter_mut().for_each(|s| *s /= sum.max(1e-6));
    (low, shares)
}

/// How a sole goes over the ground from one pose to the next, along its
/// length.
struct Slip {
    /// The way of the place that bears the foot, and where that is along the
    /// foot (metres).
    way: Vec3,
    at: f32,
    /// How much more the way is with each metre towards the toes: the foot
    /// turns.
    more: Vec3,
    /// From the heel to the toes.
    ends: (f32, f32),
}

impl Slip {
    fn of(
        points: &[Vec3],
        last: &[Vec3],
        shares: &[f32],
        (ground, ahead): (Joint, Vec3),
    ) -> Option<Slip> {
        if last.len() != points.len() || points.is_empty() {
            return None;
        }
        let ahead = ahead.with_z(0.0).normalize_or(Vec3::Y);
        let along: Vec<f32> = points.iter().map(|p| p.dot(ahead)).collect();
        let ways: Vec<Vec3> = points
            .iter()
            .zip(last)
            .map(|(p, was)| (*p - ground.point(*was)).with_z(0.0))
            .collect();
        let way = ways
            .iter()
            .zip(shares)
            .map(|(w, share)| *w * *share)
            .sum::<Vec3>();
        let at = along
            .iter()
            .zip(shares)
            .map(|(s, share)| s * share)
            .sum::<f32>();
        let mut spread = SPREAD;
        let mut more = Vec3::ZERO;
        for ((w, s), share) in ways.iter().zip(&along).zip(shares) {
            spread += share * (s - at) * (s - at);
            more += (*w - way) * (share * (s - at));
        }
        let ends = along
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), &s| (a.min(s), b.max(s)));
        Some(Slip {
            way,
            at,
            more: more / spread,
            ends,
        })
    }

    /// The place that goes least, from the heel (0) to the toes (1).
    fn pivot(&self) -> f32 {
        let place =
            self.at - self.way.dot(self.more) / (self.more.length_squared() + TURNS * TURNS);
        ((place - self.ends.0) / (self.ends.1 - self.ends.0).max(1e-3)).clamp(0.0, 1.0)
    }

    /// The way of a place along the foot.
    fn there(&self, pivot: f32) -> Vec3 {
        self.way + self.more * (self.ends.0 + (self.ends.1 - self.ends.0) * pivot - self.at)
    }
}

/// How far apart (metres, squared) the places that bear a foot must be to say
/// that it turns, and a turn in one pose that is worth following (radians).
const SPREAD: f32 = 1e-4;
const TURNS: f32 = 0.002;

/// How the ground runs under a model that walks or runs in one place through
/// `poses`, `step` seconds apart (metres each second): the middle speed of
/// the soles while they are near their lowest. It is close to 0 for a clip
/// that stands.
pub fn runs_under(physique: &Physique, poses: &[Vec<Joint>], step: f32) -> Vec3 {
    let soles: Vec<Vec<Vec3>> = poses
        .iter()
        .map(|local| {
            let pose = Pose::new(&physique.skeleton, local.clone());
            physique
                .legs
                .iter()
                .flat_map(|leg| sole(leg, &pose))
                .collect()
        })
        .collect();
    let floor = soles.iter().flatten().map(|p| p.z).fold(f32::MAX, f32::min);
    let mut seen: Vec<Vec3> = (soles.windows(2))
        .flat_map(|pair| pair[0].iter().zip(&pair[1]))
        .filter(|(was, now)| was.z.max(now.z) - floor < LOW)
        .map(|(was, now)| (*now - *was) / step.max(1e-4))
        .collect();
    let mut middle = |axis: usize| {
        seen.sort_by(|a, b| a[axis].total_cmp(&b[axis]));
        seen.get(seen.len() / 2).map_or(0.0, |v| v[axis])
    };
    Vec3::new(middle(0), middle(1), 0.0)
}

pub(crate) fn sole(leg: &Leg, pose: &Pose) -> Vec<Vec3> {
    leg.sole
        .iter()
        .map(|&s| Physique::spot(&pose.global, s))
        .collect()
}

impl Feet {
    /// How much each foot is planted (0 to 1), left and right.
    pub fn planted(&self) -> [f32; 2] {
        [self.feet[0].planted, self.feet[1].planted]
    }

    /// Sets the feet of `pose` on the floor, which is at 0.
    pub fn settle(&mut self, physique: &Physique, pose: &mut Pose, stand: Stand) {
        let Stand {
            step,
            ground,
            share,
            own,
            soles,
        } = stand;
        let own = own.clamp(0.0, 1.0);
        let kotor = (physique.original.as_ref())
            .filter(|_| own < 1.0)
            .map(|original| original.soles(&physique.skeleton, pose));
        let academy = soles
            .filter(|_| own > 0.0)
            .map(|soles| soles.map(|sole| sole.to_vec()));
        // Each with how much the pose is from its clips.
        let originals = [(kotor, 1.0 - own), (academy, own)];
        let first = self.feet.iter().all(|f| f.last.is_empty());
        let speed_of_ground = ground.moved.at.length() / step.max(1e-4);
        let extra = if first {
            0.0
        } else {
            PER_SPEED * speed_of_ground
        };
        // The way that a sole went over the ground since the last pose.
        let slid = |points: &[Vec3], last: &[Vec3], shares: &[f32]| -> Vec3 {
            if last.len() != points.len() || step <= 0.0 {
                return Vec3::ZERO;
            }
            (points.iter().zip(last).zip(shares))
                .map(|((p, was), share)| (*p - ground.moved.point(*was)) * *share)
                .sum::<Vec3>()
                .with_z(0.0)
        };
        let stands = |low: f32, slid: Vec3| {
            let speed = slid.length() / step.max(1e-4);
            let still = if first {
                1.0
            } else {
                smooth(FAST + extra, SLOW + extra, speed)
            };
            still * smooth(HIGH, LOW, low)
        };
        // How high the original's soles are, and how much that says about the
        // new ones.
        let mut aims = [(0.0f32, 0.0f32); 2];
        for (side, (foot, leg)) in self.feet.iter_mut().zip(&physique.legs).enumerate() {
            let points = sole(leg, pose);
            let (low, shares) = bearing(&points);
            let slid_here = slid(&points, &foot.last, &shares);
            let here = stands(low, slid_here);
            let ahead = pose.global[leg.foot].turn * leg.ahead;
            let pivot = Slip::of(&points, &foot.last, &shares, (ground.moved, ahead))
                .map_or(0.5, |s| s.pivot());
            // What no other body tells, this one does.
            let (mut wanted, mut about, mut rest) = (0.0, 0.0, 1.0);
            let (mut aim, mut follows) = (0.0, 0.0);
            for ((original, part), seen) in originals.iter().zip(&mut foot.seen) {
                let Some(points) = original.as_ref().map(|soles| &soles[side]) else {
                    seen.clear();
                    continue;
                };
                let (low, shares) = bearing(points);
                wanted += part * stands(low, slid(points, seen, &shares));
                about += part
                    * Slip::of(points, seen, &shares, (ground.moved, ahead))
                        .map_or(pivot, |slip| slip.pivot());
                rest -= part;
                let follow = part * smooth(FOLLOWS.0, FOLLOWS.1, low);
                aim += follow * low.max(0.0);
                follows += follow;
                seen.clone_from(points);
            }
            wanted += rest * here;
            foot.pivot = about + rest * pivot;
            aims[side] = (aim / follows.max(1e-6), follows);
            let wanted = wanted * share.clamp(0.0, 1.0);
            foot.wanted = wanted;
            foot.planted = if first {
                wanted
            } else {
                foot.planted + (wanted - foot.planted) * eased(step, PLANT_S)
            };
            foot.last = points;
        }

        // What else is under the floor raises the body, and a body that lies
        // over the floor comes down.
        let lowest = physique.lowest(pose);
        let soles = physique
            .legs
            .iter()
            .map(|leg| bearing_low(leg, pose))
            .fold(f32::MAX, f32::min);
        // A body may also lean on its hands.
        let hands = (physique.arms.iter().flat_map(|arm| &arm.reach))
            .map(|reach| Physique::spot(&pose.global, reach.spot).z - reach.round)
            .fold(f32::MAX, f32::min);
        let rests = lowest.min(hands);
        let down = rests.max(0.0)
            * smooth(LIES.0, LIES.1, rests)
            * smooth(0.0, RESTS, soles - rests)
            * share.clamp(0.0, 1.0);
        self.laid = if first {
            down
        } else {
            self.laid + (down - self.laid) * eased(step, LAY_S)
        };
        // A body in the air may reach under the height that it stands at.
        let bears = share.clamp(0.0, 1.0);
        let mut raise = if lowest < self.laid {
            -lowest * if lowest < 0.0 { bears } else { 1.0 }
        } else {
            -self.laid
        };
        // In a handspring the hands carry the body.
        let carried = smooth(CARRIED.0, CARRIED.1, soles.min(lowest)) * bears;
        if hands < 0.0 {
            raise = raise.max(-hands * carried);
        }
        // How far it may still come down.
        let room = lowest.min(hands + (1.0 - carried)) + raise;
        if raise != 0.0 {
            pose.shift(physique.root, Vec3::Z * raise);
            pose.update();
        }
        // How much each knee carries the body.
        let kneels = physique.legs.each_ref().map(|leg| {
            let up = pose.global[leg.foot].turn * leg.up[0];
            let tilt = up.angle_between(Vec3::Z).to_degrees();
            smooth(KNEEL.0, KNEEL.1, pose.at(leg.shin).z) * smooth(LUNGE.0, LUNGE.1, tilt)
        });

        // The feet's own turns come first, because they change what is
        // lowest.
        let mut turned = false;
        for ((foot, leg), (aim, follows)) in self.feet.iter().zip(&physique.legs).zip(aims) {
            let toes = leg.toe.map_or(0.0, |toe| {
                // The toes meet the floor when the ball of the foot does,
                // whether the foot stands or not.
                let low = bearing_low(leg, pose);
                let there = low.max(0.0) + (aim - low.max(0.0)) * follows;
                let over = there * (1.0 - foot.planted) + pose.at(toe).z
                    - low
                    - physique.skeleton.rest_global[toe].at.z;
                smooth(MEETS.0, MEETS.1, over) * bears
            });
            turned |= flatten(leg, pose, (foot.planted, toes.max(foot.planted)));
        }
        if turned {
            pose.update();
        }
        // What the sole slides now, with the foot's own turn, is taken back.
        for (foot, leg) in self.feet.iter_mut().zip(&physique.legs) {
            let points = sole(leg, pose);
            let (_, shares) = bearing(&points);
            let ahead = pose.global[leg.foot].turn * leg.ahead;
            let slid = Slip::of(&points, &foot.stood, &shares, (ground.moved, ahead))
                .map_or(Vec3::ZERO, |s| s.there(foot.pivot));
            foot.moved = ground.moved.turn * foot.moved - slid * foot.wanted;
            foot.moved *= 1.0 - (1.0 - foot.wanted) * eased(step, BACK_S);
            foot.moved = foot.moved.with_z(0.0).clamp_length_max(FARTHEST);
            foot.stood = points;
        }

        // How far a foot has to go up or down.
        let planted = self.planted();
        let lift = |side: usize, pose: &Pose| {
            let leg = &physique.legs[side];
            let (low, planted) = (bearing_low(leg, pose), planted[side]);
            let (aim, follows) = aims[side];
            let own = if low < 0.0 {
                -low * bears
            } else {
                -low * planted
            };
            let as_there = aim * (1.0 - planted) - low;
            let lift = own + (as_there - own) * follows * bears;
            // The rest of the foot stays over the floor too.
            lift.max(under(leg, pose) * bears)
        };
        let lifts = [0, 1].map(|side| lift(side, pose));
        // A knee on the floor sets the height, not the foot behind it.
        let bearing = [0, 1].map(|side| {
            let (aim, follows) = aims[side];
            let carries = follows * bears * smooth(CARRIES.0, CARRIES.1, aim);
            self.feet[side].planted.max(carries) * (1.0 - kneels[side])
        });
        let still = 1.0 - kneels[0].max(kneels[1]);
        let wanted = still * (bearing[0] * lifts[0] + bearing[1] * lifts[1])
            / (bearing[0] + bearing[1]).max(1.0);
        self.raised = if first {
            wanted
        } else {
            self.raised + (wanted - self.raised) * eased(step, BODY_S)
        };
        // A leg that is too short for its place brings the body down.
        let mut raise = self.raised;
        let goals: Vec<Vec3> = (0..2)
            .map(|side| {
                let way = self.feet[side].moved + Vec3::Z * lifts[side];
                pose.at(physique.legs[side].foot) + way * (1.0 - kneels[side])
            })
            .collect();
        for ((leg, bears), goal) in physique.legs.iter().zip(bearing).zip(&goals) {
            let hip = pose.at(leg.thigh);
            let across = (*goal - hip).with_z(0.0).length_squared();
            let long = leg.length * STRAIGHT;
            let highest = goal.z + (long * long - across).max(0.0).sqrt();
            let over = hip.z + raise - highest;
            if over > 0.0 {
                raise -= over * bears;
            }
        }
        raise = raise.max(-room.max(0.0));
        let turns: Vec<Quat> = physique
            .legs
            .iter()
            .map(|leg| pose.global[leg.foot].turn)
            .collect();
        if raise != 0.0 {
            pose.shift(physique.root, Vec3::Z * raise);
            pose.update();
        }
        for ((leg, goal), turn) in physique.legs.iter().zip(goals).zip(turns) {
            bend(leg, pose, goal, turn);
        }
        for (side, leg) in physique.legs.iter().enumerate() {
            if kneels[side] <= 0.0 {
                self.feet[side].knelt.clear();
                self.feet[side].behind = Vec3::ZERO;
                continue;
            }
            // The foot behind a knee on the floor turns about the knee.
            let foot = &self.feet[side];
            let lift = lift(side, pose);
            let (knee, ankle) = (pose.at(leg.shin), pose.global[leg.foot]);
            let way = ankle.at - knee;
            let goal = way + (foot.moved + Vec3::Z * lift) * kneels[side];
            // It comes to the right height, as far from the knee as before. A
            // foot under its knee has no way to go for that.
            let long = way.length();
            let up = goal.z.clamp(-long, long);
            let flat = goal.with_z(0.0);
            let out = (long * long - up * up).max(0.0).sqrt();
            let exact = flat.normalize_or_zero() * out + Vec3::Z * up;
            let lies = smooth(0.35, 0.65, way.with_z(0.0).length() / long.max(1e-3));
            let goal = (goal.normalize_or_zero() * long).lerp(exact, lies);
            let turn =
                Quat::from_rotation_arc(way.normalize_or(Vec3::Y), goal.normalize_or(Vec3::Y));
            let shin = pose.global[leg.shin].turn;
            pose.turn(leg.shin, turn * shin);
            pose.update();
            pose.turn(leg.foot, ankle.turn);
            pose.update();
            // A foot nearly under its knee gains no height that way.
            let under = under(leg, pose) * bears;
            if under > 0.0 {
                bend(leg, pose, pose.at(leg.foot) + Vec3::Z * under, ankle.turn);
            }
            // It rolls over its toes and does not slide while the shin turns.
            let points = sole(leg, pose);
            let (_, shares) = self::bearing(&points);
            let ahead = pose.global[leg.foot].turn * leg.ahead;
            let foot = &mut self.feet[side];
            let slid = Slip::of(&points, &foot.knelt, &shares, (ground.moved, ahead))
                .map_or(Vec3::ZERO, |s| s.there(foot.pivot));
            foot.behind = ground.moved.turn * foot.behind - slid * foot.wanted;
            foot.behind *= 1.0 - (1.0 - foot.wanted) * eased(step, BACK_S);
            foot.behind = foot.behind.with_z(0.0).clamp_length_max(ROLLS);
            foot.knelt = points;
            roll(leg, pose, foot.behind * kneels[side]);
        }
    }
}

fn bearing_low(leg: &Leg, pose: &Pose) -> f32 {
    sole(leg, pose).iter().map(|p| p.z).fold(f32::MAX, f32::min)
}

/// How far the lowest point of a foot is under the floor.
fn under(leg: &Leg, pose: &Pose) -> f32 {
    -(leg.sole.iter().chain(&leg.skin))
        .map(|&s| Physique::spot(&pose.global, s).z)
        .fold(f32::MAX, f32::min)
}

/// Lays a nearly flat planted sole flat, and bends the toes of a foot that
/// rolls over them. Says whether it turned anything.
/// `planted` says how much the foot stands, and how much its toes do.
fn flatten(leg: &Leg, pose: &mut Pose, (planted, on_toes): (f32, f32)) -> bool {
    if on_toes <= 0.01 {
        return false;
    }
    let turn = pose.global[leg.foot].turn;
    let up = turn * leg.up[0];
    let tilt = up.angle_between(Vec3::Z).to_degrees();
    let share = planted * smooth(FLAT.1, FLAT.0, tilt);
    let flat = Quat::IDENTITY.slerp(Quat::from_rotation_arc(up, Vec3::Z), share);
    let foot = (flat * turn).normalize();
    pose.turn(leg.foot, foot);
    if let Some(toe) = leg.toe {
        // Under the turned foot the toes keep their own bend.
        let toes = foot * pose.local[toe].turn;
        let up = toes * leg.up[1];
        // Only the bend about the ball of the foot counts.
        let across = (foot * leg.ahead)
            .with_z(0.0)
            .cross(Vec3::Z)
            .normalize_or_zero();
        let flat = up - across * up.dot(across);
        let most = TOES.to_radians();
        let level = across.dot(flat.cross(Vec3::Z)).atan2(flat.z);
        // The toes of a foot that lies on its instep keep the clip's bend.
        let level = level.clamp(-most, most) * smooth(OVER.0, OVER.1, level.abs().to_degrees());
        pose.global[leg.foot].turn = foot;
        pose.turn(toe, Quat::from_axis_angle(across, level * on_toes) * toes);
    }
    true
}

/// Moves the ball of a foot behind a knee on the floor by `way`: the shin turns
/// about the knee, and the foot rolls on its toes.
fn roll(leg: &Leg, pose: &mut Pose, way: Vec3) {
    let Some(toe) = leg.toe.filter(|_| way.length_squared() > 1e-8) else {
        return;
    };
    let points = [leg.shin, leg.foot, toe].map(|j| pose.at(j));
    let along = (points[2] - points[0]).with_z(0.0).normalize_or_zero();
    // A foot in line with its shin lies on the floor and cannot roll.
    let bent = (points[1] - points[0])
        .angle_between(points[2] - points[1])
        .to_degrees();
    let way = way - along * way.dot(along) * (1.0 - smooth(ROLLS_BENT.0, ROLLS_BENT.1, bent));
    let Some([first, second]) = two_bone(points, points[2] + way, Vec3::ZERO, None) else {
        return;
    };
    let turns = [leg.shin, leg.foot, toe].map(|j| pose.global[j].turn);
    pose.turn(leg.shin, first * turns[0]);
    pose.update();
    pose.turn(leg.foot, second * first * turns[1]);
    pose.update();
    pose.turn(toe, turns[2]);
    pose.update();
}

/// Bends a leg so that its ankle comes to `goal`, and gives the foot its
/// `turn` back.
pub(crate) fn bend(leg: &Leg, pose: &mut Pose, goal: Vec3, turn: Quat) {
    let points = [leg.thigh, leg.shin, leg.foot].map(|j| pose.at(j));
    if points[2].distance_squared(goal) < 1e-10 {
        return;
    }
    let line = (points[2] - points[0]).normalize_or(Vec3::NEG_Z);
    let ahead = pose.global[leg.shin].turn * leg.knee;
    let ahead = ahead - line * ahead.dot(line);
    // A folded leg has its shin's front along that line, and no wrong side.
    let clear = smooth(0.7, 0.95, ahead.length());
    let front = ahead.normalize_or_zero();
    let wrong = (points[0] - points[1]).dot(front).max(0.0) * clear;
    let hang = ahead * KNEE_HANG + front * wrong;
    let Some([first, second]) = two_bone(points, goal, hang, None) else {
        return;
    };
    let (thigh, shin) = (pose.global[leg.thigh].turn, pose.global[leg.shin].turn);
    pose.turn(leg.thigh, first * thigh);
    pose.update();
    pose.turn(leg.shin, second * first * shin);
    pose.update();
    pose.turn(leg.foot, turn);
    pose.update();
}
