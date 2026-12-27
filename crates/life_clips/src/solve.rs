//! A clip's targets solved onto a body: the hips, chest and head turn as
//! the author's do, the feet stand where they stood in the clip and the
//! hands reach the same places, with the body's own limbs in between. The
//! method is the author's (`tools/life_clips/rig.py`).

use asset_odyssey::anim::{AnimationIr, NodeTrack};
use glam::{Quat, Vec2, Vec3};

use crate::body::{Body, Node, frame, hand_axes};
use crate::clip::{Clip, Side, author};
use crate::joints::Limbs;

/// How far (degrees) the bones of a finger and of the thumb have turned
/// against the hand in a fist, one after the other, for a hand whose fingers
/// have two joints and for one whose fingers have three. How much more each
/// finger closes than the index one.
const CURL: [&[f32]; 2] = [&[78.0, 173.0], &[78.0, 158.0, 205.0]];
const THUMB: [&[f32]; 2] = [&[28.0, 68.0], &[14.0, 40.0, 75.0]];
const CURL_MORE: [f32; 4] = [1.0, 1.05, 1.1, 1.15];

/// The one of `kinds` for a finger of `joints` joints.
fn closed(kinds: [&[f32]; 2], joints: usize) -> &[f32] {
    kinds[usize::from(joints > 2)]
}
/// How far the jaw opens (degrees), and how much of the head's turn against
/// the chest the middle of the neck takes.
const JAW: f32 = 11.0;
const NECK: f32 = 0.45;

/// Whoever has shorter arms than the clip's author leans over to what a hand
/// touches: in how many steps that is found, how far the trunk goes at most
/// (radians), and how long before and after (s).
const LEANS: usize = 10;
const FURTHEST_LEAN: f32 = 0.4;
const REACHES: f32 = 0.3;

/// A body in one frame: each node's place and turn, and by how many metres
/// each hand and foot was out of reach (left hand, right hand, left foot,
/// right foot).
#[derive(Debug, Clone)]
pub struct Pose {
    pub place: Vec<Vec3>,
    /// From the body's axes, not from rest.
    pub turn: Vec<Quat>,
    pub short: [f32; 4],
    /// The head's turn against the chest, for a head of its own.
    pub neck: Quat,
    pub head: Quat,
}

fn about(axis: Vec3, degrees: f32) -> Quat {
    Quat::from_axis_angle(axis, degrees.to_radians())
}

/// A limb of two bones, bent.
struct Bent {
    joint: Vec3,
    end: Vec3,
    /// The axis its joint bends about. It stays the same however far the
    /// limb folds, where the way the joint points can lie along a bone.
    across: Vec3,
    /// How far its target was out of reach.
    short: f32,
}

impl Bent {
    /// The frame of the bone along `bone`, its second axis the side the
    /// joint bends out to.
    fn frame(&self, bone: Vec3) -> Quat {
        frame(bone, self.across.cross(bone))
    }
}

/// Two bones from `root` toward `target`, bent toward `pole`: the middle
/// joint, the end, and how far the target was out of reach.
fn two_bones(root: Vec3, target: Vec3, pole: Vec3, (a, b): (f32, f32)) -> Bent {
    let to = target - root;
    let far = to.length();
    let d = far.clamp((a - b).abs() + 1e-3, (a + b) * 0.9995);
    let way = to / far.max(1e-6);
    let out = (pole - way * pole.dot(way)).normalize_or(way.any_orthonormal_vector());
    let cos = (a * a + d * d - b * b) / (2.0 * a * d);
    let middle = root + way * (a * cos) + out * (a * (1.0 - cos * cos).max(0.0).sqrt());
    Bent {
        joint: middle,
        end: root + way * d,
        across: way.cross(out),
        short: (far - d).max(0.0),
    }
}

/// `turn`'s part about `axis` (radians).
fn twist(turn: Quat, axis: Vec3) -> f32 {
    let turn = if turn.w < 0.0 { -turn } else { turn };
    2.0 * f32::atan2(turn.xyz().dot(axis), turn.w)
}

