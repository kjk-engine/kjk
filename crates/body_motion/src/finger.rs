//! One finger: how it bends, and where its skin is against a weapon.

use glam::{Affine3A, Quat, Vec3, Vec3A};

use crate::figure::Figure;
use crate::near::Field;
use crate::pose::{Joint, Skeleton};

/// How much the last joint of a finger bends for one degree of the joint
/// before it.
pub const LAST_BEND: f32 = 0.55;
/// How deep skin may be pressed by the weapon (metres).
pub const PRESS: f32 = 0.0012;

/// The bend of the knuckle, the bend of the middle joint and the spread to
/// the side (radians). A straight finger in line with the hand has none, so
/// fingers without a spread are parallel. A finger that is spread stays as far
/// to the side when it bends.
pub type Angles = [f32; 3];

/// The bends of a closed hand in which `nestle` lays the fingers together
/// (radians), and how far they lean and turn about themselves for that at
/// most.
const CLOSED: [f32; 2] = [1.0, 1.1];
const LEANS: f32 = 0.4;
const TWISTS: f32 = 0.3;

/// A skin point of a finger.
#[derive(Debug, Clone, Copy)]
pub struct Touch {
    /// The index of the point in `Physique::figure`.
    pub point: usize,
    /// The part of the finger it is on: 0 at the knuckle, 2 at the tip.
    pub part: usize,
    /// On the inner side, which lies on what the hand holds.
    pub inner: bool,
}

/// Skin points that a few joints carry, ready to be posed many times.
#[derive(Debug, Clone, Default)]
struct Skin {
    nodes: Vec<usize>,
    /// For each joint of each point: its index in `nodes`, its share, and the
    /// point in its space times that share.
    carried: Vec<(u8, f32, Vec3A)>,
    /// Where each point's joints end in `carried`.
    ends: Vec<u32>,
}

impl Skin {
    fn new(figure: &Figure, points: impl Iterator<Item = usize>) -> Skin {
        let mut skin = Skin::default();
        for point in points {
            for (node, share, at) in figure.carriers(point) {
                let index = skin
                    .nodes
                    .iter()
                    .position(|&n| n == node)
                    .unwrap_or_else(|| {
                        skin.nodes.push(node);
                        skin.nodes.len() - 1
                    });
                skin.carried.push((index as u8, share, at * share));
            }
            skin.ends.push(skin.carried.len() as u32);
        }
        skin
    }

    /// The distance of every point from the weapon.
    fn far<'a>(
        &'a self,
        nodes: &[Affine3A],
        back: Joint,
        weapon: &'a Field,
    ) -> impl Iterator<Item = f32> + 'a {
        let back = back.affine();
        let ways: Vec<Affine3A> = self.nodes.iter().map(|&n| back * nodes[n]).collect();
        let mut from = 0;
        self.ends.iter().map(move |&end| {
            let mut at = Vec3A::ZERO;
            for &(node, share, p) in &self.carried[from..end as usize] {
                let way = &ways[usize::from(node)];
                at += way.matrix3 * p + way.translation * share;
            }
            from = end as usize;
            weapon.near(at)
        })
    }
}

#[derive(Debug, Clone)]
pub struct Finger {
    /// The joint at the knuckle and the one in the middle of the finger.
    pub joints: [usize; 2],
    /// The last joint, on a body that has one.
    pub last: Option<usize>,
    /// Enough of its skin points to close it on something.
    pub skin: Vec<Touch>,
    /// The same points and all of its skin points, to be posed.
    posed: Skin,
    all: Skin,
    /// The finger's end, in the space of its last joint.
    tip: Vec3,
    /// What the knuckle bends about and what it spreads about, in the hand's
    /// space.
    bends: Vec3,
    spreads: Vec3,
    /// What the middle joint bends about, in the knuckle's space.
    middle: Vec3,
    /// What a clip bends the two joints about, in the same spaces, and how far
    /// they are bent about it at rest.
    clip: [(Vec3, f32); 2],
    /// The turns of both joints under their parents as the hand was modelled.
    /// The skeleton at rest lays the fingers as the retail bones lie, which
    /// turns them about themselves.
    made: [Quat; 2],
    /// The way of its first bone there, in the hand's space.
    low: Vec3,
    /// Both bends and the spread there.
    rest: Angles,
    thumb: bool,
    /// How wide it is in the middle of its last two parts (metres).
    wide: [f32; 2],
    /// The spread with which it touches the finger beside it in a closed hand,
    /// and how far it turns about itself there.
    pub nestle: f32,
    twist: f32,
}

