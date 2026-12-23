//! Puts a clip of another skeleton on KOTOR's.
//!
//! Every joint keeps the turn that it makes away from its rest. The two
//! skeletons do not rest alike: Mixamo's stands with its arms straight out and
//! KOTOR's lets them hang. So each limb first turns to where the other's limb
//! rests. After that the feet are put where the clip has them, and hands that
//! meet in the clip meet again.

use asset_ja::rig::two_bone;
use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use body_motion::pose::{Joint, Pose, Skeleton, locals, smooth};
use glam::{Mat3, Quat, Vec3};

use crate::human::{Human, Limbs};
use crate::motion::{Motion, near};
use crate::plant::plant;

/// How a clip is put on the new skeleton.
#[derive(Debug, Clone, Copy, Default)]
pub struct How<'a> {
    /// Keys each second. Without it a clip has 30, and a fast one 60.
    pub rate: Option<f32>,
    /// Leaves out the way over the floor, as KOTOR's walks and runs do.
    pub in_place: bool,
    /// The clip goes on from its end to its start.
    pub looped: bool,
    /// How the hands hold their weapon.
    pub ready: Option<&'a Ready>,
}

/// A KOTOR clip, before it is written.
#[derive(Debug, Clone)]
pub struct Clip {
    pub name: String,
    pub step: f32,
    /// The turns of each moved node under its parent, one for each frame.
    pub turns: Vec<(String, Vec<Quat>)>,
    /// Where `rootdummy` is, away from its place at rest.
    pub root: Vec<Vec3>,
    /// How fast the character goes over the floor (metres each second).
    pub speed: Vec3,
    /// The clip's own skeleton in every frame, at our size and place.
    pub own: Vec<Vec<[Vec3; 2]>>,
    /// How many of the clip's own frames had a foot that was turned round.
    pub mended: usize,
}

impl Clip {
    /// Closes the hands round a weapon as a ready stance does. The clip was
    /// made for another weapon, or for none.
    fn hold(&mut self, ready: &Ready, aim: Quat) {
        for (name, turn) in &ready.turns {
            let turn = if name == "rhand" { aim * *turn } else { *turn };
            let turns = vec![turn; self.root.len()];
            match self
                .turns
                .iter_mut()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
            {
                Some(there) => there.1 = turns,
                None => self.turns.push((name.clone(), turns)),
            }
        }
    }

    pub fn length(&self) -> f32 {
        self.root.len().saturating_sub(1) as f32 * self.step
    }
}

/// KOTOR's skeleton: a body, and the head that hangs on it.
pub struct Target {
    pub skeleton: Skeleton,
    head: Option<Neck>,
    root: usize,
    pelvis: usize,
    torso: usize,
    chest: usize,
    neck: Option<usize>,
    arms: [Arm; 2],
    legs: [Leg; 2],
    /// The node that the right hand's weapon hangs on.
    weapon: Option<usize>,
    /// How KOTOR's ready stances hold each kind of weapon.
    pub ready: Vec<Ready>,
}

/// The turns of the fingers and of the weapons' nodes in a ready stance.
#[derive(Debug, Clone)]
pub struct Ready {
    /// What is held, as a list names it (`single`, `rifle`).
    pub held: String,
    turns: Vec<(String, Quat)>,
    /// Where the left palm is from the weapon, as the right hand sees it, for
    /// a weapon that both hands hold.
    second: Option<Vec3>,
}

impl Ready {
    /// How `clip`, a ready stance of the body `ir`, holds its weapon.
    pub fn of(held: &str, ir: &ModelIr, clip: &AnimationIr) -> Ready {
        let skeleton = Skeleton::of(ir);
        let pose = Pose::new(&skeleton, locals(ir, clip, &clip.bind(ir), 0.0));
        let keyed = |name: &str| {
            clip.tracks
                .iter()
                .any(|t| t.node.eq_ignore_ascii_case(name))
        };
        let turns = (skeleton.names.iter().zip(&pose.local))
            .filter(|(name, _)| in_hand(name) && keyed(name))
            .map(|(name, joint)| (name.clone(), joint.turn))
            .collect();
        let both = matches!(held, "rifle" | "heavy" | "staff");
        let second = (|| {
            let find = |name: &str| skeleton.joint(name);
            let palm = pose
                .at(find("lhand_g")?)
                .lerp(pose.at(find("lbfngrb_g")?), PALM);
            let hand = pose.global[find("rhand_g")?].turn;
            Some(hand.inverse() * (palm - pose.at(find("rhand")?)))
        })();
        Ready {
            held: held.into(),
            turns,
            second: second.filter(|s| both && s.length() < 0.7),
        }
    }
}

