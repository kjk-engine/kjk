//! A model that can be posed and skinned without a renderer: its nodes, the
//! points of its meshes with the bones that carry them, and which part of
//! the body each point belongs to.

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::{Matrix, ModelIr};
use glam::{Affine3A, Mat3A, Mat4, Quat, Vec3, Vec3A};

use crate::pose::Joint;

/// A side of the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Left, Side::Right];

    /// The letter that KOTOR's node names start with on this side.
    pub fn letter(self) -> char {
        match self {
            Side::Left => 'l',
            Side::Right => 'r',
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// The part of the body that a point belongs to, from the bone that carries
/// most of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    Torso,
    Head,
    UpperArm(Side),
    Forearm(Side),
    Hand(Side),
    /// A finger, 0 for the thumb to 4 for the little finger. A retail hand
    /// has fewer fingers.
    Finger(Side, u8),
    Thigh(Side),
    Shin(Side),
    Foot(Side),
    Other,
}

impl Part {
    /// Whether the part is the hand or one of its fingers.
    pub fn hand(self, side: Side) -> bool {
        matches!(self, Part::Hand(s) | Part::Finger(s, _) if s == side)
    }

    pub fn arm(self) -> Option<Side> {
        match self {
            Part::UpperArm(s) | Part::Forearm(s) | Part::Hand(s) | Part::Finger(s, _) => Some(s),
            _ => None,
        }
    }
}

/// The part that the node `name` moves, or `None` for a node that belongs to
/// its parent's part (a helper bone, a hook).
fn part_of(name: &str) -> Option<Part> {
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "pelvis_g" | "torso_g" | "torsoupr_g" | "pelvis" | "thoracic" | "upper_lumbar"
        | "lower_lumbar" | "motion" | "torsocloth_g" => return Some(Part::Torso),
        "neck_g" | "head_g" | "headhook" | "cervical" | "cranium" | "ceyebrow" | "jaw"
        | "face_always_" => return Some(Part::Head),
        _ => {}
    }
    let (side, rest) = match name.split_at_checked(1)? {
        ("l", rest) => (Side::Left, rest),
        ("r", rest) => (Side::Right, rest),
        _ => return None,
    };
    // `rafngrb_g` to `rdfngrb_g`: the letter after the side is the finger,
    // from the index finger to the little finger.
    if let Some((letter, more)) = rest.split_at_checked(1)
        && more.starts_with("fngr")
        && let Some(finger) = "abcd".find(letter)
    {
        return Some(Part::Finger(side, finger as u8 + 1));
    }
    Some(match rest {
        "collar_g" | "clavical" => Part::Torso,
        "bicep_g" | "bicepl_g" | "humerus" | "humerusx" => Part::UpperArm(side),
        "forearm_g" | "radius" | "radiusx" => Part::Forearm(side),
        "hand_g" | "hand" => Part::Hand(side),
        "thigh_g" | "femuryz" | "femurx" => Part::Thigh(side),
        "shin_g" | "tibia" => Part::Shin(side),
        "foot_g" | "talus" => Part::Foot(side),
        _ if rest.starts_with("thumb") || rest.starts_with("_d1") => Part::Finger(side, 0),
        _ if rest.starts_with("_d2") => Part::Finger(side, 1),
        _ if rest.starts_with("_d4") => Part::Finger(side, 3),
        _ if rest.starts_with("toe") => Part::Foot(side),
        _ => return None,
    })
}

/// One mesh of a figure.
#[derive(Debug, Clone)]
pub struct Layer {
    /// The name of the mesh's node.
    pub name: String,
    /// The first of its points, and one past the last.
    pub points: std::ops::Range<usize>,
    pub triangles: Vec<[u32; 3]>,
}

#[derive(Debug, Clone, Copy)]
struct Carried {
    at: Vec3A,
    normal: Vec3A,
    slots: [u16; 4],
    weights: [f32; 4],
}

/// The name that a mesh had before the packer split it for its bones, which
/// adds `_p1`, `_p2` and so on.
fn unsplit(name: &str) -> &str {
    match name.rsplit_once("_p") {
        Some((whole, number))
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) =>
        {
            whole
        }
        _ => name,
    }
}

/// A model ready to be posed.
#[derive(Debug, Clone)]
pub struct Figure {
    pub ir: ModelIr,
    pub layers: Vec<Layer>,
    pub parts: Vec<Part>,
    /// The place of each point in the rest pose.
    pub rest: Vec<Vec3>,
    /// The node with the most weight on each point.
    pub carrier: Vec<u16>,
    points: Vec<Carried>,
    /// Each bone slot of every mesh: its node, and what takes the mesh's
    /// points into that node's space.
    slots: Vec<(usize, Affine3A)>,
    /// The part of each node, taken from the nearest node above it that has
    /// one.
    pub node_parts: Vec<Part>,
    /// Every node after the node above it.
    order: Vec<usize>,
}

