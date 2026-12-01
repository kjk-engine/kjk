//! A body's skin as triangles, and how far a point lies inside or outside
//! it (`Surface`). The hilt's belt loop and resting lean are fitted to it
//! (`fit`).
//!
//! This is the triangle test of `hip_place.rs` in pull request 857 of
//! kjk-engine/kjk, by David (Superd22), taken over unchanged but for the
//! derives on `Surface` and `Surface::moved`. That pull request fits one
//! fixed place per body with it. Here it sets where a swinging hilt rests.

use asset_odyssey::model::{Matrix, ModelIr};
use bevy::prelude::*;

use crate::scene::to_mat4;

/// A body's triangles, either all but its arms' or its arms' alone, in one
/// pose.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Surface {
    triangles: Vec<[Vec3; 3]>,
    /// For each triangle, the way its outside faces.
    outside: Vec<Vec3>,
}

/// A body's triangles that are not an arm's, which pose they are in, and
/// which way each faces.
pub(crate) struct BodySkin<'a> {
    ir: &'a ModelIr,
    /// Per mesh, its triangles (vertex indexes) and whether each one's
    /// winding faces against its vertex normals.
    parts: Vec<(usize, Vec<[u32; 3]>, Vec<bool>)>,
}

/// The node `node` and every node under it.
fn subtree(ir: &ModelIr, node: usize) -> Vec<usize> {
    (0..ir.nodes.len())
        .filter(|&other| {
            let mut at = Some(other);
            while let Some(index) = at {
                if index == node {
                    return true;
                }
                at = ir.nodes[index].parent;
            }
            false
        })
        .collect()
}

/// The nodes of the arms: each hand and every node above it that carries
/// that hand alone, the shoulder at the top.
fn arm_nodes(ir: &ModelIr) -> Vec<usize> {
    let hands: Vec<usize> = crate::weapons::hand_nodes(ir, None)
        .into_iter()
        .flatten()
        .map(|(node, _)| node)
        .collect();
    let mut arms = Vec::new();
    for &hand in &hands {
        let mut at = hand;
        loop {
            arms.push(at);
            let Some(parent) = ir.nodes[at].parent else {
                break;
            };
            let below = subtree(ir, parent);
            if hands.iter().filter(|other| below.contains(other)).count() > 1 {
                break;
            }
            at = parent;
        }
    }
    arms
}

impl<'a> BodySkin<'a> {
    pub(crate) fn new(ir: &'a ModelIr) -> Self {
        Self::of(ir, false)
    }

    /// The triangles of the arms and hands alone.
    pub(crate) fn arms(ir: &'a ModelIr) -> Self {
        Self::of(ir, true)
    }

    fn of(ir: &'a ModelIr, keep_arms: bool) -> Self {
        let arms = arm_nodes(ir);
        let mut skin = BodySkin {
            ir,
            parts: Vec::new(),
        };
        let rest: Vec<Matrix> = ir.nodes.iter().map(|node| node.world).collect();
        for (index, mesh) in ir.meshes.iter().enumerate() {
            if ir.folded.iter().any(|folded| folded.node == mesh.node) {
                continue;
            }
            let at = skin.positions(index, &rest);
            let node_world = to_mat4(&ir.nodes[mesh.node].world);
            let normals: Vec<Vec3> = mesh
                .normals
                .iter()
                .map(|&n| node_world.transform_vector3(Vec3::from_array(n)))
                .collect();
            let hung_on_arm = mesh.skin.is_none() && {
                let mut at = Some(mesh.node);
                let mut found = false;
                while let Some(index) = at {
                    found |= arms.contains(&index);
                    at = ir.nodes[index].parent;
                }
                found
            };
            let arm_vertex = |vertex: usize| {
                hung_on_arm
                    || mesh.skin.as_ref().is_some_and(|skin| {
                        let (joints, weights) = (
                            skin.vertex_joints.get(vertex),
                            skin.vertex_weights.get(vertex),
                        );
                        joints.zip(weights).is_some_and(|(joints, weights)| {
                            let top = (0..4).max_by(|&a, &b| weights[a].total_cmp(&weights[b]));
                            top.and_then(|slot| skin.joints.get(usize::from(joints[slot])))
                                .is_some_and(|joint| arms.contains(joint))
                        })
                    })
            };
            let (mut triangles, mut flips) = (Vec::new(), Vec::new());
            for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                let ids = [a as usize, b as usize, c as usize];
                if ids.iter().any(|&id| id >= at.len()) {
                    continue;
                }
                if ids.iter().any(|&id| arm_vertex(id)) != keep_arms {
                    continue;
                }
                let face = (at[ids[1]] - at[ids[0]]).cross(at[ids[2]] - at[ids[0]]);
                let toward: Vec3 = ids
                    .iter()
                    .map(|&id| normals.get(id).copied().unwrap_or(Vec3::ZERO))
                    .sum();
                triangles.push([a, b, c]);
                flips.push(face.dot(toward) < 0.0);
            }
            skin.parts.push((index, triangles, flips));
        }
        skin
    }

    /// The vertices of mesh `mesh` in the model's space with the nodes at
    /// `worlds`.
    fn positions(&self, mesh: usize, worlds: &[Matrix]) -> Vec<Vec3> {
        let mesh = &self.ir.meshes[mesh];
        let own = to_mat4(&worlds[mesh.node]);
        let skin = mesh.skin.as_ref().filter(|skin| {
            skin.vertex_joints.len() == mesh.positions.len()
                && skin.vertex_weights.len() == mesh.positions.len()
        });
        let Some(skin) = skin else {
            return mesh
                .positions
                .iter()
                .map(|&p| own.transform_point3(Vec3::from_array(p)))
                .collect();
        };
        let bones: Vec<Mat4> = skin
            .joints
            .iter()
            .zip(&skin.inverse_binds)
            .map(|(&joint, inverse)| to_mat4(&worlds[joint]) * to_mat4(inverse))
            .collect();
        mesh.positions
            .iter()
            .zip(skin.vertex_joints.iter().zip(&skin.vertex_weights))
            .map(|(&p, (joints, weights))| {
                let p = Vec3::from_array(p);
                let mut sum = Vec3::ZERO;
                let mut total = 0.0;
                for (&joint, &weight) in joints.iter().zip(weights) {
                    if let Some(bone) = bones.get(usize::from(joint)).filter(|_| weight > 0.0) {
                        sum += bone.transform_point3(p) * weight;
                        total += weight;
                    }
                }
                if total > 0.0 {
                    sum / total
                } else {
                    own.transform_point3(p)
                }
            })
            .collect()
    }

    /// The surface with the nodes at `worlds`.
    pub(crate) fn surface(&self, worlds: &[Matrix]) -> Surface {
        let (mut triangles, mut outside) = (Vec::new(), Vec::new());
        for (mesh, ids, flips) in &self.parts {
            let at = self.positions(*mesh, worlds);
            for (&[a, b, c], &flip) in ids.iter().zip(flips) {
                let corners = [at[a as usize], at[b as usize], at[c as usize]];
                let face = (corners[1] - corners[0])
                    .cross(corners[2] - corners[0])
                    .normalize_or_zero();
                triangles.push(corners);
                outside.push(if flip { -face } else { face });
            }
        }
        Surface { triangles, outside }
    }
}