/// Whether a node is a finger or holds a weapon.
fn in_hand(name: &str) -> bool {
    matches!(name, "lhand" | "rhand")
        || name.len() > 2
            && name.ends_with("_g")
            && (name[2..].starts_with("fngr") || name[1..].starts_with("thumb"))
}

/// Where the palm is on the way from the wrist to the middle knuckle.
const PALM: f32 = 0.6;
/// A weapon turns this far in the hand so that the other hand finds it
/// (radians).
const AIMS: f32 = 0.8;

/// The head's joints, which are in a model of their own.
struct Neck {
    /// The turn of the head's joint under the neck's, in two steps.
    between: Quat,
    rest: Quat,
}

struct Arm {
    collar: usize,
    upper: usize,
    fore: usize,
    hand: usize,
    /// The thumb first: the base and the tip.
    fingers: [Option<[usize; 2]>; 5],
}

struct Leg {
    thigh: usize,
    shin: usize,
    foot: usize,
    toe: Option<usize>,
}

/// Hands nearer than the first distance keep their places to each other, and
/// hands farther apart than the second do not (metres).
const TOGETHER: (f32, f32) = (0.25, 0.55);
/// A clip that begins farther from its middle than this (metres), or turned
/// farther from the front (radians), is put right.
const AWAY: f32 = 0.3;
const AHEAD: f32 = 1.05;

impl Target {
    pub fn new(body: Skeleton, head: Option<&Skeleton>) -> Result<Target, String> {
        let find = |name: &str| {
            body.joint(name)
                .ok_or_else(|| format!("the body has no {name}"))
        };
        let mut arms = Vec::new();
        let mut legs = Vec::new();
        for side in ["l", "r"] {
            let named = |name: &str| find(&format!("{side}{name}"));
            let finger = |name: &str| {
                Some([
                    named(&format!("{name}b_g")).ok()?,
                    named(&format!("{name}t_g")).ok()?,
                ])
            };
            arms.push(Arm {
                collar: named("collar_g")?,
                upper: named("bicep_g")?,
                fore: named("forearm_g")?,
                hand: named("hand_g")?,
                fingers: ["thumb", "afngr", "bfngr", "cfngr", "dfngr"].map(finger),
            });
            legs.push(Leg {
                thigh: named("thigh_g")?,
                shin: named("shin_g")?,
                foot: named("foot_g")?,
                toe: named("foott_g").ok(),
            });
        }
        let head = head.and_then(|head| {
            let (neck, turned) = (head.joint("neck_g")?, head.joint("head_g")?);
            let between = head.rest_global[neck].turn.inverse()
                * head.rest_global[turned].turn
                * head.rest[turned].turn.inverse();
            Some(Neck {
                between,
                rest: head.rest_global[turned].turn,
            })
        });
        let two = |mut v: Vec<Arm>| -> Option<[Arm; 2]> { Some([v.remove(0), v.remove(0)]) };
        let arms = two(arms).ok_or("arms")?;
        let right = legs.remove(1);
        let left = legs.remove(0);
        Ok(Target {
            root: find("rootdummy")?,
            pelvis: find("pelvis_g")?,
            torso: find("torso_g")?,
            chest: find("torsoupr_g")?,
            neck: body.joint("neck_g"),
            head,
            arms,
            legs: [left, right],
            weapon: body.joint("rhand"),
            skeleton: body,
            ready: Vec::new(),
        })
    }

