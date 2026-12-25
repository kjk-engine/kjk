//! A game's body measured for the clips: its joints at rest, how long its
//! limbs are, and how thick it is where it touches a seat, a wall and the
//! ground.

use asset_odyssey::model::ModelIr;
use glam::{Quat, Vec3};

use crate::clip::{Side, author};
use crate::joints::{Joints, Limbs};

#[derive(Debug, Clone)]
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub place: Vec3,
    pub turn: Quat,
    /// In its parent.
    pub local: (Vec3, Quat),
}

#[derive(Debug, Clone)]
pub struct Body {
    pub nodes: Vec<Node>,
    pub joints: Joints,
    /// Middle of the hip joints at rest.
    pub hips: Vec3,
    pub thigh: f32,
    pub shin: f32,
    pub upper: f32,
    pub fore: f32,
    pub ankle: f32,
    /// The ball of the foot ahead of the ankle.
    pub ball: f32,
    pub seat: f32,
    pub back: f32,
    pub knee: f32,
    /// From its head joint to where the author's sits in the head.
    pub head: Vec3,
    /// How far its hips stand further from a wall at its side than the
    /// author's (`check::fitted`), and the hips' place (x) this is for.
    pub aside: (f32, f32),
    /// What its clips' places are divided by (`ModelIr::animation_scale`).
    pub scale: f32,
}

/// A hand's turn from where its fingers point and where its palm faces.
pub fn hand_axes(fingers: Vec3, palm: Vec3) -> Quat {
    frame(fingers, palm)
}

/// The turn whose first axis is `along` and whose second is `out`, as far
/// as it is across the first.
pub fn frame(along: Vec3, out: Vec3) -> Quat {
    let a = along.normalize_or(Vec3::X);
    let b = (out - a * out.dot(a)).normalize_or(a.any_orthonormal_vector());
    Quat::from_mat3(&glam::Mat3::from_cols(a, b, a.cross(b))).normalize()
}

impl Body {
    /// `ir` measured, when it has a person's joints.
    pub fn new(ir: &ModelIr) -> Option<Body> {
        let nodes: Vec<Node> = (ir.nodes.iter())
            .map(|n| {
                let (_, turn, place) = mat(&n.world).to_scale_rotation_translation();
                Node {
                    name: n.name.clone(),
                    parent: n.parent,
                    place,
                    turn: turn.normalize(),
                    local: (
                        Vec3::from_array(n.translation),
                        Quat::from_array(n.rotation).normalize(),
                    ),
                }
            })
            .collect();
        let joints = Joints::of(&nodes)?;
        let limbs = &joints.limbs;
        let far = |a: usize, b: usize| nodes[a].place.distance(nodes[b].place);
        let mean = |of: &dyn Fn(&Limbs) -> f32| (of(&limbs[0]) + of(&limbs[1])) / 2.0;
        let hips = (nodes[limbs[0].thigh].place + nodes[limbs[1].thigh].place) / 2.0;
        let mut body = Body {
            hips,
            thigh: mean(&|l| far(l.thigh, l.shin)),
            shin: mean(&|l| far(l.shin, l.foot)),
            upper: mean(&|l| far(l.bicep, l.forearm)),
            fore: mean(&|l| far(l.forearm, l.hand)),
            ankle: mean(&|l| nodes[l.foot].place.z),
            ball: mean(&|l| {
                l.toe.map_or(author::BALL, |toe| {
                    nodes[toe].place.y - nodes[l.foot].place.y
                })
            }),
            seat: author::SEAT,
            back: author::BACK,
            knee: 0.055,
            head: Vec3::ZERO,
            aside: (0.0, 1.0),
            scale: match ir.animation_scale {
                0.0 => 1.0,
                scale => scale,
            },
            joints,
            nodes,
        };
        body.measure(ir);
        Some(body)
    }

    pub fn limbs(&self, side: Side) -> &Limbs {
        &self.joints.limbs[usize::from(side == Side::R)]
    }

    /// Its legs and arms against the author's.
    pub fn leg_ratio(&self) -> f32 {
        (self.thigh + self.shin) / (author::THIGH + author::SHIN)
    }
    pub fn arm_ratio(&self) -> f32 {
        (self.upper + self.fore) / author::ARM
    }

    /// The hip joints' height when it stands.
    pub fn stand(&self) -> f32 {
        self.hips.z
    }

    /// How thick the body is behind its hip joints, behind its thighs and
    /// before its knees, and where in its head the head joint sits, from its
    /// skin at rest.
    fn measure(&mut self, ir: &ModelIr) {
        let points = skin_points(ir);
        let thighs = [Side::L, Side::R].map(|side| self.limbs(side).thigh);
        let knee = self.nodes[self.limbs(Side::L).shin].place;
        let hips = self.hips;
        let most = |of: Vec<f32>, least: f32, usual: f32| {
            let mut of = of;
            of.sort_by(f32::total_cmp);
            match of.len() {
                0..=3 => usual,
                n => of[(n * 9 / 10).min(n - 1)].max(least),
            }
        };
        let behind = |low: f32, high: f32, nodes: &dyn Fn(usize) -> bool| {
            (points.iter())
                .filter(|(p, node)| {
                    p.z > hips.z + low && p.z < hips.z + high && p.y < hips.y && nodes(*node)
                })
                .map(|(p, _)| hips.y - p.y)
                .collect::<Vec<f32>>()
        };
        self.back = most(behind(-0.06, 0.16, &|_| true), 0.08, author::BACK);
        self.seat = most(
            behind(-0.2, 0.0, &|node| thighs.contains(&node)),
            0.06,
            author::SEAT,
        );
        let front = (points.iter())
            .filter(|(p, _)| (p.z - knee.z).abs() < 0.05)
            .map(|(p, _)| p.y - knee.y)
            .filter(|y| *y > 0.0)
            .collect();
        self.knee = most(front, 0.04, 0.055);
        if let Some(head) = self.joints.head.filter(|_| !self.joints.head_known) {
            let far = |axis: Vec3| {
                (points.iter().filter(|(_, node)| *node == head))
                    .map(|(p, _)| (*p - self.nodes[head].place).dot(axis))
                    .reduce(f32::max)
            };
            if let (Some(front), Some(crown)) = (far(Vec3::Y), far(Vec3::Z)) {
                self.head = Vec3::new(0.0, front - author::NOSE, crown - author::CROWN);
            }
        }
    }
}

/// Every skin vertex at rest with the node that moves it most, and every
/// rigid mesh's with its own node.
pub fn skin_points(ir: &ModelIr) -> Vec<(Vec3, usize)> {
    let mut points = Vec::new();
    for mesh in ir.meshes.iter().filter(|m| m.alpha > 0.0) {
        let world = mat(&ir.nodes[mesh.node].world);
        for (k, p) in mesh.positions.iter().enumerate() {
            let node = mesh.skin.as_ref().map_or(mesh.node, |skin| {
                let weights = skin.vertex_weights[k];
                let best = (0..4).max_by(|a, b| weights[*a].total_cmp(&weights[*b]));
                skin.joints[usize::from(skin.vertex_joints[k][best.unwrap_or(0)])]
            });
            points.push((world.transform_point3(Vec3::from_array(*p)), node));
        }
    }
    points
}

/// A model's matrix as glam's.
pub fn mat(rows: &asset_odyssey::model::Matrix) -> glam::Mat4 {
    glam::Mat4::from_cols_array_2d(rows).transpose()
}