/// Where a finger's skin is against a weapon.
#[derive(Debug, Clone, Copy)]
pub struct Feel {
    /// The deepest point (metres).
    pub deep: f32,
    /// How far the inner side of each part is from the weapon: the middle
    /// between its nearest point and all of them together.
    pub gap: [f32; 3],
}

impl Finger {
    /// `points` are the finger's skin points with their normals, and `web` the
    /// points of the palm that move with it. `hand` is the
    /// joint that carries it. `ahead` is the way of the straight fingers and
    /// `inner` the way that the finger's inner side looks, both in the model
    /// at rest. `row` is the way of the straight fingers and the line that the
    /// knuckles bend about, both in the hand's space. The thumb has none.
    pub fn new(
        (figure, skeleton): (&Figure, &Skeleton),
        (joints, last, hand): ([usize; 2], Option<usize>, usize),
        (points, web): (&[(usize, Vec3)], &[usize]),
        (ahead, inner, row): (Vec3, Vec3, Option<[Vec3; 2]>),
    ) -> Finger {
        let place = |joint: usize| skeleton.rest_global[joint];
        let [base, middle] = joints.map(place);
        let low = (middle.at - base.at).normalize_or(ahead);
        // The end of the finger is the middle of its farthest points. The
        // skin round the knuckle is not among them.
        let outer = last.map_or(middle, place).at;
        let mut far: Vec<(f32, Vec3)> = (points.iter())
            .map(|&(i, _)| figure.rest[i])
            .filter(|p| p.distance(outer) < p.distance(base.at))
            .map(|p| (p.distance(middle.at), p))
            .collect();
        far.sort_by(|a, b| b.0.total_cmp(&a.0));
        far.truncate(6);
        let tip = far.iter().map(|f| f.1).sum::<Vec3>() / far.len().max(1) as f32;
        let high = (tip - middle.at).normalize_or(low);
        let axis = low.cross(inner).normalize_or(low.any_orthonormal_vector());
        // The bend of `way` away from `from` about `axis`, towards the inner
        // side.
        let bend = |axis: Vec3, from: Vec3, way: Vec3| {
            let side = axis.cross(from);
            way.dot(side).atan2(way.dot(from))
        };
        let back = |joint: usize, v: Vec3| place(joint).turn.inverse() * v;
        let level_with = |axis: Vec3| (ahead - axis * ahead.dot(axis)).normalize_or(low);
        let clip = [
            (back(hand, axis), bend(axis, level_with(axis), low)),
            (back(joints[0], axis), bend(axis, low, high)),
        ];
        // The skeleton's own places, or those of the model as it was made.
        let made = [Some(hand), Some(joints[0]), Some(joints[1]), last]
            .map(|joint| joint.and_then(|joint| figure.made(joint)));
        let ([palm, first, second], third) = match (row, made) {
            (Some(_), [Some(palm), Some(first), Some(second), Some(third)]) => {
                ([palm, first, second], third.at)
            }
            _ => (
                [place(hand), base, middle],
                last.map_or(tip, |l| place(l).at),
            ),
        };
        let palm = palm.inverse();
        let [first, second] = [first, second].map(|joint| palm.then(joint));
        let third = palm.point(third);
        let made_low = (second.at - first.at).normalize_or(Vec3::Y);
        let made_high = (third - second.at).normalize_or(made_low);
        // What it bends and what it spreads about, in the hand's space.
        let (forward, across, up, hinge) = match row {
            Some([forward, across]) => {
                let hinge = across.reject_from_normalized(made_low);
                let up = forward.cross(across).normalize_or(Vec3::Z);
                (forward, across, up, hinge.normalize_or(across))
            }
            None => {
                let axis = back(hand, axis);
                let up = back(hand, -(inner - ahead * inner.dot(ahead)));
                let up = up.normalize_or(axis.cross(made_low));
                (back(hand, ahead), axis, up, axis)
            }
        };
        let level = made_low.reject_from_normalized(up).normalize_or(forward);
        let splay = forward.cross(level).dot(up).atan2(forward.dot(level));
        let knuckle = match row {
            Some(_) => bend(
                across,
                forward,
                Quat::from_axis_angle(up, -splay) * made_low,
            ),
            None => clip[0].1,
        };
        let made = [first.turn, first.turn.inverse() * second.turn];
        let rest = [knuckle, bend(hinge, made_low, made_high), splay];
        // The line that the middle joint bends about, in the space of the
        // joint at the knuckle, and what that is in the model at rest.
        let hinge = made[0].inverse() * hinge;
        let hinges = [base.turn * hinge, middle.turn * (made[1].inverse() * hinge)];
        let end = last.map(|l| place(l).at);
        let skin: Vec<Touch> = (points.iter())
            .map(|&(i, normal)| {
                let p = figure.rest[i];
                let along = |joint: Vec3, way: Vec3| (p - joint).dot(way);
                let part = if along(middle.at, high) < 0.0 {
                    0
                } else if along(end.unwrap_or(middle.at.lerp(tip, 0.5)), high) < 0.0 {
                    1
                } else {
                    2
                };
                let out = if part == 0 {
                    hinges[0].cross(low)
                } else {
                    hinges[1].cross(high)
                };
                Touch {
                    point: i,
                    part,
                    inner: normal.dot(out) > 0.35,
                }
            })
            .collect();
        // Enough points of every kind, spread over each part. The first half
        // of them is spread over the finger as well.
        let mut kept = [Vec::new(), Vec::new()];
        for part in 0..3 {
            for (inner, most) in [(true, 28), (false, 16)] {
                let kind: Vec<Touch> = (skin.iter().copied())
                    .filter(|t| t.part == part && t.inner == inner)
                    .collect();
                let kind = apart(kind, most, |t| figure.rest[t.point]);
                let (first, rest) = kind.split_at(kind.len().div_ceil(2));
                kept[0].extend_from_slice(first);
                kept[1].extend_from_slice(rest);
            }
        }
        // The palm beside the finger is only to stay out of the weapon.
        let web = web.iter().map(|&point| Touch {
            point,
            part: 0,
            inner: false,
        });
        let all = points
            .iter()
            .map(|p| p.0)
            .chain(web.clone().map(|t| t.point));
        let all = Skin::new(figure, all);
        for (i, touch) in apart(web.collect(), 16, |t| figure.rest[t.point])
            .into_iter()
            .enumerate()
        {
            kept[i % 2].push(touch);
        }
        let kept = kept.concat();
        let ends = [middle.at, end.unwrap_or(middle.at.lerp(tip, 0.5)), tip];
        let wide = [0, 1].map(|part| {
            let (from, to) = (ends[part], ends[part + 1]);
            let way = (to - from).normalize_or(high);
            let long = from.distance(to);
            let (least, most) = (points.iter())
                .map(|&(i, _)| figure.rest[i] - from)
                .filter(|p| (0.3 * long..0.7 * long).contains(&p.dot(way)))
                .map(|p| p.dot(hinges[1]))
                .fold((0.0f32, 0.0f32), |m, x| (m.0.min(x), m.1.max(x)));
            most - least
        });
        Finger {
            joints,
            last,
            posed: Skin::new(figure, kept.iter().map(|t| t.point)),
            skin: kept,
            all,
            tip: place(last.unwrap_or(joints[1])).inverse().point(tip),
            bends: across,
            spreads: up,
            middle: hinge,
            clip,
            made,
            low: made_low,
            rest,
            thumb: row.is_none(),
            wide,
            nestle: 0.0,
            twist: 0.0,
        }
    }