    /// How much a body lies (0 to 1), and how high its lowest point is over
    /// the floor.
    fn lies(&self, pose: &Pose) -> (f32, f32) {
        let hips = pose.at(self.pelvis).z / self.at(self.pelvis).z;
        let chest = [0, 1].map(|s| pose.at(self.arms[s].upper).z / self.at(self.arms[s].upper).z);
        let lies = smooth(0.5, 0.3, hips) * smooth(0.5, 0.35, 0.5 * (chest[0] + chest[1]));
        let mut points = vec![(self.pelvis, 0.11), (self.chest, 0.11)];
        for (arm, leg) in self.arms.iter().zip(&self.legs) {
            points.extend([(arm.upper, 0.07), (arm.fore, 0.045), (arm.hand, 0.035)]);
            points.extend([(leg.shin, 0.055), (leg.foot, 0.05)]);
        }
        let low = points
            .iter()
            .map(|&(joint, round)| pose.at(joint).z - round)
            .fold(f32::MAX, f32::min);
        (lies, low)
    }

    fn at(&self, joint: usize) -> Vec3 {
        self.skeleton.rest_global[joint].at
    }

    fn turn(&self, joint: usize) -> Quat {
        self.skeleton.rest_global[joint].turn
    }
}

/// A turn that takes X along `along` and Y as near to `side` as it goes.
fn frame(along: Vec3, side: Vec3) -> Quat {
    let x = along.normalize_or(Vec3::X);
    let y = (side - x * side.dot(x)).normalize_or(x.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))).normalize()
}

/// The turn that lays the limb `to` of our skeleton along the limb `from` of
/// the clip's, both at rest. Each limb is its direction and its front.
fn laid(from: (Vec3, Vec3), to: (Vec3, Vec3)) -> Quat {
    (frame(from.0, from.1) * frame(to.0, to.1).inverse()).normalize()
}

/// The turn about the way up that takes `to` to `from`.
fn heading(from: Vec3, to: Vec3) -> Quat {
    let (a, b) = (
        to.with_z(0.0).normalize_or_zero(),
        from.with_z(0.0).normalize_or_zero(),
    );
    if a == Vec3::ZERO || b == Vec3::ZERO {
        return Quat::IDENTITY;
    }
    Quat::from_rotation_z(a.cross(b).z.atan2(a.dot(b)))
}

/// For each of our joints, the clip's joint that turns it and the turn
/// between the two at rest, with our own rest already in it.
struct Turned {
    joint: usize,
    from: usize,
    rest: Quat,
}

