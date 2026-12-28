//! The inside of a body: how deep a point lies in the trunk, the head or a
//! leg, and which way leads out.

use glam::{Affine3A, Quat, Vec3, Vec3A, Vec4};

use crate::figure::{Figure, Part, Side};
use crate::near::Surface;
use crate::pose::{Joint, Pose, Skeleton};

/// The step of the grid (metres).
const STEP: f32 = 0.02;
/// How far round the body the grid goes (metres).
const MARGIN: f32 = 0.03;

/// The most joints that carry the skin of a body without its arms.
const JOINTS: usize = 16;
/// How much each of `Solid::joints` carries a point, in 255 parts.
type Shares = [u8; JOINTS];
/// A joint that carries less of a point than this is not asked about it.
const LEAST: u8 = 50;
/// The search for a point starts from every joint that carries this much of it.
const SURE: u8 = 128;

/// The distance from the skin at rest, and the joints that carry the nearest
/// skin, at the points of a grid.
#[derive(Debug, Clone)]
pub struct Solid {
    low: Vec3,
    size: [usize; 3],
    /// Below 0 inside.
    far: Vec<f32>,
    shares: Vec<Shares>,
    /// Each joint that carries the body's skin, its place at rest, and the box
    /// round what it carries.
    joints: Vec<(usize, Joint, [Vec3A; 2])>,
    skull: Option<Skull>,
    /// Each upper arm with the shoulder, for the hand of the other side.
    uppers: Vec<Solid>,
}

/// The head, which is a model of its own and so has no skin here. It counts
/// as an ellipsoid that rides on its hook.
#[derive(Debug, Clone, Copy)]
pub struct Skull {
    pub hook: usize,
    /// Its place at rest.
    pub rest: Joint,
    /// The middle of the head at rest, and its size on every side of that.
    pub middle: Vec3,
    pub size: Vec3,
}

/// How near a point at rest has to come to the one that is asked about when the
/// pose has moved it (metres), and how often it is moved nearer.
const NEAR: f32 = 0.002;
const TIMES: usize = 5;
/// A point this far outside for a joint is not in the body (metres).
const OUTSIDE: f32 = 0.05;

/// How a joint moves what it carries, so that several of them can be mixed.
/// Between two joints the skin keeps its distance from the bones, as the helper
/// bones make it do. A mix of matrices would lay it into the bend.
#[derive(Debug, Clone, Copy, Default)]
struct Way {
    turn: Vec4,
    /// Half of the move times the turn, as a dual quaternion has it.
    dual: Vec4,
}

impl Way {
    fn of(joint: Joint) -> Way {
        let moves = Quat::from_vec4((0.5 * joint.at).extend(0.0));
        Way {
            turn: joint.turn.into(),
            dual: (moves * joint.turn).into(),
        }
    }

    /// The mix of `ways` by `shares`.
    fn between(ways: &[Way], shares: &[f32; JOINTS]) -> Option<Joint> {
        let mut sum = Way::default();
        for (way, share) in ways.iter().zip(shares) {
            if *share > 0.01 {
                let share = share.copysign(sum.turn.dot(way.turn));
                sum.turn += way.turn * share;
                sum.dual += way.dual * share;
            }
        }
        let long = sum.turn.length();
        (long > 0.2).then(|| {
            let turn = Quat::from_vec4(sum.turn / long);
            let moves = Quat::from_vec4(sum.dual / long) * turn.conjugate();
            Joint {
                at: 2.0 * moves.xyz(),
                turn,
            }
        })
    }
}

/// The inside of a body in one pose.
#[derive(Debug)]
pub struct Trunk<'a> {
    solid: &'a Solid,
    /// How each joint takes the skin from where it is at rest, and the way back.
    ahead: Vec<Way>,
    back: Vec<Affine3A>,
    /// The same for the head.
    skull: Joint,
    uppers: Vec<Trunk<'a>>,
}

impl Solid {
    /// The body of `figure` without its arms, and each upper arm.
    pub fn new(figure: &Figure, skeleton: &Skeleton, skull: Option<Skull>) -> Solid {
        let trunk = Solid::of(figure, skeleton, &|p| p.arm().is_none(), &|_| true);
        let upper = |side: Side| {
            let keep = |p: Part| p.arm().is_none_or(|s| s == side);
            Solid::of(figure, skeleton, &keep, &|p| p == Part::UpperArm(side))
        };
        Solid {
            skull,
            uppers: Side::BOTH.map(upper).into(),
            ..trunk
        }
    }