pub fn affine(m: &Matrix) -> Affine3A {
    Affine3A::from_mat3_translation(
        glam::Mat3::from_cols_array_2d(&[
            [m[0][0], m[1][0], m[2][0]],
            [m[0][1], m[1][1], m[2][1]],
            [m[0][2], m[1][2], m[2][2]],
        ]),
        Vec3::new(m[0][3], m[1][3], m[2][3]),
    )
}

pub fn local(place: [f32; 3], turn: [f32; 4]) -> Affine3A {
    let q = Quat::from_array(turn);
    let q = if q.length_squared() > 1e-8 {
        q.normalize()
    } else {
        Quat::IDENTITY
    };
    Affine3A::from_rotation_translation(q, Vec3::from_array(place))
}

impl Figure {
    /// `ir` with the meshes that `keep` takes, by the name of their node.
    pub fn new(ir: ModelIr, keep: impl Fn(&str) -> bool) -> Figure {
        // Jedi Academy's skeleton lists some bones before their parents.
        let mut order: Vec<usize> = Vec::with_capacity(ir.nodes.len());
        let mut listed = vec![false; ir.nodes.len()];
        while order.len() < ir.nodes.len() {
            let before = order.len();
            for (n, node) in ir.nodes.iter().enumerate() {
                if !listed[n] && node.parent.is_none_or(|p| listed[p]) {
                    listed[n] = true;
                    order.push(n);
                }
            }
            assert!(
                order.len() > before,
                "{}: its nodes hang in a circle",
                ir.name
            );
        }
        let mut node_parts = vec![Part::Other; ir.nodes.len()];
        for &n in &order {
            let node = &ir.nodes[n];
            let above = node.parent.map_or(Part::Other, |p| node_parts[p]);
            node_parts[n] = part_of(&node.name).unwrap_or(above);
        }
        let mut figure = Figure {
            layers: Vec::new(),
            parts: Vec::new(),
            rest: Vec::new(),
            carrier: Vec::new(),
            points: Vec::new(),
            slots: Vec::new(),
            node_parts,
            order,
            ir,
        };
        for index in 0..figure.ir.meshes.len() {
            let name = figure.ir.nodes[figure.ir.meshes[index].node].name.clone();
            if keep(&name) {
                figure.add(index, name);
            }
        }
        figure.join();
        let nodes = figure.rest_nodes();
        let mut rest = Vec::new();
        figure.skin(&nodes, &mut rest);
        figure.rest = rest;
        figure
    }