/// The clip `motion` on `target`.
pub fn fit(motion: &Motion, target: &Target, how: &How) -> Result<Clip, String> {
    let human = Human::of(motion)?;
    let up = human.upright;
    let stood = |j: Joint| Joint {
        at: up * j.at,
        turn: (up * j.turn).normalize(),
    };
    let rest: Vec<Joint> = motion.bones.iter().map(|b| stood(b.rest)).collect();
    let at = |j: usize| rest[j].at;
    // Sizes come from the legs. A clip may be in metres or in centimetres.
    let long = |l: &Limbs| at(l.thigh).distance(at(l.shin)) + at(l.shin).distance(at(l.foot));
    let source_leg = 0.5 * (long(&human.sides[0]) + long(&human.sides[1]));
    let ours = |l: &Leg| {
        target.at(l.thigh).distance(target.at(l.shin))
            + target.at(l.shin).distance(target.at(l.foot))
    };
    let size = 0.5 * (ours(&target.legs[0]) + ours(&target.legs[1])) / source_leg.max(1e-6);
    if !(size.is_finite() && size > 0.0) {
        return Err("the skeleton has no legs".into());
    }

    let mut turned: Vec<Turned> = Vec::new();
    for (arm, limbs) in target.arms.iter().zip(&human.sides) {
        arm_turns(&mut turned, target, arm, limbs, &at);
    }
    let mut feet = Vec::new();
    for (leg, limbs) in target.legs.iter().zip(&human.sides) {
        for (joint, next, from, on) in [
            (leg.thigh, leg.shin, limbs.thigh, limbs.shin),
            (leg.shin, leg.foot, limbs.shin, limbs.foot),
        ] {
            let lay = laid(
                (at(on) - at(from), Vec3::Y),
                (target.at(next) - target.at(joint), Vec3::Y),
            );
            turned.push(Turned {
                joint,
                from,
                rest: lay * target.turn(joint),
            });
        }
        let lay = match (limbs.toe, leg.toe) {
            (Some(from), Some(to)) => heading(
                at(from) - at(limbs.foot),
                target.at(to) - target.at(leg.foot),
            ),
            _ => Quat::IDENTITY,
        };
        turned.push(Turned {
            joint: leg.foot,
            from: limbs.foot,
            rest: lay * target.turn(leg.foot),
        });
        if let Some(toe) = leg.toe {
            turned.push(Turned {
                joint: toe,
                from: limbs.toe.unwrap_or(limbs.foot),
                rest: lay * target.turn(toe),
            });
        }
        feet.push(limbs);
    }

    // The clip's frames, standing upright.
    let mut motion = motion.clone();
    let mended = mend(&mut motion, &human);
    let rate = how
        .rate
        .unwrap_or_else(|| if fast(&motion, &human) { 60.0 } else { 30.0 });
    let count = ((motion.length() * rate).round() as usize).max(1) + 1;
    let step = motion.length() / (count - 1) as f32;
    let mut frames: Vec<Vec<Joint>> = (0..count)
        .map(|i| motion.at(i as f32 * step).into_iter().map(stood).collect())
        .collect();
    ahead(&mut frames, &rest, &human, size);
    let floor = floor(&rest, &frames, &human);
    let middle = |joints: &[Joint], f: fn(&Limbs) -> usize| {
        0.5 * (joints[f(&human.sides[0])].at + joints[f(&human.sides[1])].at)
    };
    let mut speed = Vec3::ZERO;
    if how.in_place && motion.length() > 0.0 {
        let (first, last) = (&frames[0], &frames[count - 1]);
        speed = (middle(last, |l| l.thigh) - middle(first, |l| l.thigh)).with_z(0.0) * size
            / motion.length();
    }
    let start = middle(&rest, |l| l.thigh).with_z(floor);
    let ground = floor_at_rest(&rest, &human, floor);
    let hips_over = (middle(&rest, |l| l.thigh).z - ground) * size;
    let slides = plant(
        &frames,
        &rest,
        &human,
        (ground, floor),
        (size, step, how.looped),
    );

    // The place on the clip's back that our chest turns about.
    let shoulders = middle(&rest, |l| l.upper);
    let hips = middle(&rest, |l| l.thigh);
    let our_hips = 0.5 * (target.at(target.legs[0].thigh) + target.at(target.legs[1].thigh));
    let our_shoulders = 0.5 * (target.at(target.arms[0].upper) + target.at(target.arms[1].upper));
    let share = (target.at(target.chest).z - our_hips.z) / (our_shoulders.z - our_hips.z).max(0.1);
    let waist = hips.lerp(shoulders, share);
    let spine: Vec<usize> = std::iter::once(human.hips)
        .chain(human.spine.iter().copied())
        .collect();
    let bend = (spine.iter().rposition(|&j| at(j).z <= waist.z)).unwrap_or(0);
    let bend = spine[bend.min(spine.len() - 1)];
    let chest = human.spine[human.spine.len() - 1];
    let away =
        |joint: usize, now: &[Joint]| (now[joint].turn * rest[joint].turn.inverse()).normalize();

    let mut moved: Vec<usize> = vec![target.root, target.pelvis, target.torso, target.chest];
    moved.extend(target.neck);
    moved.extend(turned.iter().map(|t| t.joint));
    let mut turns: Vec<(String, Vec<Quat>)> = moved
        .iter()
        .map(|&j| (target.skeleton.names[j].clone(), Vec::with_capacity(count)))
        .collect();
    let mut heads = Vec::with_capacity(count);
    let mut root = Vec::with_capacity(count);
    let links = human.links(&motion);
    let mut own = Vec::with_capacity(count);
    let mut lies = Vec::with_capacity(count);
    let mut second = Vec::with_capacity(count);
    let arm_size = {
        let theirs = |l: &Limbs| at(l.upper).distance(at(l.fore)) + at(l.fore).distance(at(l.hand));
        let ours = |a: &Arm| {
            target.at(a.upper).distance(target.at(a.fore))
                + target.at(a.fore).distance(target.at(a.hand))
        };
        ours(&target.arms[0]) / theirs(&human.sides[0]).max(1e-6)
    };
    for (i, now) in frames.iter().enumerate() {
        let mut pose = Pose::new(&target.skeleton, target.skeleton.rest.clone());
        let seat = away(human.hips, now);
        pose.turn(target.root, seat * target.turn(target.root));
        pose.update();
        let gone = start + speed / size * (i as f32 * step);
        // The seat stays over the feet as the clip has it.
        let wanted = (middle(now, |l| l.thigh) - gone) * size + our_hips - Vec3::Z * hips_over;
        let is = 0.5 * (pose.at(target.legs[0].thigh) + pose.at(target.legs[1].thigh));
        pose.shift(target.root, wanted - is);
        let upper = away(chest, now);
        pose.turn(
            target.torso,
            near(seat, upper, 0.5) * target.turn(target.torso),
        );
        pose.update();
        pose.turn(target.chest, upper * target.turn(target.chest));
        pose.update();
        // The shoulders lie from the waist as the clip has them.
        let pivot = now[bend].at + away(bend, now) * (waist - at(bend));
        let to = middle(now, |l| l.upper) - pivot;
        let has = 0.5 * (pose.at(target.arms[0].collar) + pose.at(target.arms[1].collar))
            - pose.at(target.chest);
        let rest_to = shoulders - waist;
        let rest_has = 0.5 * (target.at(target.arms[0].collar) + target.at(target.arms[1].collar))
            - target.at(target.chest);
        let lean = Quat::from_rotation_arc(
            rest_to.normalize_or(Vec3::Z),
            rest_has.normalize_or(Vec3::Z),
        );
        let to = upper * lean * upper.inverse() * to;
        let swing = Quat::from_rotation_arc(has.normalize_or(Vec3::Z), to.normalize_or(Vec3::Z));
        let turn = pose.global[target.chest].turn;
        pose.turn(target.chest, swing * turn);
        pose.update();
        if let Some(neck) = target.neck {
            let from = human.neck.last().copied().unwrap_or(chest);
            pose.turn(neck, away(from, now) * target.turn(neck));
            pose.update();
        }
        for t in &turned {
            pose.turn(t.joint, away(t.from, now) * t.rest);
            pose.update();
        }
        for ((leg, limbs), slides) in target.legs.iter().zip(&human.sides).zip(&slides) {
            let foot = away(limbs.foot, now);
            let sole = |ankle: f32| foot * Vec3::new(0.0, 0.0, ankle);
            let goal = (now[limbs.foot].at + slides[i] - gone - sole(at(limbs.foot).z - ground))
                * size
                + our_hips.with_z(0.0)
                + sole(target.at(leg.foot).z);
            let turn = pose.global[leg.foot].turn;
            let toe = leg.toe.map(|t| pose.global[t].turn);
            reach(
                &mut pose,
                [leg.thigh, leg.shin, leg.foot],
                goal,
                seat * Vec3::Y,
            );
            pose.turn(leg.foot, turn);
            pose.update();
            if let (Some(joint), Some(turn)) = (leg.toe, toe) {
                pose.turn(joint, turn);
                pose.update();
            }
        }
        meet(&mut pose, target, now, &human, arm_size);
        lies.push(target.lies(&pose));
        let right = &target.arms[1];
        let held = target.weapon.map_or(right.hand, |w| w);
        second.push(
            pose.global[right.hand].turn.inverse()
                * (palm_of(&pose, &target.arms[0], true) - pose.at(held)),
        );
        for (joint, (_, turns)) in moved.iter().zip(&mut turns) {
            push(turns, pose.local[*joint].turn);
        }
        if let (Some(head), Some(neck), Some(from)) = (&target.head, target.neck, human.head) {
            let hook = target.turn(neck) * target.skeleton.rest[neck].turn.inverse();
            let above = pose.global[neck].turn * head.between;
            push(
                &mut heads,
                (above.inverse() * away(from, now) * hook * head.rest).normalize(),
            );
        }
        root.push(pose.local[target.root].at - target.skeleton.rest[target.root].at);
        let place = |j: usize| (now[j].at - gone) * size + our_hips.with_z(0.0);
        own.push(links.iter().map(|&(a, b)| [place(a), place(b)]).collect());
    }
    if !heads.is_empty() {
        turns.push(("head_g".into(), heads));
    }
    // A body that lies when the clip begins or ends lies on the floor.
    let ends = [lies[0], lies[count - 1]].map(|(lies, over)| (lies > 0.3).then_some(-over / lies));
    if let Some(from) = ends[0].or(ends[1]) {
        let to = ends[1].unwrap_or(from);
        for (i, (at, (lies, _))) in root.iter_mut().zip(&lies).enumerate() {
            at.z += lies * (from + (to - from) * i as f32 / (count - 1) as f32);
        }
    }
    let mut clip = Clip {
        name: motion.name.clone(),
        step,
        turns,
        root,
        speed,
        own,
        mended,
    };
    if let Some(ready) = how.ready {
        // The weapon points to where the clip has the other hand.
        let mean = second.iter().map(|s| s.normalize_or_zero()).sum::<Vec3>() / count as f32;
        let aim = ready
            .second
            .filter(|_| mean.length() > 0.93)
            .map_or(Quat::IDENTITY, |there| {
                let aim = Quat::from_rotation_arc(there.normalize_or(Vec3::Y), mean.normalize());
                let far = aim.angle_between(Quat::IDENTITY);
                Quat::IDENTITY.slerp(aim, (AIMS / far.max(AIMS)).min(1.0))
            });
        clip.hold(ready, aim);
    }
    Ok(clip)
}