/// `y` of the clip on a body whose fixed point behind it (a wall's face,
/// `at`) lies `theirs` from it where the author's lay `ours`; ahead of the
/// origin places go with the legs' length.
fn behind(y: f32, ratio: f32, at: Option<(f32, f32)>) -> f32 {
    match at {
        Some((ours, theirs)) if y < 0.0 && ours != 0.0 => y * theirs / ours,
        _ => y * ratio,
    }
}

struct Solver<'a> {
    clip: &'a Clip,
    body: &'a Body,
    ratio: f32,
}

impl Solver<'_> {
    /// The hips' place on this body: as high over the ground, the seat or
    /// the wall as its own thickness has it.
    fn hips(&self, k: usize) -> (Vec3, Quat) {
        let (at, turn) = self.clip.hips(k);
        let (body, clip) = (self.body, self.clip);
        let wall = clip.wall.map(|w| (w + author::BACK, w + body.back));
        let stand = body.stand();
        let z = match clip.seat {
            Some(seat) => {
                let (low, down) = (seat + author::SEAT, seat + body.seat);
                down + (at.z - low) * (stand - down) / (author::STAND - low)
            }
            None => stand + (at.z - author::STAND) * self.ratio,
        };
        let y = behind(at.y, self.ratio, wall);
        let (aside, full) = body.aside;
        let x = at.x * self.ratio + aside * (at.x / full).clamp(0.0, 1.0);
        (Vec3::new(x, y, z), turn)
    }

    /// The ankle's place and the foot's turn: the ball of the foot stands
    /// where the author's did.
    fn foot(&self, side: Side, k: usize) -> (Vec3, Quat) {
        let foot = self.clip.foot(side);
        let (at, turn) = (foot.at(k), foot.turn(k));
        let ball = Vec3::new(0.0, author::BALL, author::SOLE - author::ANKLE);
        let on = at + turn * ball;
        let on = Vec3::new(
            on.x * self.ratio,
            behind(on.y, self.ratio, self.clip.wall.map(|w| (w, w))),
            author::SOLE + (on.z - author::SOLE) * self.ratio,
        );
        let own = Vec3::new(0.0, self.body.ball, author::SOLE - self.body.ankle);
        (on - turn * own, turn)
    }

    /// The hips lifted onto a kneeling knee and lowered to what the
    /// planted legs reach.
    fn settle(&self, k: usize, (mut hips, turn): (Vec3, Quat), feet: &[(Vec3, Quat); 2]) -> Vec3 {
        let body = self.body;
        let joint = |side: Side| body.nodes[body.limbs(side).thigh].place - body.hips;
        for kneel in &self.clip.kneel {
            let hip = hips + turn * joint(kneel.side);
            let at = Vec2::new(kneel.at[0], kneel.at[1]) * self.ratio;
            let away = hip.truncate().distance_squared(at);
            let up = body.knee + ((body.thigh * 0.999).powi(2) - away).max(0.0).sqrt();
            hips.z += (up - hip.z) * kneel.on[k];
        }
        for _ in 0..4 {
            let mut low = 0.0_f32;
            for side in Side::BOTH {
                if self.clip.foot(side).on[k] == 0 {
                    continue;
                }
                let hip = hips + turn * joint(side);
                let to = feet[usize::from(side == Side::R)].0 - hip;
                let reach = ((body.thigh + body.shin) * 0.998).powi(2);
                let most = (reach - to.truncate().length_squared()).max(0.01).sqrt();
                low = low.max(-to.z - most);
            }
            if low < 1e-4 {
                break;
            }
            hips.z -= low;
        }
        hips
    }

    fn pose(&self, k: usize) -> Pose {
        let (body, clip) = (self.body, self.clip);
        let feet = Side::BOTH.map(|side| self.foot(side, k));
        let (at, hips_turn) = self.hips(k);
        let hips = self.settle(k, (at, hips_turn), &feet);
        let head = clip.head(k);
        // Each driven node's turn from rest.
        let mut turns: Vec<Option<Quat>> = vec![None; body.nodes.len()];
        turns[body.joints.root] = Some(hips_turn);
        if let Some(head_node) = body.joints.head {
            turns[head_node] = Some(head);
        }
        let root = hips - hips_turn * (body.hips - body.nodes[body.joints.root].place);
        let mut pose = Pose {
            place: vec![Vec3::ZERO; body.nodes.len()],
            turn: vec![Quat::IDENTITY; body.nodes.len()],
            short: [0.0; 4],
            neck: Quat::IDENTITY,
            head: Quat::IDENTITY,
        };
        self.trunk(k, Vec3::ZERO, &mut turns, &mut pose);
        body.spread(&turns, root, &mut pose);
        for side in Side::BOTH {
            let i = usize::from(side == Side::R);
            pose.short[2 + i] = self.leg(side, k, feet[i], &pose, &mut turns);
        }
        body.spread(&turns, root, &mut pose);
        // Whoever cannot reach what a hand touches leans over to it.
        let mut lean = Vec3::ZERO;
        for _ in 0..LEANS {
            self.arms(k, root, &mut turns, &mut pose);
            let more = self.leans(k, &pose);
            if more.length() < 1e-3 {
                return pose;
            }
            lean = (lean + more).clamp_length_max(FURTHEST_LEAN);
            self.trunk(k, lean, &mut turns, &mut pose);
            body.spread(&turns, root, &mut pose);
        }
        self.arms(k, root, &mut turns, &mut pose);
        pose
    }

    /// The trunk, the shoulders and the neck, turned by `lean` from where
    /// the clip has them.
    fn trunk(&self, k: usize, lean: Vec3, turns: &mut [Option<Quat>], pose: &mut Pose) {
        let (joints, clip) = (&self.body.joints, self.clip);
        let (hips, head) = (clip.hips(k).1, clip.head(k));
        let chest = Quat::from_scaled_axis(lean) * clip.chest(k);
        let neck = chest.slerp(head, NECK);
        // The joints of the spine turn from the hips to the chest, and those
        // of the neck from the chest to the head, by equal parts.
        for (i, node) in joints.spine.iter().enumerate() {
            let part = (i + 1) as f32 / joints.spine.len() as f32;
            turns[*node] = Some(hips.slerp(chest, part));
        }
        for (i, node) in joints.neck.iter().enumerate() {
            let part = (i + 1) as f32 / (joints.neck.len() + 1) as f32;
            turns[*node] = Some(chest.slerp(head, 2.0 * NECK * part));
        }
        for side in Side::BOTH {
            let [up, forward] = clip.hand(side).shrug(k);
            if let Some(collar) = self.body.limbs(side).collar {
                let s = side.sign();
                turns[collar] = Some(chest * about(Vec3::Y, -s * up) * about(Vec3::Z, s * forward));
            }
        }
        (pose.neck, pose.head) = (chest.inverse() * neck, neck.inverse() * head);
    }

    /// How the trunk has to turn so that the hands that touch something get
    /// there.
    fn leans(&self, k: usize, pose: &Pose) -> Vec3 {
        let body = self.body;
        let waist = pose.place[body.joints.spine[0]];
        Side::BOTH
            .map(|side| {
                let limbs = body.limbs(side);
                let shoulder = pose.place[limbs.bicep];
                let arm = shoulder - waist;
                let there = (pose.place[limbs.hand] - shoulder).normalize_or_zero();
                let short = pose.short[usize::from(side == Side::R)];
                if short == 0.0 {
                    return Vec3::ZERO;
                }
                arm.cross(there * short) * self.touches(side, k) / arm.length_squared()
            })
            .into_iter()
            .sum()
    }

    /// How much a hand touches something at `k` that a lean brings nearer,
    /// which its own chest and head are not. It comes and goes within
    /// [`REACHES`].
    fn touches(&self, side: Side, k: usize) -> f32 {
        let (times, hand) = (&self.clip.times, self.clip.hand(side));
        let own = |i: usize| {
            [&hand.a, &hand.b].map(|held| ["head", "chest"].contains(&&*held.space[i]))
                != [false; 2]
        };
        // The frame `i` and its time. A loop goes on before its first frame
        // and after its last one, which is the first one again.
        let (k, last) = (k as isize, times.len() as isize - 1);
        let frame = |i: isize| match self.clip.loops {
            true => {
                let (round, i) = (i.div_euclid(last), i.rem_euclid(last) as usize);
                Some((i, times[i] + round as f32 * self.clip.length))
            }
            false => usize::try_from(i)
                .ok()
                .and_then(|i| Some((i, *times.get(i)?))),
        };
        let near = |&(_, t): &(usize, f32)| (t - times[k as usize]).abs() <= REACHES;
        let before = (1..).map_while(|n| frame(k - n)).take_while(near);
        let after = (0..).map_while(|n| frame(k + n)).take_while(near);
        let (mut all, mut on) = (0, 0);
        for (i, _) in before.chain(after) {
            all += 1;
            on += u32::from(hand.touch[i] != 0 && !own(i));
        }
        on as f32 / all as f32
    }

    /// Both arms.
    fn arms(&self, k: usize, root: Vec3, turns: &mut [Option<Quat>], pose: &mut Pose) {
        // A hand that holds the other arm is solved after it.
        let holds = |side: Side| {
            let hand = self.clip.hand(side);
            let arm = |space: &str| ["hand", "elbow"].iter().any(|part| space.starts_with(part));
            [&hand.a, &hand.b].map(|held| arm(&held.space[k])) != [false; 2]
        };
        let order = match holds(Side::L) {
            true => [Side::R, Side::L],
            false => Side::BOTH,
        };
        for side in order {
            let i = usize::from(side == Side::R);
            pose.short[i] = self.arm(side, k, pose, turns);
            self.body.spread(turns, root, pose);
        }
    }

    fn leg(
        &self,
        side: Side,
        k: usize,
        (ankle, turn): (Vec3, Quat),
        pose: &Pose,
        turns: &mut [Option<Quat>],
    ) -> f32 {
        let (body, limbs) = (self.body, self.body.limbs(side));
        let pole = self.clip.foot(side).knee(k);
        let hip = pose.place[limbs.thigh];
        let bent = two_bones(hip, ankle, pole, (body.thigh, body.shin));
        let rest = |a: usize, b: usize| {
            frame(body.nodes[b].place - body.nodes[a].place, Vec3::Y).inverse()
        };
        turns[limbs.thigh] = Some(bent.frame(bent.joint - hip) * rest(limbs.thigh, limbs.shin));
        turns[limbs.shin] = Some(bent.frame(bent.end - bent.joint) * rest(limbs.shin, limbs.foot));
        turns[limbs.foot] = Some(turn);
        // The toes stay on the ground under a raised heel.
        if let Some(toe) = limbs.toe {
            let ahead = turn * Vec3::Y;
            let raised = (-ahead.z).clamp(-1.0, 1.0).asin().to_degrees();
            let grounded = self.clip.foot(side).on[k] != 2;
            let bend = if grounded {
                raised.clamp(0.0, 60.0)
            } else {
                0.0
            };
            turns[toe] = Some(turn * about(Vec3::X, bend));
        }
        bent.short
    }

    /// Where `side`'s wrist and hand are in the space `name` with the place
    /// `at` in it, for this body's size.
    fn space(&self, side: Side, name: &str, pose: &Pose, at: Vec3) -> (Vec3, Quat) {
        let body = self.body;
        let turned = |node: usize| pose.turn[node] * body.nodes[node].turn.inverse();
        let of = |node: usize, ratio: Vec3| {
            let turn = turned(node);
            (pose.place[node] + turn * (at * ratio), turn)
        };
        let (root, trunk) = (body.joints.root, body.joints.chest());
        let limbs = |last: char| body.limbs(if last == 'L' { Side::L } else { Side::R });
        let last = name.chars().last().unwrap_or('L');
        match name {
            "world" => (at, Quat::IDENTITY),
            "free" => (
                pose.place[body.limbs(side).bicep] + at * body.arm_ratio(),
                Quat::IDENTITY,
            ),
            "head" => match body.joints.head {
                Some(node) => {
                    let turn = turned(node);
                    (pose.place[node] + turn * (at + body.head), turn)
                }
                None => {
                    let (chest, neck) = (turned(trunk), turned(trunk) * pose.neck);
                    let hook = (body.nodes.iter())
                        .position(|n| n.name.eq_ignore_ascii_case("headhook"))
                        .unwrap_or(trunk);
                    let place = pose.place[hook]
                        + chest * Vec3::new(0.0, -0.04, -0.015)
                        + neck * Vec3::new(0.0, 0.02, 0.1);
                    let head = neck * pose.head;
                    (place + head * at, head)
                }
            },
            "chest" => {
                let [left, right] = Side::BOTH.map(|side| body.nodes[body.limbs(side).bicep].place);
                let turn = turned(trunk);
                let middle =
                    pose.place[trunk] + turn * ((left + right) / 2.0 - body.nodes[trunk].place);
                // The author's chest joint is 0.126 m under its shoulders
                // and 0.06 m ahead of them.
                (
                    middle + turn * ((at + Vec3::new(0.0, 0.06, -0.126)) * body.arm_ratio()),
                    turn,
                )
            }
            "hips" => {
                let turn = turned(root);
                (
                    pose.place[root] + turn * (body.hips - body.nodes[root].place + at),
                    turn,
                )
            }
            _ if name.starts_with("thigh") => of(
                limbs(last).thigh,
                Vec3::new(1.0, 1.0, body.thigh / author::THIGH),
            ),
            _ if name.starts_with("knee") => of(
                limbs(last).shin,
                Vec3::new(1.0, 1.0, body.shin / author::SHIN),
            ),
            _ if name.starts_with("elbow") => self.along(
                limbs(last),
                pose,
                at * Vec3::new(body.fore / author::FOREARM, 1.0, 1.0),
                last,
            ),
            _ if name.starts_with("hand") => {
                let limbs = limbs(last);
                // The author's hand rests with its fingers out to the side
                // and its palm down.
                let turn = turned(limbs.hand) * limbs.hand_rest * author_hand(last).inverse();
                (pose.place[limbs.hand] + turn * at, turn)
            }
            _ => (at, Quat::IDENTITY),
        }
    }

    /// A place on the forearm, whose rest the author has straight out to
    /// the side.
    fn along(&self, limbs: &Limbs, pose: &Pose, at: Vec3, last: char) -> (Vec3, Quat) {
        let s = if last == 'L' { -1.0 } else { 1.0 };
        let (elbow, wrist) = (pose.place[limbs.forearm], pose.place[limbs.hand]);
        let shoulder = pose.place[limbs.bicep];
        let bend = elbow - (shoulder + wrist) / 2.0;
        let turn = frame(wrist - elbow, bend) * frame(Vec3::X * s, Vec3::NEG_Y).inverse();
        (elbow + turn * at, turn)
    }

    fn arm(&self, side: Side, k: usize, pose: &Pose, turns: &mut [Option<Quat>]) -> f32 {
        let (body, limbs) = (self.body, self.body.limbs(side));
        let hand = self.clip.hand(side);
        let ends = [&hand.a, &hand.b].map(|held| {
            let (place, space) = self.space(side, &held.space[k], pose, held.at(k));
            (place, space * held.turn(k))
        });
        let w = hand.to_b[k];
        let place = ends[0].0.lerp(ends[1].0, w);
        let turn = ends[0].1.slerp(ends[1].1, w);
        let pole = hand.elbow(k);
        let shoulder = pose.place[limbs.bicep];
        let bent = two_bones(shoulder, place, pole, (body.upper, body.fore));
        let rest = |a: usize, b: usize| {
            frame(body.nodes[b].place - body.nodes[a].place, Vec3::NEG_Y).inverse()
        };
        let upper = bent.frame(bent.joint - shoulder) * rest(limbs.bicep, limbs.forearm);
        let fore = bent.frame(bent.end - bent.joint) * rest(limbs.forearm, limbs.hand);
        let palm = turn * limbs.hand_rest.inverse();
        // The forearm's bone at rest, about which it and the hand turn.
        let axis = (body.nodes[limbs.hand].place - body.nodes[limbs.forearm].place).normalize();
        let wrung = twist(fore.inverse() * palm, axis);
        let wrung = wrung.clamp(-2.6, 2.6);
        let above = (body.nodes[limbs.forearm].place - body.nodes[limbs.bicep].place).normalize();
        turns[limbs.bicep] = Some(upper);
        for &(node, part) in &limbs.upper_rolls {
            turns[node] = Some(upper * Quat::from_axis_angle(above, wrung * part));
        }
        let forearm = (limbs.forearm, body.joints.roll);
        for &(node, part) in std::iter::once(&forearm).chain(&limbs.fore_rolls) {
            turns[node] = Some(fore * Quat::from_axis_angle(axis, wrung * part));
        }
        turns[limbs.hand] = Some(palm);
        self.fingers(limbs, hand.bends(k), palm, turns);
        bent.short
    }

    fn fingers(&self, limbs: &Limbs, bends: [f32; 4], palm: Quat, turns: &mut [Option<Quat>]) {
        let along = limbs.hand_rest * Vec3::X;
        let down = limbs.hand_rest * Vec3::Y;
        let close = along.cross(down);
        for ((finger, more), bend) in limbs.fingers.iter().zip(CURL_MORE).zip(bends) {
            for (node, angle) in finger.iter().zip(closed(CURL, finger.len())) {
                turns[*node] = Some(palm * about(close, angle * bend * more));
            }
        }
        // The thumb closes toward the palm, whichever way that turns it.
        let across = (along + down * 0.6).normalize();
        let [base, tip, ..] = limbs.thumb[..] else {
            return;
        };
        let nodes = &self.body.nodes;
        let thumb = nodes[tip].place - nodes[base].place;
        let s = across.cross(thumb).dot(down).signum();
        for (node, angle) in limbs.thumb.iter().zip(closed(THUMB, limbs.thumb.len())) {
            turns[*node] = Some(palm * about(across, s * angle * bends[1]));
        }
    }
}