impl Surface {
    /// The surface moved by `by`.
    pub(crate) fn moved(mut self, by: Vec3) -> Surface {
        for corners in &mut self.triangles {
            for corner in corners {
                *corner += by;
            }
        }
        self
    }

    /// How many triangles it has.
    pub(crate) fn len(&self) -> usize {
        self.triangles.len()
    }

    /// How far (metres) `point` stands outside the cloth: how far along the
    /// level line from it toward `axis` to the nearest triangle that the
    /// line crosses, when that triangle faces away from `axis`. None for a
    /// point inside the cloth, or one with no triangle toward `axis`.
    pub(crate) fn gap(&self, point: Vec3, axis: Vec3) -> Option<f32> {
        let mut way = Vec3::new(axis.x - point.x, axis.y - point.y, 0.0);
        if way.length() < 1e-4 {
            return None;
        }
        way = way.normalize();
        let mut nearest: Option<(f32, bool)> = None;
        for (corners, outside) in self.triangles.iter().zip(&self.outside) {
            let Some(at) = crossing(point, way, corners) else {
                continue;
            };
            if nearest.is_none_or(|(best, _)| at < best) {
                nearest = Some((at, outside.dot(way) < 0.0));
            }
        }
        match nearest {
            Some((at, true)) => Some(at),
            _ => None,
        }
    }

    /// The triangles that reach into the heights `low` to `high` and come
    /// within `reach` of `axis` across the floor: the only ones a hilt at
    /// the hip can lie inside.
    pub(crate) fn near(&self, (low, high): (f32, f32), axis: Vec3, reach: f32) -> Surface {
        let (mut triangles, mut outside) = (Vec::new(), Vec::new());
        for (corners, facing) in self.triangles.iter().zip(&self.outside) {
            let (bottom, top) = corners
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), c| {
                    (lo.min(c.z), hi.max(c.z))
                });
            let across = corners
                .iter()
                .map(|c| Vec2::new(c.x - axis.x, c.y - axis.y).length())
                .fold(f32::INFINITY, f32::min);
            if top >= low && bottom <= high && across <= reach {
                triangles.push(*corners);
                outside.push(*facing);
            }
        }
        Surface { triangles, outside }
    }

    /// How far (metres) `point` lies inside the cloth: how far along the
    /// level line from `axis` through it to the nearest triangle that the
    /// line crosses, when that triangle faces away from `axis`. A point
    /// outside the cloth, or one with no triangle past it, is 0.
    pub(crate) fn depth(&self, point: Vec3, axis: Vec3) -> f32 {
        let mut way = Vec3::new(point.x - axis.x, point.y - axis.y, 0.0);
        if way.length() < 1e-4 {
            way = Vec3::X;
        }
        let way = way.normalize();
        let mut nearest: Option<(f32, bool)> = None;
        for (corners, outside) in self.triangles.iter().zip(&self.outside) {
            let Some(at) = crossing(point, way, corners) else {
                continue;
            };
            if nearest.is_none_or(|(best, _)| at < best) {
                nearest = Some((at, outside.dot(way) > 0.0));
            }
        }
        match nearest {
            Some((at, true)) => at,
            _ => 0.0,
        }
    }
}

/// How far along the ray from `from` going `way` it meets `triangle`.
fn crossing(from: Vec3, way: Vec3, triangle: &[Vec3; 3]) -> Option<f32> {
    let [a, b, c] = *triangle;
    let (ab, ac) = (b - a, c - a);
    let p = way.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let to = from - a;
    let u = to.dot(p) / det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = to.cross(ab);
    let v = way.dot(q) / det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = ac.dot(q) / det;
    (t > 1e-5).then_some(t)
}
