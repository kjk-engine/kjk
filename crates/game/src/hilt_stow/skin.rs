//! A body's skin as triangles, and how far a point lies inside or outside
//! it (`Surface`). The hilt's belt loop and resting lean are fitted to it
//! (`fit`).
//!
//! This is the triangle test of `hip_place.rs` in pull request 857 of
//! kjk-engine/kjk, by David (Superd22), taken over unchanged but for the
//! derives on `Surface` and `Surface::moved`. That pull request fits one
//! fixed place per body with it. Here it sets where a swinging hilt rests.

use asset_odyssey::model::{Matrix, MeshIr, ModelIr, SkinIr};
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

/// What moves a point of a body's skin: up to four nodes, the share of each, and
/// where the point is in the space of that node. A share of 0 is an empty place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bound {
    pub by: [(usize, f32, Vec3); 4],
}

/// The node that moves vertex `vertex` of `skin` the most.
pub(crate) fn top_joint(skin: &SkinIr, vertex: usize) -> Option<usize> {
    let joints = skin.vertex_joints.get(vertex)?;
    let weights = skin.vertex_weights.get(vertex)?;
    let top = (0..4).max_by(|&a, &b| weights[a].total_cmp(&weights[b]))?;
    skin.joints.get(usize::from(joints[top])).copied()
}

