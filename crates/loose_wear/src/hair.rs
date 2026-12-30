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
//!   carried by the upper chest. A new head has its braids and the strands
//!   that hang free in a mesh of their own (`FREE_NODE`), and the rest of
//!   its hair is not a lock. A vertex is as free as the share of its weight
//!   that bones outside the head carry, and it hangs from the head. In a
//!   new head's hair the neck bone (`FREE_BONE`) alone carries that share.
//!   What the lower neck carries lies on the skin of the nape and bends
//!   with it (`Skinned::held`).
//!
//! The strands are made on the body's skeleton, with the head model's root
//! hung at the body's `headhook` and the head's nodes under it.

use std::sync::Arc;

use asset_odyssey::model::{MeshIr, ModelIr};
use glam::Vec3;
use loose::{Body, Frame, Hair, Lock, Relief, Skeleton, Tresses};
use tracing::{info, warn};

/// A dangly vertex's constraint at which it cannot stray, as the sway
/// reads it (`dangly`).
const CONSTRAINT_FULL: f32 = 255.0;

/// A skinned mesh of a head model is a lock when its node's name holds
/// this.
const HAIR_NODE: &str = "hair";

/// The nodes of the new heads start with this. Most of their hair (`hd_hair`)
/// lies on the head, and the skin carries it.
const NEW_HEAD: &str = "hd_";

/// The mesh of a new head's braids and of the strands that hang free. They
/// are separate cards, and the cards nearer to each other than `BUNDLE`
/// (metres) move as one strand.
const FREE_NODE: &str = "hd_tress";
/// The bone whose share says how free a vertex of such a mesh is.
const FREE_BONE: &str = "neck_g";
/// The meshes of a new head's skin start with this.
const FACE_NODE: &str = "hd_face";
const BUNDLE: f32 = 0.008;

/// How one lock is drawn.
#[derive(Debug, Clone)]
pub enum Drawn {
    /// A danglymesh, by its number of vertices.
    Dangly(usize),
    /// A skinned mesh. The strands carry its free vertices as bones do.
    Skinned(Skinned),
}