/// The author's hand at rest: its fingers out to the side, its palm down.
fn author_hand(side: char) -> Quat {
    let s = if side == 'L' { -1.0 } else { 1.0 };
    hand_axes(Vec3::X * s, Vec3::NEG_Z)
}

impl Body {
    /// Every node's place and turn from the turns of the driven ones.
    fn spread(&self, turns: &[Option<Quat>], root: Vec3, pose: &mut Pose) {
        for (i, node) in self.nodes.iter().enumerate() {
            let (place, turn) = match node.parent {
                Some(p) => (
                    pose.place[p] + pose.turn[p] * node.local.0,
                    pose.turn[p] * node.local.1,
                ),
                None => node.local,
            };
            pose.place[i] = if i == self.joints.root { root } else { place };
            pose.turn[i] = turns[i].map_or(turn, |t| (t * node.turn).normalize());
        }
    }
}

/// Every key time's pose of `clip` on `body`.
pub fn poses(clip: &Clip, body: &Body) -> Vec<Pose> {
    let solver = Solver {
        clip,
        body,
        ratio: body.leg_ratio(),
    };
    (0..clip.times.len()).map(|k| solver.pose(k)).collect()
}

/// How far (radians) a joint may be from where the clip has it between two
/// keys that are kept, and the most keys left out between them.
const NEAR_ENOUGH: f32 = 0.0022;
const LEFT_OUT: usize = 24;

