//! The model that a body in clothes is measured on.
//!
//! The code that fits bodies (`body_fit`) takes the soles, the trunk, the arms
//! and the palms of a body from its skin. The drawn model of a body in clothes
//! has no skin where the clothes cover it. A leg in a boot would have no sole,
//! and the body would lie on its hips. So the body is measured without its
//! clothes, on its whole skin.
//!
//! Its shoes and boots stay on. They stand on the floor in the place of the
//! bare foot, and their soles are thicker.

use asset_odyssey::model::{MeshIr, ModelIr, NodeIr};
use character_gen::dressing::drop_unused;
use character_gen::person::BARE;

/// The node that has the skin of the new bodies.
const SKIN: &str = "mhr_body_clothed";

/// The nodes that move the feet. The toes hang on them.
const FEET: [&str; 2] = ["lfoot_g", "rfoot_g"];

/// The body in the clothes `worn` with its whole skin `skin` and only the parts
/// of the clothes that are on its feet. The nodes stay the same.
pub(crate) fn undressed(worn: &ModelIr, skin: &[MeshIr]) -> ModelIr {
    let ModelIr { nodes, meshes, .. } = worn;
    let host = worn.node_index(SKIN);
    let bare = |mesh: &MeshIr| {
        (nodes[mesh.node].name.get(..BARE.len()))
            .is_some_and(|start| start.eq_ignore_ascii_case(BARE))
    };
    // Every part of the skin counts as the skin that is drawn.
    let hang = |mesh: MeshIr| MeshIr {
        node: host.unwrap_or(mesh.node),
        ..mesh
    };
    let feet = on_feet(nodes);
    let shoes = (meshes.iter())
        .filter(|mesh| crate::remade::is_garment(&nodes[mesh.node].name))
        .filter_map(|mesh| shoe(mesh, &feet))
        .map(hang);
    let skin = (skin.iter().cloned()).map(|mesh| if bare(&mesh) { hang(mesh) } else { mesh });
    ModelIr {
        id: asset_odyssey::model::fresh_id(),
        name: worn.name.clone(),
        supermodel: worn.supermodel.clone(),
        nodes: nodes.clone(),
        meshes: skin.chain(shoes).collect(),
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: worn.animation_scale,
        affected_by_fog: worn.affected_by_fog,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    }
}

/// Whether each node is a foot or hangs on one.
fn on_feet(nodes: &[NodeIr]) -> Vec<bool> {
    let foot = |node: usize| {
        FEET.iter()
            .any(|foot| nodes[node].name.eq_ignore_ascii_case(foot))
    };
    (0..nodes.len())
        .map(|node| {
            std::iter::successors(Some(node), |&at| nodes[at].parent)
                .take(nodes.len())
                .any(foot)
        })
        .collect()
}

/// The triangles of `mesh` that the feet carry. None when there are none, as
/// in a coat.
fn shoe(mesh: &MeshIr, feet: &[bool]) -> Option<MeshIr> {
    let skin = mesh.skin.as_ref()?;
    let carried: Vec<bool> = (skin.vertex_joints.iter().zip(&skin.vertex_weights))
        .map(|(slots, weights)| {
            let by_feet: f32 = (slots.iter().zip(weights))
                .filter(|(slot, _)| {
                    (skin.joints.get(usize::from(**slot))).is_some_and(|&joint| feet[joint])
                })
                .map(|(_, weight)| weight)
                .sum();
            by_feet > 0.5 * weights.iter().sum::<f32>()
        })
        .collect();
    let (triangles, _) = mesh.indices.as_chunks::<3>();
    let indices: Vec<u32> = (triangles.iter())
        .filter(|corners| corners.iter().all(|&corner| carried[corner as usize]))
        .flatten()
        .copied()
        .collect();
    if indices.is_empty() {
        return None;
    }
    let mut shoe = MeshIr {
        indices,
        ..mesh.clone()
    };
    drop_unused(&mut shoe);
    Some(shoe)
}
