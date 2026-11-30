//! A body model's rest pose and its ragdoll's fit, as the game reads them.

use asset_odyssey::model::{Matrix, ModelIr};
use glam::{Mat4, Quat, Vec3};
use ragdoll::{Frame, Template};

/// Each node's parent, rest translation and rest rotation.
pub type Rest = [(Option<usize>, Vec3, Quat)];

/// `ir`'s rest pose.
pub fn rest_of(ir: &ModelIr) -> Vec<(Option<usize>, Vec3, Quat)> {
    ir.nodes
        .iter()
        .map(|n| {
            let [x, y, z, w] = n.rotation;
            (
                n.parent,
                Vec3::from_array(n.translation),
                Quat::from_xyzw(x, y, z, w),
            )
        })
        .collect()
}

/// A model's matrix, stored by rows, as glam's.
pub fn to_mat4(m: &Matrix) -> Mat4 {
    Mat4::from_cols_array_2d(&[
        [m[0][0], m[1][0], m[2][0], m[3][0]],
        [m[0][1], m[1][1], m[2][1], m[3][1]],
        [m[0][2], m[1][2], m[2][2], m[3][2]],
        [m[0][3], m[1][3], m[2][3], m[3][3]],
    ])
}

/// The ragdoll `fit` makes of body model `ir` (rest pose `rest`), or why
/// it has none.
pub fn fitted(
    ir: &ModelIr,
    rest: &Rest,
    fit: impl FnOnce(&ragdoll::Skeleton) -> Result<Template, String>,
) -> Result<Template, String> {
    let (nodes, mesh) = skeleton(ir, rest);
    // The pose is worked out parents first.
    if nodes
        .iter()
        .enumerate()
        .any(|(i, n)| n.parent.is_some_and(|p| p >= i))
    {
        return Err("a node comes before its parent".into());
    }
    fit(&ragdoll::Skeleton {
        nodes: &nodes,
        skin: &mesh,
    })
}

/// A body model's skeleton in its rest pose, and its mesh, each vertex
/// with the node that moves it most (a skin's) or carries it (a rigid
/// mesh's).
pub fn skeleton(ir: &ModelIr, rest: &Rest) -> (Vec<ragdoll::Node>, Vec<ragdoll::Vertex>) {
    let mut placed: Vec<Frame> = Vec::with_capacity(rest.len());
    for &(parent, translation, rotation) in rest {
        let above = parent
            .and_then(|p| placed.get(p).copied())
            .unwrap_or(Frame::IDENTITY);
        placed.push(above.then(Frame::new(translation, rotation)));
    }
    let nodes = ir
        .nodes
        .iter()
        .zip(&placed)
        .map(|(node, &rest)| ragdoll::Node {
            name: node.name.clone(),
            parent: node.parent,
            rest,
        })
        .collect();
    let mut mesh = Vec::new();
    for part in &ir.meshes {
        let Some(&place) = placed.get(part.node) else {
            continue;
        };
        let at = |position: &[f32; 3]| place.point(Vec3::from_array(*position));
        match &part.skin {
            Some(bones) => {
                for ((position, joints), weights) in part
                    .positions
                    .iter()
                    .zip(&bones.vertex_joints)
                    .zip(&bones.vertex_weights)
                {
                    let bone = |slot: usize| {
                        bones
                            .joints
                            .get(usize::from(joints[slot]))
                            .map(|&node| (node, weights[slot]))
                    };
                    let most = (0..4).max_by(|&a, &b| weights[a].total_cmp(&weights[b]));
                    if let Some((node, _)) = most.and_then(bone) {
                        let unmoved = (node, 0.0);
                        mesh.push(ragdoll::Vertex {
                            at: at(position),
                            node,
                            bones: [0, 1, 2, 3].map(|slot| bone(slot).unwrap_or(unmoved)),
                        });
                    }
                }
            }
            None => mesh.extend(
                part.positions
                    .iter()
                    .map(|p| ragdoll::Vertex::rigid(at(p), part.node)),
            ),
        }
    }
    (nodes, mesh)
}