    /// The parts of `figure` that `keep` names, in the box round those that
    /// `shown` names.
    fn of(
        figure: &Figure,
        skeleton: &Skeleton,
        keep: &dyn Fn(Part) -> bool,
        shown: &dyn Fn(Part) -> bool,
    ) -> Solid {
        let triangles: Vec<[u32; 3]> = (figure.layers.iter())
            .flat_map(|l| l.triangles.iter().copied())
            .filter(|t| t.iter().all(|&i| keep(figure.parts[i as usize])))
            .collect();
        let at = |t: &[u32; 3]| t.map(|i| figure.rest[i as usize]);
        let surface = Surface::new(triangles.iter().map(at).collect());
        let mut low = Vec3::splat(f32::MAX);
        let mut high = Vec3::splat(f32::MIN);
        for &i in triangles.iter().flatten() {
            if shown(figure.parts[i as usize]) {
                low = low.min(figure.rest[i as usize]);
                high = high.max(figure.rest[i as usize]);
            }
        }
        if low.cmpgt(high).any() {
            (low, high) = (Vec3::ZERO, Vec3::ZERO);
        }
        low -= Vec3::splat(MARGIN);
        high += Vec3::splat(MARGIN);
        let size = ((high - low) / STEP)
            .to_array()
            .map(|n| n.ceil() as usize + 1);
        let mut joints: Vec<(usize, Joint, [Vec3A; 2])> = Vec::new();
        let mut far = Vec::with_capacity(size[0] * size[1] * size[2]);
        let mut shares = Vec::with_capacity(far.capacity());
        for z in 0..size[2] {
            for y in 0..size[1] {
                for x in 0..size[0] {
                    let p = low + Vec3::new(x as f32, y as f32, z as f32) * STEP;
                    // Far outside only the fact counts.
                    let near = surface.nearest(p, 0.25, 1);
                    let inside = surface.inside(p, 1);
                    let away = near.map_or(0.25, |n| n.0);
                    far.push(if inside { -away } else { away });
                    let mut parts = [0.0f32; JOINTS];
                    if let Some((_, there, t)) = near {
                        let corners = triangles[t].map(|i| i as usize);
                        let round = corners.map(|i| 1.0 / (there.distance(figure.rest[i]) + 1e-3));
                        let all: f32 = round.iter().sum();
                        for (corner, round) in corners.into_iter().zip(round) {
                            for (node, share, _) in figure.carriers(corner) {
                                let slot = slot(&mut joints, skeleton, node);
                                parts[slot] += share * round / all;
                            }
                        }
                    }
                    let parts = parts.map(|part| (part * 255.0).round() as u8);
                    shares.push(parts);
                    // A point that is inside has a grid point beside it that is.
                    if inside || away < 2.0 * STEP {
                        for (part, (_, _, [from, to])) in parts.iter().zip(&mut joints) {
                            if *part >= LEAST {
                                *from = from.min((p - STEP).into());
                                *to = to.max((p + STEP).into());
                            }
                        }
                    }
                }
            }
        }
        Solid {
            low,
            size,
            far,
            shares,
            joints,
            skull: None,
            uppers: Vec::new(),
        }
    }

    fn cell(&self, p: Vec3) -> Option<[usize; 3]> {
        let at = (p - self.low) / STEP;
        let cell = at.to_array();
        let inside = (0..3).all(|i| cell[i] >= 0.0 && cell[i] < (self.size[i] - 1) as f32);
        inside.then(|| cell.map(|c| c as usize))
    }

    fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        x + self.size[0] * (y + self.size[1] * z)
    }

    /// The distance at `p` (the space of the body at rest) and the way out.
    fn sample(&self, p: Vec3) -> Option<(f32, Vec3)> {
        let cell = self.cell(p)?;
        let part =
            (p - self.low) / STEP - Vec3::new(cell[0] as f32, cell[1] as f32, cell[2] as f32);
        let value = |dx: usize, dy: usize, dz: usize| {
            self.far[self.index([cell[0] + dx, cell[1] + dy, cell[2] + dz])]
        };
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let along_x = |dy: usize, dz: usize| mix(value(0, dy, dz), value(1, dy, dz), part.x);
        let (a, b, c, d) = (along_x(0, 0), along_x(1, 0), along_x(0, 1), along_x(1, 1));
        let far = mix(mix(a, b, part.y), mix(c, d, part.y), part.z);
        let slope = |axis: usize| {
            let mut sum = 0.0;
            for i in 0..4 {
                let (u, v) = (i & 1, i >> 1);
                let (low, high, wu, wv) = match axis {
                    0 => (value(0, u, v), value(1, u, v), part.y, part.z),
                    1 => (value(u, 0, v), value(u, 1, v), part.x, part.z),
                    _ => (value(u, v, 0), value(u, v, 1), part.x, part.y),
                };
                let share = |bit: usize, t: f32| if bit == 1 { t } else { 1.0 - t };
                sum += (high - low) * share(u, wu) * share(v, wv);
            }
            sum
        };
        let out = Vec3::new(slope(0), slope(1), slope(2)).normalize_or_zero();
        Some((far, out))
    }

    /// How much each joint carries `p` (the space of the body at rest).
    fn shares(&self, p: Vec3) -> Option<[f32; JOINTS]> {
        let cell = self.cell(p)?;
        let part = (p - self.low) / STEP - Vec3::from_array(cell.map(|c| c as f32));
        let mut sum = [0.0f32; JOINTS];
        for corner in 0..8 {
            let on = [corner & 1, (corner >> 1) & 1, corner >> 2];
            let share = |i: usize| if on[i] == 1 { part[i] } else { 1.0 - part[i] };
            let much = share(0) * share(1) * share(2) / 255.0;
            let there = &self.shares[self.index([0, 1, 2].map(|i| cell[i] + on[i]))];
            for (sum, share) in sum.iter_mut().zip(there) {
                *sum += much * f32::from(*share);
            }
        }
        Some(sum)
    }

    /// The body in `pose`.
    pub fn posed(&self, pose: &Pose) -> Trunk<'_> {
        let mut trunk = Trunk {
            solid: self,
            ahead: vec![Way::default(); self.joints.len()],
            back: vec![Affine3A::IDENTITY; self.joints.len()],
            skull: Joint::IDENTITY,
            uppers: self.uppers.iter().map(|upper| upper.posed(pose)).collect(),
        };
        trunk.follow(pose, |_| true);
        trunk
    }
}

