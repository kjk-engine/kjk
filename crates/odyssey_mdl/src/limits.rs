//! What a `.glb` model may hold at most.
//!
//! A mod is a file from another person, so a model can be damaged or made to
//! do harm. [`check`] reads the tables of the document before any mesh is
//! built. It refuses a model that names parts it does not have, whose nodes
//! form a circle, or that would need far more memory than its file's size
//! suggests. A model that passes can still be refused later, but only with a
//! message.

use crate::glb::{GlbDocument, GltfNode};

/// The most nodes one model may have.
pub const MAX_NODES: usize = 8_192;
/// The most accessors, buffer views, and channels and samplers of one
/// animation.
pub const MAX_ACCESSORS: usize = 262_144;
/// The most numbers in one value of an accessor. A matrix has 16.
pub const MAX_LANES: usize = 16;
/// The most joints of all skins together.
pub const MAX_JOINTS: usize = 262_144;
/// The most levels of child nodes. The functions that walk a model's tree
/// call themselves once for each level.
pub const MAX_DEPTH: usize = 128;
/// The most vertices of all meshes together. A mesh that several nodes use
/// counts once for each node.
pub const MAX_VERTICES: usize = 1_000_000;
/// The most vertex numbers in the triangle lists of all meshes together.
pub const MAX_INDICES: usize = 6_000_000;
/// The most parts of all meshes together. A mesh has a part for each of its
/// materials, and a mesh that several nodes use counts once for each node.
pub const MAX_PARTS: usize = 65_536;
/// The most animation keys of all animations together.
pub const MAX_KEYS: usize = 2_000_000;
/// The most bone places of all skinned meshes together. Each skinned mesh
/// has one for each node of the model. A mesh that kjk splits because it has
/// too many bones counts once for each part.
pub const MAX_BONE_PLACES: usize = 2_000_000;
/// The largest distance of a vertex from the model's origin, in metres.
pub const MAX_DISTANCE: f32 = 10_000.0;

/// The name of the node `at` for a message.
pub fn node_label(node: &GltfNode, at: usize) -> String {
    node.name
        .as_ref()
        .map_or_else(|| format!("number {at}"), |name| format!("{name:?}"))
}

/// How much a model has of the things that take memory when kjk converts it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub nodes: usize,
    pub vertices: usize,
    pub indices: usize,
    pub keys: usize,
    pub joints: usize,
    /// The nodes that draw a mesh with a skin.
    pub skinned: usize,
}

/// Checks the tables of `glb` against the limits of this module, and counts
/// what the model has. The error says what is wrong and where.
pub fn check(glb: &GlbDocument) -> Result<Size, String> {
    let nodes = &glb.root.nodes;
    at_most("nodes", nodes.len(), MAX_NODES)?;
    let parents = checked_parents(nodes)?;
    check_depth(&parents, |at| node_label(&nodes[at], at))?;
    for scene in &glb.root.scenes {
        if let Some(root) = scene.nodes.iter().find(|&&root| root >= nodes.len()) {
            return Err(format!(
                "a scene names node {root}, but the file has {} nodes",
                nodes.len()
            ));
        }
    }

    let mut joints = 0usize;
    for (at, skin) in glb.root.skins.iter().enumerate() {
        let matrices = match skin.inverse_bind_matrices {
            Some(list) => glb.accessor(list)?.count,
            None => 0,
        };
        if matrices > MAX_NODES {
            return Err(format!(
                "skin {at} has {matrices} matrices for its {} joints",
                skin.joints.len()
            ));
        }
        joints = joints.saturating_add(skin.joints.len().max(matrices));
        at_most("joints in its skins", joints, MAX_JOINTS)?;
    }

    let (mut vertices, mut indices, mut parts) = (0usize, 0usize, 0usize);
    let mut skinned = 0usize;
    for (at, node) in nodes.iter().enumerate() {
        let Some(mesh_at) = node.mesh else { continue };
        let mesh = glb.root.meshes.get(mesh_at).ok_or_else(|| {
            format!(
                "node {} names mesh {mesh_at}, but the file has {} meshes",
                node_label(node, at),
                glb.root.meshes.len()
            )
        })?;
        if let Some(skin) = node.skin
            && skin >= glb.root.skins.len()
        {
            return Err(format!(
                "node {} names skin {skin}, but the file has {} skins",
                node_label(node, at),
                glb.root.skins.len()
            ));
        }
        skinned += usize::from(node.skin.is_some());
        parts = parts.saturating_add(mesh.primitives.len());
        at_most("parts of meshes", parts, MAX_PARTS)?;
        for part in &mesh.primitives {
            if let Some(&positions) = part.attributes.get("POSITION") {
                vertices = vertices.saturating_add(glb.accessor(positions)?.count);
            }
            if let Some(list) = part.indices {
                indices = indices.saturating_add(glb.accessor(list)?.count);
            }
            at_most("vertices", vertices, MAX_VERTICES)?;
            at_most("vertex numbers in its triangles", indices, MAX_INDICES)?;
        }
    }

    let mut keys = 0usize;
    for animation in &glb.root.animations {
        for channel in &animation.channels {
            if let Some(sampler) = animation.samplers.get(channel.sampler) {
                keys = keys.saturating_add(glb.accessor(sampler.input)?.count);
                keys = keys.saturating_add(glb.accessor(sampler.output)?.count);
                at_most("animation keys", keys, MAX_KEYS)?;
            }
        }
    }
    Ok(Size {
        nodes: nodes.len(),
        vertices,
        indices,
        keys,
        joints,
        skinned,
    })
}

/// Refuses `count` of the things `what` when it is over `most`.
pub fn at_most(what: &str, count: usize, most: usize) -> Result<(), String> {
    if count <= most {
        return Ok(());
    }
    Err(format!(
        "the model has {count} {what}. kjk reads at most {most}"
    ))
}

/// The parent of each node. Refuses a child that does not exist and a node
/// with two parents.
fn checked_parents(nodes: &[GltfNode]) -> Result<Vec<Option<usize>>, String> {
    let mut parents = vec![None; nodes.len()];
    for (at, node) in nodes.iter().enumerate() {
        for &child in &node.children {
            let slot = parents.get_mut(child).ok_or_else(|| {
                format!(
                    "node {} names child {child}, but the file has {} nodes",
                    node_label(node, at),
                    nodes.len()
                )
            })?;
            if slot.replace(at).is_some() {
                return Err(format!(
                    "node {} is the child of two nodes",
                    node_label(&nodes[child], child)
                ));
            }
        }
    }
    Ok(parents)
}

/// Refuses a tree with a circle or with more than [`MAX_DEPTH`] levels.
/// `parents` has the parent of each node, and `label` names a node for the
/// message.
pub fn check_depth(
    parents: &[Option<usize>],
    label: impl Fn(usize) -> String,
) -> Result<(), String> {
    for at in 0..parents.len() {
        let above = std::iter::successors(parents[at], |&up| parents.get(up).copied().flatten());
        if above.take(MAX_DEPTH + 1).count() > MAX_DEPTH {
            return Err(format!(
                "node {} has more than {MAX_DEPTH} nodes above it, or its parents form a circle",
                label(at)
            ));
        }
    }
    Ok(())
}