    fn add(&mut self, index: usize, name: String) {
        let mesh = &self.ir.meshes[index];
        let first_slot = self.slots.len() as u16;
        let first = self.points.len();
        match &mesh.skin {
            Some(skin) => {
                for (slot, &joint) in skin.joints.iter().enumerate() {
                    self.slots.push((joint, affine(&skin.inverse_binds[slot])));
                }
            }
            None => self.slots.push((mesh.node, Affine3A::IDENTITY)),
        }
        for (v, p) in mesh.positions.iter().enumerate() {
            let (slots, weights) = match &mesh.skin {
                Some(skin) => {
                    let w = skin.vertex_weights[v];
                    let sum: f32 = w.iter().sum();
                    (
                        skin.vertex_joints[v].map(|s| s + first_slot),
                        w.map(|w| if sum > 0.0 { w / sum } else { 0.0 }),
                    )
                }
                None => ([first_slot; 4], [1.0, 0.0, 0.0, 0.0]),
            };
            // The packer lists a point's bones in any order.
            let mut listed = [0, 1, 2, 3].map(|i| (slots[i], weights[i]));
            listed.sort_by(|a, b| {
                let node = |slot: u16| self.slots[usize::from(slot)].0;
                (b.1.total_cmp(&a.1)).then_with(|| node(a.0).cmp(&node(b.0)))
            });
            let (slots, weights) = (listed.map(|l| l.0), listed.map(|l| l.1));
            let normal = mesh.normals.get(v).map_or(Vec3A::Z, |n| (*n).into());
            // Several helper bones may share a carrier's part, so the part
            // is the one with the most weight, not the strongest bone's.
            let mut shares: Vec<(Part, f32, usize)> = Vec::new();
            for (slot, weight) in slots.iter().zip(weights) {
                let node = self.slots[usize::from(*slot)].0;
                let part = self.node_parts[node];
                match shares.iter_mut().find(|share| share.0 == part) {
                    Some(share) => share.1 += weight,
                    None => shares.push((part, weight, node)),
                }
            }
            let most = shares
                .iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map_or((Part::Other, 0), |s| (s.0, s.2));
            self.parts.push(most.0);
            self.carrier.push(most.1 as u16);
            self.points.push(Carried {
                at: (*p).into(),
                normal,
                slots,
                weights,
            });
        }
        let triangles = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| t.map(|i| i + first as u32))
            .collect();
        self.layers.push(Layer {
            name,
            points: first..self.points.len(),
            triangles,
        });
    }

    /// Makes one mesh again of what the packer split for its bones. The order
    /// of its points and triangles then depends on their places alone, so a
    /// body moves the same way however it was packed.
    fn join(&mut self) {
        if self.layers.iter().all(|l| unsplit(&l.name) == l.name) {
            return;
        }
        let layers = std::mem::take(&mut self.layers);
        let points = std::mem::take(&mut self.points);
        let parts = std::mem::take(&mut self.parts);
        let carrier = std::mem::take(&mut self.carrier);
        let mut names: Vec<&str> = layers.iter().map(|l| unsplit(&l.name)).collect();
        names.sort_unstable();
        names.dedup();
        for name in names {
            let own = || layers.iter().filter(|l| unsplit(&l.name) == name);
            let order = |&a: &usize, &b: &usize| {
                let [a, b] = [a, b].map(|i| points[i].at.to_array());
                (a[2].total_cmp(&b[2]))
                    .then_with(|| a[1].total_cmp(&b[1]))
                    .then_with(|| a[0].total_cmp(&b[0]))
            };
            let mut sorted: Vec<usize> = own().flat_map(|l| l.points.clone()).collect();
            sorted.sort_by(order);
            // Split meshes share the points along their border.
            let first = self.points.len();
            let mut new = std::collections::HashMap::new();
            let mut last: Option<usize> = None;
            for i in sorted {
                if last.is_none_or(|last| order(&last, &i).is_ne()) {
                    self.points.push(points[i]);
                    self.parts.push(parts[i]);
                    self.carrier.push(carrier[i]);
                    last = Some(i);
                }
                new.insert(i as u32, self.points.len() as u32 - 1);
            }
            let mut triangles: Vec<[u32; 3]> = own()
                .flat_map(|l| &l.triangles)
                .map(|t| {
                    let [a, b, c] = t.map(|i| new[&i]);
                    match a.min(b).min(c) {
                        low if low == a => [a, b, c],
                        low if low == b => [b, c, a],
                        _ => [c, a, b],
                    }
                })
                .collect();
            triangles.sort_unstable();
            self.layers.push(Layer {
                name: name.to_string(),
                points: first..self.points.len(),
                triangles,
            });
        }
    }

    /// Hangs the mesh `name` of `other` on the node `hook`, so that it moves
    /// with it as one piece. A head is a model of its own.
    pub fn hang(
        &mut self,
        other: &Figure,
        name: &str,
        hook: &str,
        part: Part,
    ) -> Result<(), String> {
        let node = self
            .node(hook)
            .ok_or_else(|| format!("{}: no node {hook}", self.ir.name))?;
        let layer = other
            .layer(name)
            .ok_or_else(|| format!("{}: no mesh {name}", other.ir.name))?;
        let world = self.rest_nodes()[node];
        let slot = self.slots.len() as u16;
        self.slots.push((node, Affine3A::IDENTITY));
        let first = self.points.len();
        for i in layer.points.clone() {
            self.points.push(Carried {
                at: other.rest[i].into(),
                normal: Vec3A::Z,
                slots: [slot; 4],
                weights: [1.0, 0.0, 0.0, 0.0],
            });
            self.parts.push(part);
            self.carrier.push(node as u16);
            self.rest.push(world.transform_point3(other.rest[i]));
        }
        let shift = first as i64 - layer.points.start as i64;
        self.layers.push(Layer {
            name: format!("{} {name}", other.ir.name),
            points: first..self.points.len(),
            triangles: (layer.triangles.iter())
                .map(|t| t.map(|i| (i64::from(i) + shift) as u32))
                .collect(),
        });
        Ok(())
    }

    /// Where the skin at `point` is with the joints at `global`.
    pub fn skin_at(&self, point: usize, global: &[Joint]) -> Vec3 {
        let carried = &self.points[point];
        let mut at = Vec3::ZERO;
        for (slot, weight) in carried.slots.iter().zip(carried.weights) {
            if weight > 0.0 {
                let (node, bind) = &self.slots[usize::from(*slot)];
                at += global[*node].point(bind.transform_point3a(carried.at).into()) * weight;
            }
        }
        at
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub fn layer(&self, name: &str) -> Option<&Layer> {
        self.layers
            .iter()
            .find(|l| l.name.eq_ignore_ascii_case(name))
    }

    pub fn node(&self, name: &str) -> Option<usize> {
        self.ir.node_index(name)
    }

    /// What takes the points of the skin into the space of `node`, if the
    /// node carries skin.
    pub fn bind(&self, node: usize) -> Option<Affine3A> {
        self.slots
            .iter()
            .find(|slot| slot.0 == node)
            .map(|slot| slot.1)
    }

    /// Where the joint `node` was when the skin was modelled, if it carries
    /// skin.
    pub fn made(&self, node: usize) -> Option<Joint> {
        let (_, turn, at) = Mat4::from(self.bind(node)?.inverse()).to_scale_rotation_translation();
        Some(Joint { at, turn })
    }

    /// Every node in the model's space at rest.
    pub fn rest_nodes(&self) -> Vec<Affine3A> {
        self.nodes_by(|node| {
            let node = &self.ir.nodes[node];
            local(node.translation, node.rotation)
        })
    }

    pub fn nodes_by(&self, at: impl Fn(usize) -> Affine3A) -> Vec<Affine3A> {
        let mut worlds = vec![Affine3A::IDENTITY; self.ir.nodes.len()];
        for &n in &self.order {
            let here = at(n);
            worlds[n] = self.ir.nodes[n].parent.map_or(here, |p| worlds[p] * here);
        }
        worlds
    }

    /// Every node in the model's space `at` seconds into `clip`, which is
    /// bound to this model as `bound` (`AnimationIr::bind`).
    pub fn nodes_at(&self, clip: &AnimationIr, bound: &[Option<usize>], at: f32) -> Vec<Affine3A> {
        let scale = self.ir.animation_scale;
        self.nodes_by(|n| {
            let node = &self.ir.nodes[n];
            let (place, turn) = clip.local(bound[n], (node.translation, node.rotation), scale, at);
            local(place, turn)
        })
    }

    fn carried(&self, nodes: &[Affine3A]) -> Vec<Affine3A> {
        self.slots
            .iter()
            .map(|(node, bind)| nodes[*node] * *bind)
            .collect()
    }

    /// The points with the nodes at `nodes`.
    pub fn skin(&self, nodes: &[Affine3A], out: &mut Vec<Vec3>) {
        let bones = self.carried(nodes);
        out.clear();
        out.extend(self.points.iter().map(|point| {
            let mut at = Vec3A::ZERO;
            for (slot, weight) in point.slots.iter().zip(point.weights) {
                if weight > 0.0 {
                    at += weight * bones[usize::from(*slot)].transform_point3a(point.at);
                }
            }
            Vec3::from(at)
        }));
    }

    /// The normals with the nodes at `nodes`.
    pub fn normals(&self, nodes: &[Affine3A], out: &mut Vec<Vec3>) {
        let bones: Vec<Mat3A> = self.carried(nodes).iter().map(|b| b.matrix3).collect();
        out.clear();
        out.extend(self.points.iter().map(|point| {
            let mut n = Vec3A::ZERO;
            for (slot, weight) in point.slots.iter().zip(point.weights) {
                if weight > 0.0 {
                    n += weight * (bones[usize::from(*slot)] * point.normal);
                }
            }
            Vec3::from(n.normalize_or_zero())
        }));
    }

    /// The normal of one point with the nodes at `nodes`.
    pub fn normal(&self, nodes: &[Affine3A], index: usize) -> Vec3 {
        let point = &self.points[index];
        let mut n = Vec3A::ZERO;
        for (slot, weight) in point.slots.iter().zip(point.weights) {
            let (node, bind) = &self.slots[usize::from(*slot)];
            n += weight * (nodes[*node].matrix3 * (bind.matrix3 * point.normal));
        }
        Vec3::from(n.normalize_or_zero())
    }

    /// What carries a point: each node, its share, and the point in its space.
    pub fn carriers(&self, index: usize) -> impl Iterator<Item = (usize, f32, Vec3A)> + '_ {
        let point = &self.points[index];
        (point.slots.iter().zip(point.weights))
            .filter(|(_, weight)| *weight > 0.0)
            .map(|(slot, weight)| {
                let (node, bind) = &self.slots[usize::from(*slot)];
                (*node, weight, bind.transform_point3a(point.at))
            })
    }

    /// One point with the nodes at `nodes`.
    pub fn place(&self, nodes: &[Affine3A], index: usize) -> Vec3 {
        let point = &self.points[index];
        let mut at = Vec3A::ZERO;
        for (slot, weight) in point.slots.iter().zip(point.weights) {
            if weight > 0.0 {
                let (node, bind) = &self.slots[usize::from(*slot)];
                at += weight * nodes[*node].transform_point3a(bind.transform_point3a(point.at));
            }
        }
        Vec3::from(at)
    }
}