impl Trunk<'_> {
    /// Follows the joints that `moved` names to where `pose` has them.
    pub fn follow(&mut self, pose: &Pose, moved: impl Fn(usize) -> bool) {
        self.goes(pose, &moved);
        for upper in &mut self.uppers {
            upper.goes(pose, &moved);
        }
    }

    fn goes(&mut self, pose: &Pose, moved: &dyn Fn(usize) -> bool) {
        let ways = self.ahead.iter_mut().zip(&mut self.back);
        for ((ahead, back), (joint, rest, _)) in ways.zip(&self.solid.joints) {
            if moved(*joint) {
                *ahead = Way::of(pose.global[*joint].then(rest.inverse()));
                *back = rest.then(pose.global[*joint].inverse()).affine();
            }
        }
        if let Some(skull) = self.solid.skull.filter(|s| moved(s.hook)) {
            self.skull = skull.rest.then(pose.global[skull.hook].inverse());
        }
    }

    /// Where the skin of `p` is at rest, and how the pose turns it there. The
    /// search starts where one joint alone has it.
    fn at_rest(&self, p: Vec3, mut there: Vec3) -> Option<(Vec3, Quat)> {
        for _ in 0..TIMES {
            let way = Way::between(&self.ahead, &self.solid.shares(there)?)?;
            let next = way.inverse().point(p);
            if next.distance_squared(there) < NEAR * NEAR {
                return Some((next, way.turn));
            }
            there = next;
        }
        None
    }

    /// How deep `p` of the arm or the weapon of `side` (the model's space)
    /// lies in the posed body or in the other upper arm, and the way out.
    pub fn depth(&self, side: Side, p: Vec3) -> Option<(f32, Vec3)> {
        let other = self.uppers.get(1 - side.index());
        let other = other.and_then(|upper| upper.depth_in(p));
        let body = self.depth_in(p);
        (body.into_iter().chain(other)).max_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Whether `p` of the arm of `side` is deeper in the other upper arm than in
    /// the body.
    pub fn in_upper(&self, side: Side, p: Vec3) -> bool {
        let far = |found: Option<(f32, Vec3)>| found.map_or(0.0, |f| f.0);
        let other = self.uppers.get(1 - side.index());
        far(other.and_then(|upper| upper.depth_in(p))) > far(self.depth_in(p))
    }

    /// How deep `p` is in the upper arm of `side` (metres).
    pub fn depth_in_upper(&self, side: Side, p: Vec3) -> Option<f32> {
        let upper = self.uppers.get(side.index())?;
        upper.depth_in(p).map(|found| found.0)
    }

    fn depth_in(&self, p: Vec3) -> Option<(f32, Vec3)> {
        let mut deepest: Option<(f32, Vec3)> = None;
        let mut look = |there: Vec3A| {
            if let Some((rest, turn)) = self.at_rest(p, there.into())
                && let Some((far, out)) = self.solid.sample(rest)
                && far < 0.0
                && deepest.is_none_or(|d| d.0 < -far)
            {
                deepest = Some((-far, turn * out));
            }
        };
        let point = Vec3A::from(p);
        // Where the joint has the point that carries most of the skin there.
        let mut most: Option<(u8, Vec3A)> = None;
        for (slot, (back, (_, _, [low, high]))) in
            self.back.iter().zip(&self.solid.joints).enumerate()
        {
            let there = back.transform_point3a(point);
            if (there.cmplt(*low) | there.cmpgt(*high)).any() {
                continue;
            }
            let Some(index) = self.solid.cell(there.into()).map(|c| self.solid.index(c)) else {
                continue;
            };
            let share = self.solid.shares[index][slot];
            if share < LEAST || self.solid.far[index] > OUTSIDE {
                continue;
            }
            if share >= SURE {
                look(there);
            }
            if most.is_none_or(|m| m.0 < share) {
                most = Some((share, there));
            }
        }
        if let Some((_, there)) = most.filter(|m| m.0 < SURE) {
            look(there);
        }
        if let Some(Skull { middle, size, .. }) = self.solid.skull {
            let way = self.skull.point(p) - middle;
            let share = (way / size).length().max(0.05);
            let deep = way.length().max(0.05 * size.min_element()) * (1.0 / share - 1.0);
            if deep > 0.0 && deepest.is_none_or(|d| d.0 < deep) {
                let out = (way / (size * size)).normalize_or(Vec3::Y);
                deepest = Some((deep, self.skull.turn.inverse() * out));
            }
        }
        deepest
    }

    /// The way from the middle of the head to `p`.
    pub fn from_head(&self, p: Vec3) -> Vec3 {
        let way = (self.solid.skull).map(|s| self.skull.point(p) - s.middle);
        self.skull.turn.inverse() * way.unwrap_or(Vec3::ZERO).normalize_or(Vec3::Y)
    }

    /// How far `p` is from leaving the head if it goes `way`, if it is in it.
    pub fn leaves_head(&self, p: Vec3, way: Vec3) -> Option<f32> {
        let Skull { middle, size, .. } = self.solid.skull?;
        let at = (self.skull.point(p) - middle) / size;
        let way = self.skull.turn * way / size;
        let inside = 1.0 - at.length_squared();
        let (square, along) = (way.length_squared(), at.dot(way));
        (inside > 0.0 && square > 0.0)
            .then(|| ((along * along + square * inside).sqrt() - along) / square)
    }
}

/// The place in `joints` of the one that carries what `node` does. A helper
/// bone rides on its carrier.
fn slot(joints: &mut Vec<(usize, Joint, [Vec3A; 2])>, skeleton: &Skeleton, node: usize) -> usize {
    let mut joint = node;
    while helper(&skeleton.names[joint]) {
        match skeleton.parents[joint] {
            Some(above) => joint = above,
            None => break,
        }
    }
    let found = joints.iter().position(|j| j.0 == joint);
    found.unwrap_or_else(|| {
        if joints.len() < JOINTS {
            joints.push((
                joint,
                skeleton.rest_global[joint],
                [Vec3A::splat(f32::MAX), Vec3A::splat(f32::MIN)],
            ));
        }
        joints.len() - 1
    })
}

/// Whether a joint only shapes the skin of the joint above it.
pub fn helper(name: &str) -> bool {
    let name = name.get(1..).unwrap_or("");
    name.starts_with("knee") || name.starts_with("elbow") || name.starts_with("hlp")
}
