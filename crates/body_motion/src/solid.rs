//! The inside of a body: how deep a point lies in the trunk, the head or a
//! leg, and which way leads out.

use glam::Vec3;

use crate::figure::{Figure, Part};
use crate::near::Surface;
use crate::pose::{Joint, Pose, Skeleton};

/// The step of the grid (metres).
const STEP: f32 = 0.02;
/// How far round the body the grid goes (metres).
const MARGIN: f32 = 0.03;

/// The distance from the skin at rest, and the joint that carries the
/// nearest skin, at the points of a grid.
#[derive(Debug, Clone)]
pub struct Solid {
    low: Vec3,
    size: [usize; 3],
    /// Below 0 inside.
    far: Vec<f32>,
    /// The index in `joints` of the nearest skin's joint.
    owner: Vec<u8>,
    /// Each joint that carries the body's skin, its place at rest, and the box
    /// round what it carries.
    joints: Vec<(usize, Joint, [Vec3; 2])>,
    skull: Option<Skull>,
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

/// The inside of a body in one pose.
#[derive(Debug)]
pub struct Trunk<'a> {
    solid: &'a Solid,
    /// From the posed joints back to where each carries the skin at rest.
    back: Vec<Joint>,
    /// The same for the head.
    skull: Joint,
}

impl Solid {
    /// The body of `figure` without its arms.
    pub fn new(figure: &Figure, skeleton: &Skeleton, skull: Option<Skull>) -> Solid {
        let trunk = |p: Part| p.arm().is_none();
        let triangles: Vec<[u32; 3]> = (figure.layers.iter())
            .flat_map(|l| l.triangles.iter().copied())
            .filter(|t| t.iter().all(|&i| trunk(figure.parts[i as usize])))
            .collect();
        let at = |t: &[u32; 3]| t.map(|i| figure.rest[i as usize]);
        let surface = Surface::new(triangles.iter().map(at).collect());
        let mut low = Vec3::splat(f32::MAX);
        let mut high = Vec3::splat(f32::MIN);
        for p in triangles.iter().flatten().map(|&i| figure.rest[i as usize]) {
            low = low.min(p);
            high = high.max(p);
        }
        if triangles.is_empty() {
            (low, high) = (Vec3::ZERO, Vec3::ZERO);
        }
        low -= Vec3::splat(MARGIN);
        high += Vec3::splat(MARGIN);
        let size = ((high - low) / STEP)
            .to_array()
            .map(|n| n.ceil() as usize + 1);
        let mut joints: Vec<(usize, Joint, [Vec3; 2])> = Vec::new();
        let mut far = Vec::with_capacity(size[0] * size[1] * size[2]);
        let mut owner = Vec::with_capacity(far.capacity());
        for z in 0..size[2] {
            for y in 0..size[1] {
                for x in 0..size[0] {
                    let p = low + Vec3::new(x as f32, y as f32, z as f32) * STEP;
                    // Far outside only the fact counts.
                    let near = surface.nearest(p, 0.25, 1);
                    let inside = surface.inside(p, 1);
                    let away = near.map_or(0.25, |n| n.0);
                    far.push(if inside { -away } else { away });
                    let carrier = near.map_or(0, |(_, _, t)| {
                        // A helper bone rides on its carrier.
                        let mut joint = usize::from(figure.carrier[triangles[t][0] as usize]);
                        while helper(&skeleton.names[joint]) {
                            match skeleton.parents[joint] {
                                Some(above) => joint = above,
                                None => break,
                            }
                        }
                        joint
                    });
                    let slot = joints
                        .iter()
                        .position(|j| j.0 == carrier)
                        .unwrap_or_else(|| {
                            joints.push((
                                carrier,
                                skeleton.rest_global[carrier],
                                [Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)],
                            ));
                            joints.len() - 1
                        });
                    owner.push(slot.min(255) as u8);
                    // A point that is inside has a grid point beside it that is.
                    if inside || away < 2.0 * STEP {
                        let [from, to] = &mut joints[slot].2;
                        (*from, *to) = (from.min(p - STEP), to.max(p + STEP));
                    }
                }
            }
        }
        Solid {
            low,
            size,
            far,
            owner,
            joints,
            skull,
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
    fn sample(&self, p: Vec3) -> Option<(f32, Vec3, u8)> {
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
        let near = [part.x, part.y, part.z].map(|t| usize::from(t > 0.5));
        let owner =
            self.owner[self.index([cell[0] + near[0], cell[1] + near[1], cell[2] + near[2]])];
        Some((far, out, owner))
    }

    /// The body in `pose`.
    pub fn posed(&self, pose: &Pose) -> Trunk<'_> {
        let mut trunk = Trunk {
            solid: self,
            back: vec![Joint::IDENTITY; self.joints.len()],
            skull: Joint::IDENTITY,
        };
        trunk.follow(pose, |_| true);
        trunk
    }
}

impl Trunk<'_> {
    /// Follows the joints that `moved` names to where `pose` has them.
    pub fn follow(&mut self, pose: &Pose, moved: impl Fn(usize) -> bool) {
        for (back, (joint, rest, _)) in self.back.iter_mut().zip(&self.solid.joints) {
            if moved(*joint) {
                *back = rest.then(pose.global[*joint].inverse());
            }
        }
        if let Some(skull) = self.solid.skull.filter(|s| moved(s.hook)) {
            self.skull = skull.rest.then(pose.global[skull.hook].inverse());
        }
    }

    /// How deep `p` (the model's space) lies in the posed body, and the way
    /// out of it. The body bends only at its joints here, so near a bend the
    /// depth is off by up to a centimetre.
    pub fn depth(&self, p: Vec3) -> Option<(f32, Vec3)> {
        let mut deepest: Option<(f32, Vec3)> = None;
        for (slot, (back, (_, _, [low, high]))) in
            self.back.iter().zip(&self.solid.joints).enumerate()
        {
            let there = back.point(p);
            if there.cmplt(*low).any() || there.cmpgt(*high).any() {
                continue;
            }
            let Some((far, out, owner)) = self.solid.sample(there) else {
                continue;
            };
            if far < 0.0 && usize::from(owner) == slot && deepest.is_none_or(|d| d.0 < -far) {
                deepest = Some((-far, back.turn.inverse() * out));
            }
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

/// Whether a joint only shapes the skin of the joint above it.
pub fn helper(name: &str) -> bool {
    let name = name.get(1..).unwrap_or("");
    name.starts_with("knee") || name.starts_with("elbow") || name.starts_with("hlp")
}
