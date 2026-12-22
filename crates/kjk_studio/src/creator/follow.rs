//! Lets a model with less detail follow the full model.
//!
//! The slider bank knows only the points of the full model. The packer made
//! the smaller models by leaving points out, so each of their points is one
//! of the full model's. The bake and the window both use this file.

use std::collections::HashMap;

use asset_odyssey::model::ModelIr;
use bevy::math::{Quat, Vec3};

use super::shape::whole_name;

/// For each mesh of a smaller model, the mesh and the point of the full model
/// that each of its points was. A mesh that the full model does not have has
/// an empty list.
#[derive(Debug, Clone)]
pub(super) struct Follow {
    points: Vec<Vec<(u32, u32)>>,
    /// How many points are not points of the full model. They follow the
    /// nearest one.
    pub(super) lost: usize,
}

impl Follow {
    /// Finds the points of `lower` in `full`. Both are models as their files
    /// have them.
    pub(super) fn find(full: &ModelIr, lower: &ModelIr) -> Self {
        /// The side of the boxes that sort the points, in metres.
        const BOX: f32 = 0.002;
        /// A point of the full model: its mesh and its number there.
        type Boxes = HashMap<[i32; 3], Vec<(u32, u32)>>;
        let cell = |p: [f32; 3]| p.map(|x| (x / BOX).floor() as i32);
        let mut meshes: HashMap<String, Vec<usize>> = HashMap::new();
        for (at, mesh) in full.meshes.iter().enumerate() {
            let name = full.nodes[mesh.node].name.to_ascii_lowercase();
            meshes.entry(whole_name(&name).into()).or_default().push(at);
        }
        let mut boxes: HashMap<String, Boxes> = HashMap::new();
        let mut lost = 0;
        let mut points = Vec::with_capacity(lower.meshes.len());
        for base in &lower.meshes {
            let name = lower.nodes[base.node].name.to_ascii_lowercase();
            let name = whole_name(&name);
            let Some(sources) = meshes.get(name) else {
                points.push(Vec::new());
                continue;
            };
            let boxes = boxes.entry(name.into()).or_insert_with(|| {
                let mut boxes = Boxes::new();
                for &mesh in sources {
                    for (i, p) in full.meshes[mesh].positions.iter().enumerate() {
                        (boxes.entry(cell(*p)).or_default()).push((mesh as u32, i as u32));
                    }
                }
                boxes
            });
            let mut own = Vec::with_capacity(base.positions.len());
            for (i, p) in base.positions.iter().enumerate() {
                let place = Vec3::from_array(*p);
                let normal = (base.normals.get(i)).map_or(Vec3::Z, |n| Vec3::from_array(*n));
                let uv = base.uv1.get(i);
                // The texture's place and the normal tell apart the points of
                // a seam, which lie at one place.
                let far = |&(mesh, at): &(u32, u32)| {
                    let mesh = &full.meshes[mesh as usize];
                    let at = at as usize;
                    let place = place.distance(Vec3::from_array(mesh.positions[at]));
                    let turn = (mesh.normals.get(at))
                        .map_or(0.0, |n| normal.distance(Vec3::from_array(*n)));
                    let slide = uv
                        .zip(mesh.uv1.get(at))
                        .map_or(0.0, |(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]));
                    place + (turn + slide) * 1e-3
                };
                let home = cell(*p);
                let near = (-1..=1)
                    .flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| [x, y, z])))
                    .filter_map(|d| boxes.get(&[home[0] + d[0], home[1] + d[1], home[2] + d[2]]))
                    .flatten()
                    .min_by(|a, b| far(a).total_cmp(&far(b)));
                let found = near.or_else(|| {
                    (boxes.values().flatten()).min_by(|a, b| far(a).total_cmp(&far(b)))
                });
                // The full model's mesh has points, or it would not be in the
                // list.
                let Some(&(mesh, source)) = found else {
                    continue;
                };
                let from = full.meshes[mesh as usize].positions[source as usize];
                if Vec3::from_array(from).distance(place) > 1e-4 {
                    lost += 1;
                }
                own.push((mesh, source));
            }
            points.push(own);
        }
        Self { points, lost }
    }

    /// Moves the points of `now`, a copy of the smaller model `base`, as the
    /// points of the full model moved from `old` to `new`. `moved` names the
    /// meshes of the full model that changed, or none for all of them.
    /// Returns the meshes of `now` that changed.
    pub(super) fn apply(
        &self,
        (old, new): (&ModelIr, &ModelIr),
        base: &ModelIr,
        now: &mut ModelIr,
        moved: Option<&[usize]>,
    ) -> Vec<usize> {
        let mut out = Vec::new();
        for (at, own) in self.points.iter().enumerate() {
            let uses = |moved: &[usize]| own.iter().any(|(m, _)| moved.contains(&(*m as usize)));
            let base = &base.meshes[at];
            if own.len() != base.positions.len() || own.is_empty() || !moved.is_none_or(uses) {
                continue;
            }
            let now = &mut now.meshes[at];
            for (i, &(mesh, source)) in own.iter().enumerate() {
                let (mesh, source) = (mesh as usize, source as usize);
                let (old, new) = (&old.meshes[mesh], &new.meshes[mesh]);
                let move_ = Vec3::from_array(new.positions[source])
                    - Vec3::from_array(old.positions[source]);
                now.positions[i] = (Vec3::from_array(base.positions[i]) + move_).to_array();
                let (Some(a), Some(b), Some(own), Some(out)) = (
                    old.normals.get(source),
                    new.normals.get(source),
                    base.normals.get(i),
                    now.normals.get_mut(i),
                ) else {
                    continue;
                };
                *out = if a == b {
                    *own
                } else {
                    let turn = Quat::from_rotation_arc(
                        Vec3::from_array(*a).normalize_or(Vec3::Z),
                        Vec3::from_array(*b).normalize_or(Vec3::Z),
                    );
                    (turn * Vec3::from_array(*own)).to_array()
                };
            }
            out.push(at);
        }
        out
    }
}