    /// Lets the fingers of a closed hand lie side by side. Knuckles are
    /// farther apart than fingers are wide, so the fingers lean towards the
    /// middle finger. Each also turns a little about itself, so that its end
    /// does not lean to the side. `all` holds the thumb first.
    pub fn nestle(all: &mut [Finger], skeleton: &Skeleton, hand: Joint) {
        let across = hand.turn * all[2].bends;
        // How far to the side the knuckle, the middle joint and the last two
        // parts are.
        let sides = |finger: &Finger| {
            let turns = finger.turns([CLOSED[0], CLOSED[1], finger.nestle]);
            let line = finger.line(finger.place(skeleton, hand, turns));
            let part = |i: usize| line[i].lerp(line[i + 1], 0.5);
            [line[0], line[1], part(1), part(2)].map(|p| p.dot(across))
        };
        for (number, beside) in [(2, 2), (1, 2), (3, 2), (4, 3)] {
            let there = sides(&all[beside]);
            let half = [0, 1].map(|i| 0.5 * (all[number].wide[i] + all[beside].wide[i]));
            let mut finger = all[number].clone();
            let side = (sides(&finger)[0] - there[0]).signum();
            // What is left between them, for a lean and a twist.
            let mut off = |[lean, twist]: [f32; 2]| {
                (finger.nestle, finger.twist) = (lean, twist);
                let here = sides(&finger);
                if number == beside {
                    [here[1] - here[0], here[3] - here[1]]
                } else {
                    [0, 1].map(|i| here[i + 2] - there[i + 2] - side * half[i])
                }
            };
            let mut found = [0.0f32; 2];
            for _ in 0..12 {
                let now = off(found);
                let step = 0.02;
                let by_lean = off([found[0] + step, found[1]]);
                let by_twist = off([found[0], found[1] + step]);
                let [a, c] = [0, 1].map(|i| (by_lean[i] - now[i]) / step);
                let [b, d] = [0, 1].map(|i| (by_twist[i] - now[i]) / step);
                let under = a * d - b * c;
                if under.abs() < 1e-9 {
                    break;
                }
                let lean = (now[0] * d - now[1] * b) / under;
                let twist = (now[1] * a - now[0] * c) / under;
                found = [
                    (found[0] - lean).clamp(-LEANS, LEANS),
                    (found[1] - twist).clamp(-TWISTS, TWISTS),
                ];
            }
            [all[number].nestle, all[number].twist] = found;
        }
    }