/// The keys that are needed for all of `keys`: the turns between two of them
/// come out within `NEAR_ENOUGH` of those left out.
fn thinned(times: &[f32], keys: &[Quat]) -> Vec<(f32, [f32; 4])> {
    // The angle between two turns is about twice the length of the
    // difference of their quaternions.
    let near = (NEAR_ENOUGH / 2.0) * (NEAR_ENOUGH / 2.0);
    let fits = |from: usize, to: usize| {
        (from + 1..to).all(|k| {
            let part = (times[k] - times[from]) / (times[to] - times[from]);
            (keys[from].lerp(keys[to], part) - keys[k]).length_squared() < near
        })
    };
    let key = |k: usize| (times[k], keys[k].to_array());
    let Some(end) = keys.len().checked_sub(1) else {
        return Vec::new();
    };
    let mut kept = vec![key(0)];
    let mut from = 0;
    while from < end {
        let to = (from + 1..=end.min(from + LEFT_OUT))
            .take_while(|&to| fits(from, to))
            .last()
            .unwrap_or(from + 1);
        kept.push(key(to));
        from = to;
    }
    if (kept.iter()).all(|(_, turn)| *turn == kept[0].1) {
        kept.truncate(1);
    }
    kept
}

/// `clip` as `body`'s own animation, from its `poses`.
pub fn animation(clip: &Clip, body: &Body, poses: &[Pose]) -> AnimationIr {
    let mut tracks = Vec::new();
    let mut track = |node: &str, keys: Vec<Quat>, positions: Vec<Vec3>| {
        let mut last = Quat::IDENTITY;
        let keys = (keys.into_iter())
            .map(|key| {
                last = if last.dot(key) < 0.0 { -key } else { key };
                last
            })
            .collect::<Vec<_>>();
        tracks.push(NodeTrack {
            node: node.to_string(),
            positions: clip
                .times
                .iter()
                .copied()
                .zip(positions.iter().map(|p| p.to_array()))
                .collect(),
            orientations: thinned(&clip.times, &keys),
        });
    };
    for node in body.joints.driven() {
        let Some(parent) = body.nodes[node].parent else {
            continue;
        };
        let keys = (poses.iter())
            .map(|p| (p.turn[parent].inverse() * p.turn[node]).normalize())
            .collect();
        let positions = match node == body.joints.root {
            true => (poses.iter())
                .map(|p| {
                    let local = p.turn[parent].inverse() * (p.place[node] - p.place[parent]);
                    (local - body.nodes[node].local.0) / body.scale
                })
                .collect(),
            false => vec![Vec3::ZERO],
        };
        track(&body.nodes[node].name, keys, positions);
    }
    for node in body.joints.above(&body.nodes) {
        let Node { name, local, .. } = &body.nodes[node];
        track(name, vec![local.1; poses.len()], vec![Vec3::ZERO]);
    }
    // A head of its own is turned from rest.
    if body.joints.head.is_none() {
        track("neck_g", poses.iter().map(|p| p.neck).collect(), Vec::new());
        track("head_g", poses.iter().map(|p| p.head).collect(), Vec::new());
    }
    if clip.jaw.iter().any(|open| *open > 0.0) {
        let open = |at: &f32| about(Vec3::X, -at * JAW);
        track("f_jaw_g", clip.jaw.iter().map(open).collect(), Vec::new());
    }
    AnimationIr {
        name: clip.name.clone(),
        length: clip.length,
        transition: clip.blend,
        root: clip
            .upper
            .then(|| body.nodes[body.joints.chest()].name.clone()),
        tracks,
        settings: Vec::new(),
        events: clip.events.clone(),
    }
}