/// A skinned mesh that is a lock.
#[derive(Debug, Clone)]
pub struct Skinned {
    /// Its number of vertices.
    pub count: usize,
    /// The way from the mesh's space to the lock's node at rest.
    pub bind: glam::Mat4,
    /// Each vertex at rest in the mesh's space. Its own bones may rest
    /// elsewhere than where the mesh was bound to them.
    pub rest: Vec<[f32; 3]>,
    /// For each vertex of a new head's hair, two of the mesh's own joints
    /// with the shares that hold it where the strands do not carry it: the
    /// head, and the lower neck for hair that lies on the nape. Empty for
    /// other hair, which the head alone holds.
    pub held: Vec<[(u16, f32); 2]>,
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
                bundle: 0.0,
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

/// Whether a skinned mesh on the node `name` is hair that the solver moves.
fn swings(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    match name.starts_with(NEW_HEAD) {
        true => name.starts_with(FREE_NODE),
        false => name.contains(HAIR_NODE),
    }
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
    if !swings(&ir.nodes[mesh.node].name)
        || skin.vertex_joints.len() != count
        || skin.vertex_weights.len() != count
    {
        return None;
    }
    let bundled = (ir.nodes[mesh.node].name.to_ascii_lowercase()).starts_with(FREE_NODE);
    let frees = |node: usize| match bundled {
        true => ir.nodes[node].name.eq_ignore_ascii_case(FREE_BONE),
        false => !under(ir, node, head),
    };
    let freedom: Vec<f32> = (skin.vertex_joints.iter().zip(&skin.vertex_weights))
        .map(|(joints, weights)| {
            (joints.iter().zip(weights))
                .filter(|&(&joint, &weight)| {
                    weight > 0.0
                        && skin
                            .joints
                            .get(usize::from(joint))
                            .is_some_and(|&node| frees(node))
                })
                .map(|(_, &weight)| weight)
                .sum::<f32>()
                .clamp(0.0, 1.0)
        })
        .collect();
    if !freedom.iter().any(|&free| free > 0.0) {
        return None;
    }
    let held = match bundled {
        true => (skin.vertex_joints.iter().zip(&skin.vertex_weights))
            .map(|(joints, weights)| {
                let mut own = [(0, 0.0); 2];
                let mut slots = own.iter_mut();
                for (&joint, &weight) in joints.iter().zip(weights) {
                    let node = skin.joints.get(usize::from(joint));
                    if weight > 0.0
                        && node.is_some_and(|&node| !frees(node))
                        && let Some(slot) = slots.next()
                    {
                        *slot = (joint, weight);
                    }
                }
                own
            })
            .collect(),
        false => Vec::new(),
    };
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
    let from_head = to_head.inverse();
    let rest = (positions.iter())
        .map(|&at| from_head.transform_point3(at).to_array())
        .collect();
    let lock = Lock {
        node: first + head,
        positions,
        normals,
        triangles: mesh.indices.as_chunks::<3>().0.to_vec(),
        freedom,
        solid: true,
        bundle: match bundled {
            true => BUNDLE,
            false => 0.0,
        },
    };
    let worn = Worn {
        mesh_node: first + mesh.node,
        node: first + head,
        drawn: Drawn::Skinned(Skinned {
            count,
            bind: to_head,
            rest,
            held,
        }),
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
        (ir.meshes.iter()).any(|mesh| mesh.skin.is_some() && swings(&ir.nodes[mesh.node].name))
    };
    dangles(ir) || head.is_some_and(|head| dangles(head) || hair(head))
}

/// Every triangle of `ir`'s drawn meshes at rest in the space that `to` leads
/// to from the model's, without those of which a corner is carried mostly by
/// a node that `left_out` names.
fn drawn_at_rest(ir: &ModelIr, to: glam::Mat4, left_out: impl Fn(usize) -> bool) -> Vec<[Vec3; 3]> {
    let mut found = Vec::new();
    for mesh in ir.meshes.iter().filter(|mesh| !mesh.referenced) {
        let own = to * crate::skin::to_mat4(&ir.nodes[mesh.node].world);
        let places: Vec<Option<Vec3>> = match &mesh.skin {
            None => (mesh.positions.iter())
                .map(|&p| (!left_out(mesh.node)).then(|| own.transform_point3(Vec3::from_array(p))))
                .collect(),
            Some(skin) => {
                let binds: Vec<glam::Mat4> = (skin.joints.iter().zip(&skin.inverse_binds))
                    .map(|(&node, bind)| {
                        to * crate::skin::to_mat4(&ir.nodes[node].world)
                            * crate::skin::to_mat4(bind)
                    })
                    .collect();
                (mesh.positions.iter())
                    .zip(skin.vertex_joints.iter().zip(&skin.vertex_weights))
                    .map(|(&p, (joints, weights))| {
                        let mut placed = glam::Mat4::ZERO;
                        let (mut sum, mut out) = (0.0f32, 0.0f32);
                        for (&joint, &weight) in joints.iter().zip(weights) {
                            let joint = usize::from(joint);
                            let Some(&bind) = binds.get(joint).filter(|_| weight > 0.0) else {
                                continue;
                            };
                            placed += bind * weight;
                            sum += weight;
                            if left_out(skin.joints[joint]) {
                                out += weight;
                            }
                        }
                        (sum > 0.0 && out < 0.5 * sum)
                            .then(|| (placed * (1.0 / sum)).transform_point3(Vec3::from_array(p)))
                    })
                    .collect()
            }
        };
        let corner = |v: u32| places.get(v as usize).copied().flatten();
        found.extend(
            (mesh.indices.as_chunks::<3>().0.iter())
                .filter_map(|&[a, b, c]| Some([corner(a)?, corner(b)?, corner(c)?])),
        );
    }
    found
}

/// The parts of a body that hang from the trunk and never lie behind the
/// hair: the arms, whose first bones these are, and the legs.
const LIMBS: [&str; 4] = ["lbicep_g", "rbicep_g", "lthigh_g", "rthigh_g"];
/// The node that carries the upper back and the shoulders.
const CHEST: &str = "torsoUpr_g";
/// How far the relief of the trunk reaches below the hair's lowest point and
/// above the place where the head hangs (metres).
const BELOW: f32 = 0.12;
const ABOVE: f32 = 0.06;
/// The upper arms, whose first joints are the shoulders, and the forearms. When
/// an arm swings back, its collarbone carries the shoulder with its guard
/// about 2 cm backwards, and a ponytail that lay on the back sank into it.
const ARMS: [(&str, &str); 2] = [("lbicep_g", "lforearm_g"), ("rbicep_g", "rforearm_g")];
/// How far the relief of a shoulder reaches from the shoulder's joint toward
/// the neck and away from it (metres). Its axis runs from side to side, so
/// that it covers the top and the back of the shoulder. An arm swings about
/// the same axis.
const TO_NECK: f32 = 0.13;
const FROM_NECK: f32 = 0.08;

/// The outside of the head, of the trunk and of the shoulders of a body in its
/// clothes, for the free hair of a new head (`loose::Relief`). `hook` is where
/// the head hangs and `first` the number of the head model's first node.
fn reliefs(
    (ir, head): (&ModelIr, &ModelIr),
    (hook, head_node, first): (usize, usize, usize),
    locks: &[(Lock, Worn)],
) -> Vec<Relief> {
    let on = |ir: &ModelIr, node: usize, at: Frame| {
        // `at`, a space of the model, in the node's space.
        let node = crate::skin::to_mat4(&ir.nodes[node].world).inverse();
        let (_, turn, _) = node.to_scale_rotation_translation();
        Frame::new(node.transform_point3(at.translation), turn * at.rotation)
    };
    let upright = |at: Vec3| Frame::new(at, glam::Quat::IDENTITY);
    let mut found = Vec::new();
    // The head turns about the neck, so its axis runs up through the ears.
    let skin = |mesh: &MeshIr| {
        let name = head.nodes[mesh.node].name.to_ascii_lowercase();
        name.starts_with(FACE_NODE)
    };
    let mut face = head.clone();
    face.meshes.retain(skin);
    let world = crate::skin::to_mat4(&head.nodes[head_node].world);
    let centre = world.w_axis.truncate().with_x(0.0);
    let triangles = drawn_at_rest(&face, glam::Mat4::IDENTITY, |_| false);
    let (low, high) = (triangles.iter().flatten())
        .fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.z), h.max(p.z)));
    if low < high {
        let origin = centre.with_z(low);
        let place = on(head, head_node, upright(origin));
        let own = triangles.iter().map(|t| t.map(|p| p - origin));
        found.extend(Relief::new(first + head_node, place, high - low, own));
    }
    let Some(chest) = ir.node_index(CHEST) else {
        return found;
    };
    let hang = crate::skin::to_mat4(&ir.nodes[hook].world);
    let lowest = (locks.iter())
        .filter(|(lock, _)| lock.bundle > 0.0)
        .flat_map(|(lock, _)| &lock.positions)
        .map(|&p| hang.transform_point3(world.transform_point3(p)).z)
        .fold(f32::MAX, f32::min);
    let above = hang.w_axis.z + ABOVE;
    let origin = hang.w_axis.truncate().with_x(0.0).with_z(lowest - BELOW);
    if lowest < above {
        let limbs = LIMBS.map(|name| ir.node_index(name));
        let on_limb = |mut node: usize| loop {
            if limbs.contains(&Some(node)) {
                return true;
            }
            match ir.nodes[node].parent {
                Some(parent) => node = parent,
                None => return false,
            }
        };
        let place = on(ir, chest, upright(origin));
        let own = (drawn_at_rest(ir, glam::Mat4::IDENTITY, on_limb).into_iter())
            .map(|t| t.map(|p| p - origin));
        found.extend(Relief::new(chest, place, above - origin.z, own));
    }
    for (upper, end) in ARMS {
        let (Some(upper), Some(end)) = (ir.node_index(upper), ir.node_index(end)) else {
            continue;
        };
        let Some(collar) = ir.nodes[upper].parent else {
            continue;
        };
        let past = |mut node: usize| loop {
            if node == end {
                return true;
            }
            match ir.nodes[node].parent {
                Some(parent) => node = parent,
                None => return false,
            }
        };
        let joint = |node: usize| {
            crate::skin::to_mat4(&ir.nodes[node].world)
                .w_axis
                .truncate()
        };
        let along = Vec3::X * joint(upper).x.signum();
        let space = Frame::new(
            joint(upper) - along * TO_NECK,
            glam::Quat::from_rotation_arc(Vec3::Z, along),
        );
        let own = (drawn_at_rest(ir, glam::Mat4::IDENTITY, past).into_iter())
            .map(|t| t.map(|p| space.inverse().point(p)));
        found.extend(Relief::new(
            collar,
            on(ir, collar, space),
            TO_NECK + FROM_NECK,
            own,
        ));
    }
    found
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
    let mut body = body.cloned();
    let mut settings = settings;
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
            if locks.iter().any(|(lock, _)| lock.bundle > 0.0) {
                settings.hair = true;
                let body = body.get_or_insert_default();
                for relief in reliefs((ir, head), (hook, head_node, root + 1), &locks) {
                    body.relieve(relief);
                }
            }
        }
    }
    if locks.is_empty() {
        return None;
    }
    let (locks, worn): (Vec<Lock>, Vec<Worn>) = locks.into_iter().unzip();
    let tresses = Tresses::new(&locks, &skeleton, body, Hair::default(), settings)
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