/// Whether a limb goes so fast that 30 keys a second would miss much of it.
fn fast(motion: &Motion, human: &Human) -> bool {
    let limbs: Vec<usize> = human
        .sides
        .iter()
        .flat_map(|l| [l.upper, l.fore, l.thigh, l.shin])
        .collect();
    let most = FAST * motion.step;
    let quick = |pair: &[Vec<Joint>]| {
        limbs
            .iter()
            .any(|&j| pair[0][j].turn.angle_between(pair[1][j].turn) > most)
    };
    motion.frames.windows(2).filter(|pair| quick(pair)).count() > 1
}

/// Radians each second.
const FAST: f32 = 12.0;

/// Motion capture now and then turns a foot round for some frames. No ankle
/// goes that far, so the foot goes from its last good turn to its next one.
fn mend(motion: &mut Motion, human: &Human) -> usize {
    let mut mended = 0;
    for limbs in &human.sides {
        let rest =
            motion.bones[limbs.shin].rest.turn.inverse() * motion.bones[limbs.foot].rest.turn;
        let under = |frame: &[Joint]| {
            (frame[limbs.shin].turn.inverse() * frame[limbs.foot].turn).normalize()
        };
        let good: Vec<bool> = motion
            .frames
            .iter()
            .map(|f| under(f).angle_between(rest) < ANKLE)
            .collect();
        let bad = good.iter().filter(|g| !**g).count();
        // When most of it is so, that is how the skeleton is.
        if bad == 0 || bad * 3 > good.len() {
            continue;
        }
        mended += bad;
        // The frames next to a bad one are on the way to it.
        let sound = |i: usize| (i.saturating_sub(2)..(i + 3).min(good.len())).all(|k| good[k]);
        let kept: Vec<usize> = (0..good.len()).filter(|&i| sound(i)).collect();
        for i in (0..good.len()).filter(|&i| !sound(i)) {
            let before = kept.iter().rev().find(|&&k| k < i).or(kept.first());
            let after = kept.iter().find(|&&k| k > i).or(kept.last());
            let (Some(&a), Some(&b)) = (before, after) else {
                continue;
            };
            let t = if b > a {
                (i.max(a) - a) as f32 / (b - a) as f32
            } else {
                0.0
            };
            let turn = near(
                under(&motion.frames[a]),
                under(&motion.frames[b]),
                t.min(1.0),
            );
            let turn = (motion.frames[i][limbs.shin].turn * turn).normalize();
            let by = turn * motion.frames[i][limbs.foot].turn.inverse();
            let ankle = motion.frames[i][limbs.foot].at;
            for joint in [Some(limbs.foot), limbs.toe].into_iter().flatten() {
                let j = &mut motion.frames[i][joint];
                *j = Joint {
                    at: ankle + by * (j.at - ankle),
                    turn: (by * j.turn).normalize(),
                };
            }
        }
    }
    mended
}