    /// The spread that the finger was modelled with.
    pub fn splay(&self) -> f32 {
        self.rest[2]
    }

    /// Both bends and the spread that the finger was modelled with. For the
    /// thumb, it is how the skeleton holds it at rest.
    pub fn rest(&self) -> Angles {
        self.rest
    }

    /// The turns of the knuckle and of the middle joint under their parents.
    pub fn turns(&self, [knuckle, middle, spread]: Angles) -> [Quat; 2] {
        let bend = Quat::from_axis_angle(self.bends, knuckle - self.rest[0]);
        let spread = Quat::from_axis_angle(self.spreads, spread - self.rest[2]);
        let first = if self.thumb {
            spread * bend
        } else {
            // It has its twist when it is closed, and none as at rest.
            let least = self.rest[0] + self.rest[1];
            let closed = (knuckle + middle - least) / (CLOSED[0] + CLOSED[1] - least).max(0.2);
            let twist = self.twist * closed.clamp(0.0, 1.0);
            bend * spread * Quat::from_axis_angle(self.low, twist)
        };
        [
            (first * self.made[0]).normalize(),
            (Quat::from_axis_angle(self.middle, middle - self.rest[1]) * self.made[1]).normalize(),
        ]
    }

    /// `turns` of its joints with both bends and the spread changed by `by`.
    pub fn moved(&self, [first, second]: [Quat; 2], by: Angles) -> [Quat; 2] {
        let bend = Quat::from_axis_angle(self.bends, by[0]);
        let spread = Quat::from_axis_angle(self.spreads, by[2]);
        [
            (spread * bend * first).normalize(),
            (Quat::from_axis_angle(self.middle, by[1]) * second).normalize(),
        ]
    }

    /// The turns of its joints when the hand lies flat. The thumb (`number` 0)
    /// stays as it is at rest.
    pub fn flat(&self, number: usize) -> [Quat; 2] {
        let [_, _, spread] = self.rest;
        match number {
            0 => self.turns(self.rest),
            _ => self.turns([0.04, 0.16, spread]),
        }
    }

    /// How far a pose bends the finger, whose joints have these turns under
    /// their parents. This is the opposite of `turns`.
    pub fn angles(&self, skeleton: &Skeleton, [first, second]: [Quat; 2]) -> Angles {
        let rest = self.joints.map(|j| skeleton.rest[j].turn);
        let away = |turn: Quat, rest: Quat| {
            let away = (turn * rest.inverse()).normalize();
            (if away.w < 0.0 { -away } else { away }).to_scaled_axis()
        };
        let [knuckle, middle] = [away(first, rest[0]), away(second, rest[1])];
        [
            self.clip[0].1 + knuckle.dot(self.clip[0].0),
            self.clip[1].1 + middle.dot(self.clip[1].0),
            self.rest[2] + knuckle.dot(self.spreads),
        ]
    }