/// What moves the point `own` of `mesh`, which lies between the vertices `near`
/// with the share of each.
fn bind(mesh: &MeshIr, own: Vec3, near: &[(usize, f32)]) -> Bound {
    let mut shares: Vec<(usize, f32, Vec3)> = Vec::new();
    for (skin, &(vertex, part)) in mesh
        .skin
        .iter()
        .flat_map(|skin| near.iter().map(move |n| (skin, n)))
    {
        let joints = skin.vertex_joints.get(vertex).into_iter().flatten();
        let weights = skin.vertex_weights.get(vertex).into_iter().flatten();
        for (&joint, &weight) in joints.zip(weights) {
            let joint = usize::from(joint);
            let node = skin.joints.get(joint).zip(skin.inverse_binds.get(joint));
            let Some((&node, inverse)) = node.filter(|_| weight * part > 0.0) else {
                continue;
            };
            match shares.iter_mut().find(|(other, ..)| *other == node) {
                Some((_, share, _)) => *share += weight * part,
                None => {
                    let at = to_mat4(inverse).transform_point3(own);
                    shares.push((node, weight * part, at));
                }
            }
        }
    }
    shares.sort_by(|a, b| b.1.total_cmp(&a.1));
    shares.truncate(4);
    let total: f32 = shares.iter().map(|(_, share, _)| share).sum();
    let mut by = [(0, 0.0, Vec3::ZERO); 4];
    if shares.is_empty() {
        by[0] = (mesh.node, 1.0, own);
    }
    for (slot, (node, share, at)) in by.iter_mut().zip(shares) {
        *slot = (node, share / total, at);
    }
    Bound { by }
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

/// The nodes of the arms: each hand, every node above it that carries that
/// hand alone, the shoulder at the top, and everything below the shoulder.
/// The fingers have nodes of their own beside the weapon's.
fn arm_nodes(ir: &ModelIr) -> Vec<usize> {
    let hands: Vec<usize> = crate::weapons::hand_nodes(ir, None)
        .into_iter()
        .flatten()
        .map(|(node, _)| node)
        .collect();
    let mut arms = Vec::new();
    for &hand in &hands {
        let mut shoulder = hand;
        while let Some(parent) = ir.nodes[shoulder].parent {
            let below = subtree(ir, parent);
            if hands.iter().filter(|other| below.contains(other)).count() > 1 {
                break;
            }
            shoulder = parent;
        }
        arms.extend(subtree(ir, shoulder));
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
                    || mesh
                        .skin
                        .as_ref()
                        .and_then(|skin| top_joint(skin, vertex))
                        .is_some_and(|joint| arms.contains(&joint))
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

    /// The points of its triangles in the rest pose, and what moves each.
    pub(crate) fn bound(&self) -> Vec<(Vec3, Bound)> {
        let rest: Vec<Matrix> = self.ir.nodes.iter().map(|node| node.world).collect();
        let mut out = Vec::new();
        for (mesh, triangles, _) in &self.parts {
            let at = self.positions(*mesh, &rest);
            let mut drawn = vec![false; at.len()];
            for &corner in triangles.as_flattened() {
                drawn[corner as usize] = true;
            }
            let mesh = &self.ir.meshes[*mesh];
            for vertex in (0..at.len()).filter(|&vertex| drawn[vertex]) {
                let own = Vec3::from_array(mesh.positions[vertex]);
                out.push((at[vertex], bind(mesh, own, &[(vertex, 1.0)])));
            }
        }
        out
    }

    /// More points of the rest pose, inside of the triangles and on their edges,
    /// and what moves each. With the corners (`bound`), the points of a triangle
    /// then lie at most `apart` metres from each other. A large flat plate has
    /// few corners.
    pub(crate) fn bound_inside(&self, apart: f32) -> Vec<(Vec3, Bound)> {
        /// A side of a triangle is cut into this many parts at the most.
        const MOST_PARTS: f32 = 16.0;
        let rest: Vec<Matrix> = self.ir.nodes.iter().map(|node| node.world).collect();
        let mut out = Vec::new();
        for (mesh, triangles, _) in &self.parts {
            let at = self.positions(*mesh, &rest);
            let mesh = &self.ir.meshes[*mesh];
            for corners in triangles {
                let corners = corners.map(|corner| corner as usize);
                let [a, b, c] = corners.map(|corner| at[corner]);
                let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
                let parts = (longest / apart).ceil().clamp(1.0, MOST_PARTS) as usize;
                for first in 0..parts {
                    for second in 0..=(parts - first).min(parts - 1) {
                        let third = parts - first - second;
                        if third == parts {
                            continue;
                        }
                        let shares = [first, second, third].map(|n| n as f32 / parts as f32);
                        let between = |of: [Vec3; 3]| {
                            of[0] * shares[0] + of[1] * shares[1] + of[2] * shares[2]
                        };
                        let own = corners.map(|corner| Vec3::from_array(mesh.positions[corner]));
                        let near = [0, 1, 2].map(|n| (corners[n], shares[n]));
                        out.push((between([a, b, c]), bind(mesh, between(own), &near)));
                    }
                }
            }
        }
        out
    }

    /// The surface with the nodes at `worlds`.
    pub(crate) fn surface(&self, worlds: &[Matrix]) -> Surface {
        self.surface_with(worlds, |_, _| ())
    }

    /// The surface with the nodes at `worlds`. `change` gets the number of each
    /// mesh and the places of its points in the model's space, and may move them.
    pub(crate) fn surface_with(
        &self,
        worlds: &[Matrix],
        change: impl Fn(usize, &mut [Vec3]),
    ) -> Surface {
        let (mut triangles, mut outside) = (Vec::new(), Vec::new());
        for (mesh, ids, flips) in &self.parts {
            let mut at = self.positions(*mesh, worlds);
            change(*mesh, &mut at);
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

    /// Its triangles.
    pub(crate) fn triangles(&self) -> &[[Vec3; 3]] {
        &self.triangles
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

/// A surface with its triangles sorted into the cells of a grid. A question about
/// one point then tries a few triangles and not all of them.
#[cfg(feature = "probes")]
pub(crate) struct Gridded {
    surface: Surface,
    cells: bevy::platform::collections::HashMap<[i32; 3], Vec<u32>>,
}

#[cfg(feature = "probes")]
impl Gridded {
    /// The side of a cell, the way from one place to the next at which a line
    /// looks into its cell, and how far a line goes, in metres.
    const CELL: f32 = 0.025;
    const STEP: f32 = 0.0125;
    const FAR: f32 = 0.30;

    fn cell(point: Vec3) -> [i32; 3] {
        (point / Self::CELL).floor().to_array().map(|x| x as i32)
    }

    pub(crate) fn new(surface: Surface) -> Self {
        let mut cells = bevy::platform::collections::HashMap::<_, Vec<u32>>::default();
        for (number, corners) in surface.triangles.iter().enumerate() {
            let [a, b, c] = *corners;
            // A line that crosses the triangle looks into a cell at most half a
            // step beside the crossing.
            let low = Self::cell(a.min(b).min(c) - Self::STEP / 2.0);
            let high = Self::cell(a.max(b).max(c) + Self::STEP / 2.0);
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        cells.entry([x, y, z]).or_default().push(number as u32);
                    }
                }
            }
        }
        Self { surface, cells }
    }

    /// The nearest triangle that the line from `point` along `way` crosses, and
    /// whether that triangle faces along `way`.
    fn first(&self, point: Vec3, way: Vec3) -> Option<(f32, bool)> {
        let mut nearest: Option<(f32, bool)> = None;
        for step in 0..=(Self::FAR / Self::STEP) as usize {
            let far = step as f32 * Self::STEP;
            if nearest.is_some_and(|(at, _)| at < far - Self::STEP) {
                break;
            }
            let here = self.cells.get(&Self::cell(point + way * far));
            for &number in here.into_iter().flatten() {
                let number = number as usize;
                let crossed = crossing(point, way, &self.surface.triangles[number]);
                if let Some(at) = crossed.filter(|at| nearest.is_none_or(|(best, _)| *at < best)) {
                    nearest = Some((at, self.surface.outside[number].dot(way) > 0.0));
                }
            }
        }
        nearest
    }

    /// How far (metres) `point` lies inside the cloth along `way`, which goes
    /// out of the body. A point outside the cloth is 0.
    ///
    /// A line that meets the edge between two triangles can miss both of them, and
    /// then ends at a leg far behind the cloth. So two more lines that lean a little
    /// have to say that the point lies inside, and the shortest way out counts.
    pub(crate) fn depth_along(&self, point: Vec3, way: Vec3) -> f32 {
        /// How far the other lines lean, as a slope. This is 3 degrees.
        const LEAN: f32 = 0.05;
        let depth = |way: Vec3| {
            (self.first(point, way)).map_or(0.0, |(at, inside)| if inside { at } else { 0.0 })
        };
        let straight = depth(way);
        if straight == 0.0 {
            return 0.0;
        }
        let (side, up) = way.any_orthonormal_pair();
        [side, up]
            .map(|lean| depth((way + lean * LEAN).normalize()))
            .into_iter()
            .fold(straight, f32::min)
    }

    /// How far (metres) `point` stands off the cloth behind it, against `way`,
    /// which goes out of the body.
    pub(crate) fn gap_along(&self, point: Vec3, way: Vec3) -> Option<f32> {
        (self.first(point, -way)).and_then(|(at, inside)| (!inside).then_some(at))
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
