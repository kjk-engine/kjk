//! Hair, lekku and the other danglymeshes of a character as locks on the
//! strand solver (`loose::Tresses`).
//!
//! A lock is one of these meshes:
//! - Every danglymesh of a body model and of the head model hung on it. A
//!   vertex's constraint gives how free it is, as the game's own sway reads
//!   it: a constraint of 0 holds the vertex to its node, and one of `c`
//!   lets it stray `1 − c/255` of the mesh's displacement. A constraint
//!   below 0 lets it stray farther, and it is wholly free.
//! - A skinned mesh of the head model on a node named for hair, whose skin
//!   reaches below the head. Mission's lekku are one: the part on her
//!   skull rides the head, and the rest lies on her shoulders and back,
//!   carried by the upper chest. A vertex is as free as the share of its
//!   weight that bones outside the head carry, and it hangs from the head.
//!
//! The strands are made on the body's skeleton, with the head model's root
//! hung at the body's `headhook` and the head's nodes under it.

use std::sync::Arc;

use asset_odyssey::model::{MeshIr, ModelIr};
use glam::Vec3;
use loose::{Body, Frame, Hair, Lock, Skeleton, Tresses};
use tracing::{info, warn};

/// A dangly vertex's constraint at which it cannot stray, as the sway
/// reads it (`dangly`).
const CONSTRAINT_FULL: f32 = 255.0;

/// A skinned mesh of a head model is a lock when its node's name holds
/// this.
const HAIR_NODE: &str = "hair";

/// How one lock is drawn.
#[derive(Debug, Clone)]
pub enum Drawn {
    /// A danglymesh, by its number of vertices.
    Dangly(usize),
    /// A skinned mesh, by its number of vertices and its free vertices.
    Skinned(usize, Vec<u32>),
}

/// One lock: the node whose entity has its mesh, the node it is drawn in,
/// and how it is drawn. The nodes are the body's, then the head model's
/// root, then the head's nodes.
#[derive(Debug, Clone)]
pub struct Worn {
    pub mesh_node: usize,
    pub node: usize,
    pub drawn: Drawn,
}

/// A body's locks, made once for its body and head models.
pub struct Hairdo {
    pub tresses: Arc<Tresses>,
    pub locks: Vec<Worn>,
    /// The rest frames of the head model's root and nodes, in their
    /// parents', for a body drawn without them.
    pub head_rest: Vec<Frame>,
}

fn points(values: &[[f32; 3]]) -> Vec<Vec3> {
    values.iter().copied().map(Vec3::from_array).collect()
}

/// The danglymeshes of `ir` as locks, their nodes counted from `first`.
/// A head's are hair (`Lock::solid`), and a body's are flaps and hoods.
fn dangly_locks(ir: &ModelIr, first: usize, solid: bool) -> Vec<(Lock, Worn)> {
    (ir.meshes.iter())
        .filter(|mesh| !mesh.referenced && !mesh.skinned)
        .filter_map(|mesh| {
            let dangly = mesh.dangly.as_ref()?;
            let count = dangly.rest.len();
            let normals = match mesh.normals.len() == count {
                true => points(&mesh.normals),
                false => vec![Vec3::Z; count],
            };
            let lock = Lock {
                node: first + mesh.node,
                positions: points(&dangly.rest),
                normals,
                triangles: mesh.indices.as_chunks::<3>().0.to_vec(),
                freedom: (dangly.constraints.iter())
                    .map(|&c| match c == 0.0 {
                        true => 0.0,
                        false => (1.0 - c / CONSTRAINT_FULL).clamp(0.0, 1.0),
                    })
                    .collect(),
                solid,
            };
            let worn = Worn {
                mesh_node: first + mesh.node,
                node: first + mesh.node,
                drawn: Drawn::Dangly(count),
            };
            Some((lock, worn))
        })
        .collect()
}

/// Whether `node` of `ir` is `head` or under it.
fn under(ir: &ModelIr, mut node: usize, head: usize) -> bool {
    loop {
        if node == head {
            return true;
        }
        match ir.nodes[node].parent {
            Some(parent) => node = parent,
            None => return false,
        }
    }
}