/// How far an ankle turns at most (radians).
const ANKLE: f32 = 1.75;

/// Adds a turn, on the same side of the sphere as the one before.
fn push(turns: &mut Vec<Quat>, turn: Quat) {
    let turn = turn.normalize();
    let same = turns.last().is_none_or(|last| last.dot(turn) >= 0.0);
    turns.push(if same { turn } else { -turn });
}

fn arm_turns(
    turned: &mut Vec<Turned>,
    target: &Target,
    arm: &Arm,
    limbs: &Limbs,
    at: &dyn Fn(usize) -> Vec3,
) {
    if let Some(from) = limbs.clavicle {
        turned.push(Turned {
            joint: arm.collar,
            from,
            rest: target.turn(arm.collar),
        });
    }
    for (joint, next, from, on) in [
        (arm.upper, arm.fore, limbs.upper, limbs.fore),
        (arm.fore, arm.hand, limbs.fore, limbs.hand),
    ] {
        let lay = laid(
            (at(on) - at(from), Vec3::Y),
            (target.at(next) - target.at(joint), Vec3::Y),
        );
        turned.push(Turned {
            joint,
            from,
            rest: lay * target.turn(joint),
        });
    }
    // The hand's direction goes to its middle knuckle, and its front is the
    // side of the thumb.
    let ours = |f: usize| arm.fingers[f].map(|[b, _]| target.at(b));
    let theirs = |f: usize| limbs.fingers[f][0].map(at);
    let hand = |wrist: Vec3, elbow: Vec3, knuckles: [Option<Vec3>; 3]| {
        let along = knuckles[1]
            .or(knuckles[0])
            .map_or(wrist - elbow, |k| k - wrist);
        let front = match (knuckles[0], knuckles[2]) {
            (Some(a), Some(d)) => a - d,
            _ => Vec3::Y,
        };
        (along, front)
    };
    let little = |f: &dyn Fn(usize) -> Option<Vec3>| f(4).or_else(|| f(3));
    let known = theirs(1).is_some();
    let their = hand(
        at(limbs.hand),
        at(limbs.fore),
        [theirs(1), theirs(2), little(&theirs)],
    );
    let our = if known {
        hand(
            target.at(arm.hand),
            target.at(arm.fore),
            [ours(1), ours(2), little(&ours)],
        )
    } else {
        // Without fingers the hand goes on from the forearm.
        let along = ours(2).map_or(Vec3::X, |k| k - target.at(arm.hand));
        (along, Vec3::Y)
    };
    let lay = laid(their, our);
    turned.push(Turned {
        joint: arm.hand,
        from: limbs.hand,
        rest: lay * target.turn(arm.hand),
    });
    for (f, joints) in arm.fingers.iter().enumerate() {
        let (Some([base, tip]), [Some(first), Some(second), third]) = (*joints, limbs.fingers[f])
        else {
            continue;
        };
        // Fingers bend about the line across the knuckles.
        let long = target.at(tip) - target.at(base);
        let lay = laid((at(second) - at(first), their.1), (long, our.1));
        turned.push(Turned {
            joint: base,
            from: first,
            rest: lay * target.turn(base),
        });
        let next = third.map_or(at(second) - at(first), |t| at(t) - at(second));
        // Our tip rests in line with the first part.
        let lay = laid((next, their.1), (long, our.1));
        turned.push(Turned {
            joint: tip,
            from: second,
            rest: lay * target.turn(tip),
        });
    }
}