    /// The finger's joints in the model, with the hand at `hand`.
    pub fn place(&self, skeleton: &Skeleton, hand: Joint, turns: [Quat; 2]) -> [Joint; 3] {
        let rest = self.joints.map(|j| skeleton.rest[j]);
        let first = hand.then(Joint {
            at: rest[0].at,
            turn: turns[0],
        });
        let second = first.then(Joint {
            at: rest[1].at,
            turn: turns[1],
        });
        let third = match self.last {
            Some(last) => second.then(last_joint(skeleton.rest[last], rest[1], turns[1])),
            None => second,
        };
        [first, second, third]
    }

    /// The finger's bones as lines, from the knuckle to the tip.
    pub fn line(&self, [first, second, third]: [Joint; 3]) -> [Vec3; 4] {
        let tip = third.point(self.tip);
        let last = if self.last.is_some() {
            third.at
        } else {
            second.at.lerp(tip, 0.55)
        };
        [first.at, second.at, last, tip]
    }

    /// Writes the finger's joints into `nodes`.
    pub fn write(&self, nodes: &mut [Affine3A], [first, second, third]: [Joint; 3]) {
        nodes[self.joints[0]] = first.affine();
        nodes[self.joints[1]] = second.affine();
        if let Some(last) = self.last {
            nodes[last] = third.affine();
        }
    }

    /// How deep the deepest point of its skin is in the weapon.
    pub fn deepest(&self, nodes: &[Affine3A], back: Joint, weapon: &Field) -> f32 {
        self.all
            .far(nodes, back, weapon)
            .map(|far| -far)
            .fold(f32::MIN, f32::max)
    }

    /// How far the nearest point of the inner side of each part is from what
    /// it closes on. It is below zero inside.
    pub fn nearest(&self, nodes: &[Affine3A], back: Joint, weapon: &Field) -> [f32; 3] {
        let mut near = [f32::MAX; 3];
        for (touch, far) in self.skin.iter().zip(self.posed.far(nodes, back, weapon)) {
            if touch.inner {
                near[touch.part] = near[touch.part].min(far);
            }
        }
        near
    }

    /// Where the skin is, with the finger's joints in `nodes`. `back` takes
    /// the model into the weapon's space. A `quick` look takes half of the
    /// points. None when a point is deeper than `most`.
    pub fn feel(
        &self,
        nodes: &[Affine3A],
        (back, weapon): (Joint, &Field),
        (quick, most): (bool, f32),
    ) -> Option<Feel> {
        let mut deep = f32::MIN;
        let mut near = [0.04f32; 3];
        let mut sum = [(0.0f32, 0.0f32); 3];
        let count = if quick {
            self.skin.len().div_ceil(2)
        } else {
            self.skin.len()
        };
        for (touch, far) in self.skin[..count]
            .iter()
            .zip(self.posed.far(nodes, back, weapon))
        {
            if -far > most {
                return None;
            }
            deep = deep.max(-far);
            if touch.inner {
                near[touch.part] = near[touch.part].min(far);
                let (all, count) = &mut sum[touch.part];
                *all += far.clamp(0.0, 0.04);
                *count += 1.0;
            }
        }
        let gap = [0, 1, 2].map(|part| {
            let (all, count) = sum[part];
            0.5 * (near[part].max(0.0) + all / count.max(1.0))
        });
        Some(Feel { deep, gap })
    }
}

/// At most `most` of `all`, each the farthest from those before it. They lie
/// evenly over the skin, however close the points of its mesh are.
pub fn apart<T>(mut all: Vec<T>, most: usize, at: impl Fn(&T) -> Vec3) -> Vec<T> {
    let mut far = vec![f32::MAX; all.len()];
    let mut kept: Vec<T> = Vec::new();
    while kept.len() < most && !all.is_empty() {
        let next = (0..all.len())
            .max_by(|&a, &b| far[a].total_cmp(&far[b]))
            .unwrap_or(0);
        let taken = all.swap_remove(next);
        far.swap_remove(next);
        for (far, other) in far.iter_mut().zip(&all) {
            *far = far.min(at(other).distance(at(&taken)));
        }
        kept.push(taken);
    }
    kept
}

/// The last joint under the middle one, which has turned to `now`.
pub fn last_joint(last: Joint, middle: Joint, now: Quat) -> Joint {
    let bend = middle.turn.inverse() * now;
    let bend = if bend.w < 0.0 { -bend } else { bend };
    Joint {
        at: last.at,
        turn: (Quat::IDENTITY.slerp(bend, LAST_BEND) * last.turn).normalize(),
    }
}