/// `mesh` of head model `ir` as a lock drawn in its head node `head`, with
/// the nodes counted from `first`, when it is skinned, on a hair node, and
/// partly carried outside the head.
fn skinned_lock(ir: &ModelIr, mesh: &MeshIr, head: usize, first: usize) -> Option<(Lock, Worn)> {
    let skin = mesh.skin.as_ref()?;
    let count = mesh.positions.len();
    if !(ir.nodes[mesh.node].name.to_ascii_lowercase()).contains(HAIR_NODE)
        || skin.vertex_joints.len() != count
        || skin.vertex_weights.len() != count
    {
        return None;
    }
    let freedom: Vec<f32> = (skin.vertex_joints.iter().zip(&skin.vertex_weights))
        .map(|(joints, weights)| {
            (joints.iter().zip(weights))
                .filter(|&(&joint, &weight)| {
                    weight > 0.0
                        && skin
                            .joints
                            .get(usize::from(joint))
                            .is_some_and(|&node| !under(ir, node, head))
                })
                .map(|(_, &weight)| weight)
                .sum::<f32>()
                .clamp(0.0, 1.0)
        })
        .collect();
    let free: Vec<u32> = (0..count as u32)
        .filter(|&v| freedom[v as usize] > 0.0)
        .collect();
    if free.is_empty() {
        return None;
    }
    let head_inv = crate::skin::to_mat4(&ir.nodes[head].world).inverse();
    let to_head = head_inv * crate::skin::to_mat4(&ir.nodes[mesh.node].world);
    let joint_to_head: Vec<glam::Mat4> = (skin.joints.iter().zip(&skin.inverse_binds))
        .map(|(&node, inv_bind)| {
            head_inv * crate::skin::to_mat4(&ir.nodes[node].world) * crate::skin::to_mat4(inv_bind)
        })
        .collect();
    let vertex_matrix = |v: usize| {
        let mut blended = glam::Mat4::ZERO;
        let mut sum = 0.0f32;
        for (&joint, &weight) in skin.vertex_joints[v].iter().zip(&skin.vertex_weights[v]) {
            if weight <= 0.0 {
                continue;
            }
            if let Some(&mat) = joint_to_head.get(usize::from(joint)) {
                blended += mat * weight;
                sum += weight;
            }
        }
        if sum > 0.0 {
            blended * (1.0 / sum)
        } else {
            to_head
        }
    };
    let mut positions = Vec::with_capacity(count);
    let mut normals = Vec::with_capacity(count);
    for v in 0..count {
        let mat = vertex_matrix(v);
        positions.push(mat.transform_point3(Vec3::from_array(mesh.positions[v])));
        let normal = match mesh.normals.get(v) {
            Some(&n) if mesh.normals.len() == count => mat
                .transform_vector3(Vec3::from_array(n))
                .normalize_or(Vec3::Z),
            _ => Vec3::Z,
        };
        normals.push(normal);
    }
    let lock = Lock {
        node: first + head,
        positions,
        normals,
        triangles: mesh.indices.as_chunks::<3>().0.to_vec(),
        freedom,
        solid: true,
    };
    let worn = Worn {
        mesh_node: first + mesh.node,
        node: first + head,
        drawn: Drawn::Skinned(count, free),
    };
    Some((lock, worn))
}

/// Whether the solver moves the danglymeshes in this run.
/// `KJK_LOOSE_HAIR=off` leaves them all to the sway, so a recording can
/// show the robes and capes alone.
fn combed() -> bool {
    static WANTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WANTED.get_or_init(|| std::env::var("KJK_LOOSE_HAIR").as_deref() != Ok("off"))
}

/// Whether `ir`, or `head` hung on it, may have a lock the solver moves.
pub fn has_locks(ir: &ModelIr, head: Option<&ModelIr>) -> bool {
    if !combed() {
        return false;
    }
    let dangles = |ir: &ModelIr| (ir.meshes.iter()).any(|mesh| mesh.dangly.is_some());
    let hair = |ir: &ModelIr| {
        (ir.meshes.iter()).any(|mesh| {
            mesh.skin.is_some()
                && (ir.nodes[mesh.node].name.to_ascii_lowercase()).contains(HAIR_NODE)
        })
    };
    dangles(ir) || head.is_some_and(|head| dangles(head) || hair(head))
}

/// The locks of `ir` and of `head` hung at its `headhook`, on a body whose
/// skeleton rests as `skeleton` says and whose capsules are `body`. `None`
/// when no lock has a piece that swings.
pub fn hairdo(
    (ir, head): (&ModelIr, Option<&ModelIr>),
    skeleton: &Skeleton,
    body: Option<&Body>,
    settings: loose::Settings,
) -> Option<Hairdo> {
    if !combed() {
        return None;
    }
    let mut skeleton = skeleton.clone();
    let mut locks = dangly_locks(ir, 0, false);
    let mut head_rest = Vec::new();
    let hook = ir.node_index(asset_odyssey::hooks::HEAD_HOOK);
    if let (Some(head), Some(hook)) = (head, hook) {
        let root = skeleton.parents.len();
        skeleton.parents.push(Some(hook));
        skeleton.rest.push(Frame::IDENTITY);
        head_rest.push(Frame::IDENTITY);
        for (parent, translation, rotation) in crate::skin::rest_of(head) {
            skeleton
                .parents
                .push(Some(parent.map_or(root, |parent| root + 1 + parent)));
            skeleton.rest.push(Frame::new(translation, rotation));
            head_rest.push(Frame::new(translation, rotation));
        }
        locks.extend(dangly_locks(head, root + 1, true));
        if let Some(head_node) = head.node_index(asset_odyssey::hooks::HEAD) {
            locks.extend(
                (head.meshes.iter())
                    .filter_map(|mesh| skinned_lock(head, mesh, head_node, root + 1)),
            );
        }
    }
    if locks.is_empty() {
        return None;
    }
    let (locks, worn): (Vec<Lock>, Vec<Worn>) = locks.into_iter().unzip();
    let tresses = Tresses::new(&locks, &skeleton, body.cloned(), Hair::default(), settings)
        .inspect_err(|why| warn!("{}: no strands for its hair: {why}", ir.name))
        .ok()??;
    info!(
        "{}{}: {} strands of hair, {} points, on {} meshes",
        ir.name,
        head.map_or(String::new(), |head| format!(" with {}", head.name)),
        tresses.strands(),
        tresses.points(),
        locks.len()
    );
    Some(Hairdo {
        tresses: Arc::new(tresses),
        locks: worn,
        head_rest,
    })
}