/// How high the clip's floor is. A file that stands on 0 at rest has it there.
/// Motion capture has none at rest, so its lowest step tells.
fn floor(rest: &[Joint], frames: &[Vec<Joint>], human: &Human) -> f32 {
    let low = |joints: &[Joint]| {
        human
            .sides
            .iter()
            .map(|l| {
                joints[l.foot]
                    .at
                    .z
                    .min(l.toe.map_or(f32::MAX, |t| joints[t].at.z))
            })
            .fold(f32::MAX, f32::min)
    };
    let tall = rest[human.sides[0].upper].at.z - low(rest);
    let at_rest = low(rest);
    if at_rest > -0.01 * tall && at_rest < 0.09 * tall {
        return 0.0;
    }
    // The feet's joints are over the sole by what they are at rest: 1.5% of
    // the height for the ball.
    let mut lows: Vec<f32> = frames.iter().map(|f| low(f)).collect();
    lows.sort_by(f32::total_cmp);
    lows[lows.len() / 50] - 0.015 * tall
}

/// Where the floor is under the skeleton at rest.
fn floor_at_rest(rest: &[Joint], human: &Human, floor: f32) -> f32 {
    let low = (human.sides.iter())
        .map(|l| {
            rest[l.foot]
                .at
                .z
                .min(l.toe.map_or(f32::MAX, |t| rest[t].at.z))
        })
        .fold(f32::MAX, f32::min);
    let tall = rest[human.sides[0].upper].at.z - low;
    if floor == 0.0 && low > -0.01 * tall {
        0.0
    } else {
        low - 0.015 * tall
    }
}

/// Motion capture begins wherever the actor stood in the room. Such a clip is
/// moved and turned so that it begins over the skeleton at rest, facing
/// ahead.
fn ahead(frames: &mut [Vec<Joint>], rest: &[Joint], human: &Human, size: f32) {
    let middle = |joints: &[Joint]| {
        0.5 * (joints[human.sides[0].thigh].at + joints[human.sides[1].thigh].at)
    };
    let first = &frames[0];
    let (from, to) = (middle(first).with_z(0.0), middle(rest).with_z(0.0));
    let across =
        |joints: &[Joint]| joints[human.sides[1].thigh].at - joints[human.sides[0].thigh].at;
    let turn = heading(across(rest), across(first));
    let turned = turn.angle_between(Quat::IDENTITY) > AHEAD;
    if !turned && from.distance(to) * size < AWAY {
        return;
    }
    let turn = if turned { turn } else { Quat::IDENTITY };
    for joint in frames.iter_mut().flatten() {
        *joint = Joint {
            at: turn * (joint.at - from) + to,
            turn: (turn * joint.turn).normalize(),
        };
    }
}

/// Turns two joints so that the third reaches `goal`.
fn reach(pose: &mut Pose, [a, b, c]: [usize; 3], goal: Vec3, front: Vec3) {
    let points = [a, b, c].map(|j| pose.at(j));
    let Some([first, second]) = two_bone(points, goal, front * 0.01, None) else {
        return;
    };
    let turns = [a, b, c].map(|j| pose.global[j].turn);
    pose.turn(a, first * turns[0]);
    pose.update();
    pose.turn(b, second * first * turns[1]);
    pose.update();
    pose.turn(c, turns[2]);
    pose.update();
}

/// The palm of our hand, or the wrist for a clip that has no fingers.
fn palm_of(pose: &Pose, arm: &Arm, known: bool) -> Vec3 {
    match arm.fingers[2] {
        Some([base, _]) if known => pose.at(arm.hand).lerp(pose.at(base), PALM),
        _ => pose.at(arm.hand),
    }
}

/// Hands that are near each other in the clip are as near on our body.
fn meet(pose: &mut Pose, target: &Target, now: &[Joint], human: &Human, size: f32) {
    let palm = |l: &Limbs| {
        l.fingers[2][0].map_or(now[l.hand].at, |k| now[l.hand].at.lerp(now[k].at, PALM))
    };
    let theirs = (palm(&human.sides[0]) - palm(&human.sides[1])) * size;
    let near = smooth(TOGETHER.1, TOGETHER.0, theirs.length());
    if near <= 0.0 {
        return;
    }
    let known = human.sides.iter().all(|l| l.fingers[2][0].is_some());
    let is = palm_of(pose, &target.arms[0], known) - palm_of(pose, &target.arms[1], known);
    let by = 0.5 * near * (theirs - is);
    for (arm, by) in target.arms.iter().zip([by, -by]) {
        let goal = pose.at(arm.hand) + by;
        reach(pose, [arm.upper, arm.fore, arm.hand], goal, Vec3::ZERO);
    }
}
