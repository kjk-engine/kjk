//! Hair, lekku and the other danglymeshes of a character, moved by the
//! strand solver (`loose::Tresses`) in play.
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
//!
//! A body's locks step with its other solvers in `solve`. This system runs
//! after Bevy propagates the transforms and draws each lock. A danglymesh
//! gets its vertices in its node's space in its own sway slots, as the sway
//! writes them (`dangly`), and the sway leaves it alone meanwhile. A skinned
//! lock is replaced by a copy that gives each free vertex two slots, for
//! its place in the world now and in the frame before and for its normal,
//! as a robe's sheet does (`drape`). The shader skins its held vertices. A
//! body whose locks are no longer stepped gets its meshes back.

use std::collections::HashMap;
use std::sync::Arc;

use asset_odyssey::model::{MeshIr, ModelIr};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::VertexAttributeValues;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::prelude::*;
use loose::{Body, Frame, Hair, Lock, Skeleton, Tresses};

use super::Solving;
use crate::dangly::{Dangly, NO_SLOT, SLOT, SwaySlots};

/// A dangly vertex's constraint at which it cannot stray, as the sway
/// reads it (`dangly`).
const CONSTRAINT_FULL: f32 = 255.0;

/// A skinned mesh of a head model is a lock when its node's name holds
/// this.
const HAIR_NODE: &str = "hair";

/// How one lock is drawn.
#[derive(Debug, Clone)]
pub(crate) enum Drawn {
    /// A danglymesh, by its number of vertices.
    Dangly(usize),
    /// A skinned mesh, by its number of vertices and its free vertices.
    Skinned(usize, Vec<u32>),
}

/// One lock: the node whose entity has its mesh, the node it is drawn in,
/// and how it is drawn. The nodes are the body's, then the head model's
/// root, then the head's nodes.
#[derive(Debug, Clone)]
pub(crate) struct Worn {
    pub(crate) mesh_node: usize,
    pub(crate) node: usize,
    pub(crate) drawn: Drawn,
}

/// A body's locks, made once for its body and head models.
pub(crate) struct Hairdo {
    pub(crate) tresses: Arc<Tresses>,
    pub(crate) locks: Vec<Worn>,
    /// The rest frames of the head model's root and nodes, in their
    /// parents', for a body drawn without them.
    pub(crate) head_rest: Vec<Frame>,
}

fn points(values: &[[f32; 3]]) -> Vec<Vec3> {
    values.iter().copied().map(Vec3::from_array).collect()
}

/// The danglymeshes of `ir` as locks, their nodes counted from `first`.
fn dangly_locks(ir: &ModelIr, first: usize) -> Vec<(Lock, Worn)> {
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
    let to_head = crate::scene::to_mat4(&ir.nodes[head].world).inverse()
        * crate::scene::to_mat4(&ir.nodes[mesh.node].world);
    let normals = match mesh.normals.len() == count {
        true => (mesh.normals.iter())
            .map(|&n| {
                to_head
                    .transform_vector3(Vec3::from_array(n))
                    .normalize_or(Vec3::Z)
            })
            .collect(),
        false => vec![Vec3::Z; count],
    };
    let lock = Lock {
        node: first + head,
        positions: (mesh.positions.iter())
            .map(|&p| to_head.transform_point3(Vec3::from_array(p)))
            .collect(),
        normals,
        triangles: mesh.indices.as_chunks::<3>().0.to_vec(),
        freedom,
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
pub(crate) fn has_locks(ir: &ModelIr, head: Option<&ModelIr>) -> bool {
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
pub(crate) fn hairdo(
    (ir, head): (&ModelIr, Option<&ModelIr>),
    skeleton: &Skeleton,
    body: Option<&Body>,
    settings: loose::Settings,
) -> Option<Hairdo> {
    if !combed() {
        return None;
    }
    let mut skeleton = skeleton.clone();
    let mut locks = dangly_locks(ir, 0);
    let mut head_rest = Vec::new();
    let hook = ir.node_index(asset_odyssey::hooks::HEAD_HOOK);
    if let (Some(head), Some(hook)) = (head, hook) {
        let root = skeleton.parents.len();
        skeleton.parents.push(Some(hook));
        skeleton.rest.push(Frame::IDENTITY);
        head_rest.push(Frame::IDENTITY);
        for (parent, translation, rotation) in crate::cast::rest_of(head) {
            skeleton
                .parents
                .push(Some(parent.map_or(root, |parent| root + 1 + parent)));
            skeleton.rest.push(Frame::new(translation, rotation));
            head_rest.push(Frame::new(translation, rotation));
        }
        locks.extend(dangly_locks(head, root + 1));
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

/// How one lock's mesh is drawn now, and whether the comb turned its
/// frustum culling off (`unculled`), which a release turns back on.
enum Held {
    /// The danglymesh's entity.
    Dangly { entity: Entity, unculled: bool },
    /// The skinned mesh's entity, its own mesh, and the copy's first slot.
    Skinned {
        entity: Entity,
        own: Handle<Mesh>,
        first: u32,
        unculled: bool,
    },
}

/// One body's locks as they are drawn, and each lock's drawn vertices in
/// the frame before.
struct Combed {
    held: Vec<Option<Held>>,
    was: Vec<Vec<Vec3>>,
    now: Vec<(Vec3, Vec3)>,
    /// The body's tresses and its node entities, to notice a change of
    /// model or a body spawned again.
    tresses: usize,
    nodes: usize,
}

#[derive(Resource, Default)]
pub(crate) struct Combing {
    combed: HashMap<Entity, Combed>,
}

type Danglies<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Dangly,
        &'static Mesh3d,
        &'static ChildOf,
        Has<NoFrustumCulling>,
    ),
>;
type Skinned<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Mesh3d,
        &'static ChildOf,
        Has<NoFrustumCulling>,
    ),
    With<SkinnedMesh>,
>;

/// Each lock's mesh: the child of its mesh node with a `Dangly` of the
/// lock's number of vertices, or the skinned child with that number, which
/// is replaced by a copy with slots. `None` for a lock whose mesh is
/// missing, or when the slots do not fit in the sway list.
fn attach(
    (hairdo, nodes): (&Hairdo, &[Entity]),
    (danglies, skinned): (&mut Danglies, &Skinned),
    (meshes, slots): (&mut Assets<Mesh>, &mut SwaySlots),
    commands: &mut Commands,
) -> Vec<Option<Held>> {
    (hairdo.locks.iter())
        .map(|lock| {
            let parent = *nodes.get(lock.mesh_node)?;
            match &lock.drawn {
                Drawn::Dangly(count) => {
                    let (entity, mut dangly, _, _, culled_off) =
                        danglies.iter_mut().find(|(_, dangly, mesh, child_of, _)| {
                            child_of.parent() == parent
                                && dangly.slots().1 == *count
                                && dangly.shown_in(mesh.id())
                        })?;
                    dangly.hold();
                    commands.entity(entity).try_insert(NoFrustumCulling);
                    Some(Held::Dangly {
                        entity,
                        unculled: !culled_off,
                    })
                }
                Drawn::Skinned(count, free) => {
                    let (entity, own, culled_off) =
                        skinned
                            .iter()
                            .find_map(|(entity, mesh, child_of, culled_off)| {
                                let fits = child_of.parent() == parent
                                    && meshes
                                        .get(&mesh.0)
                                        .is_some_and(|m| m.count_vertices() == *count);
                                fits.then(|| (entity, mesh.0.clone(), culled_off))
                            })?;
                    let mut copy = meshes.get(&own)?.clone();
                    let wanted = 2 * free.len() as u32;
                    let first = slots.take(wanted)?;
                    let mut slot_of = vec![NO_SLOT; *count];
                    for (k, &vertex) in free.iter().enumerate() {
                        slot_of[vertex as usize] = first + 2 * k as u32;
                    }
                    copy.insert_attribute(SLOT, VertexAttributeValues::Uint32(slot_of));
                    let handle = meshes.add(copy);
                    slots.hold_run(handle.id(), first, wanted);
                    commands
                        .entity(entity)
                        .try_insert((Mesh3d(handle), NoFrustumCulling));
                    Some(Held::Skinned {
                        entity,
                        own,
                        first,
                        unculled: !culled_off,
                    })
                }
            }
        })
        .collect()
}

fn release(combed: Combed, danglies: &mut Danglies, commands: &mut Commands) {
    for held in combed.held.into_iter().flatten() {
        match held {
            Held::Dangly { entity, unculled } => {
                if let Ok((_, mut dangly, ..)) = danglies.get_mut(entity) {
                    dangly.release();
                }
                if unculled {
                    commands.entity(entity).try_remove::<NoFrustumCulling>();
                }
            }
            Held::Skinned {
                entity,
                own,
                unculled,
                ..
            } => {
                commands.entity(entity).try_insert(Mesh3d(own));
                if unculled {
                    commands.entity(entity).try_remove::<NoFrustumCulling>();
                }
            }
        }
    }
}

/// Draws each stepped body's locks, and gives the meshes of the bodies
/// whose locks are no longer stepped back.
#[allow(clippy::too_many_arguments)]
pub(crate) fn comb(
    mut combing: ResMut<Combing>,
    solving: Res<Solving>,
    mut danglies: Danglies,
    skinned: Skinned,
    globals: Query<&GlobalTransform>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut slots: ResMut<SwaySlots>,
    mut commands: Commands,
) {
    let combing = &mut *combing;
    let stale: Vec<Entity> = (combing.combed.iter())
        .filter(|&(root, combed)| {
            solving.hairdo_of(*root).is_none_or(|(hairdo, nodes)| {
                Arc::as_ptr(&hairdo.tresses) as usize != combed.tresses
                    || nodes.as_ptr() as usize != combed.nodes
            })
        })
        .map(|(&root, _)| root)
        .collect();
    for &root in &stale {
        if let Some(combed) = combing.combed.remove(&root) {
            release(combed, &mut danglies, &mut commands);
        }
    }
    // A body released this frame is drawn again from the next. Its meshes
    // get their own buffers back only when the commands run, and a new
    // copy made now would take the old copy for the mesh's own.
    for (root, hairdo, nodes, tress, (stepped, moved)) in solving.hairdos() {
        if stale.contains(&root) || (!stepped && combing.combed.contains_key(&root)) {
            continue;
        }
        let combed = combing.combed.entry(root).or_insert_with(|| Combed {
            held: attach(
                (hairdo, nodes),
                (&mut danglies, &skinned),
                (&mut meshes, &mut slots),
                &mut commands,
            ),
            was: vec![Vec::new(); hairdo.locks.len()],
            now: Vec::new(),
            tresses: Arc::as_ptr(&hairdo.tresses) as usize,
            nodes: nodes.as_ptr() as usize,
        });
        for (((held, was), drawn), lock) in (combed.held.iter().zip(&mut combed.was))
            .zip(tress.drawn())
            .zip(&hairdo.locks)
        {
            let Some(held) = held else {
                continue;
            };
            combed.now.clear();
            let first = match (held, &lock.drawn) {
                (Held::Dangly { entity, .. }, _) => {
                    let Ok((_, dangly, ..)) = danglies.get(*entity) else {
                        continue;
                    };
                    combed.now.extend_from_slice(drawn);
                    dangly.slots().0
                }
                (Held::Skinned { first, .. }, Drawn::Skinned(_, free)) => {
                    let Some(global) = nodes.get(lock.node).and_then(|&n| globals.get(n).ok())
                    else {
                        continue;
                    };
                    combed.now.extend(free.iter().map(|&v| {
                        let (at, normal) = drawn[v as usize];
                        (
                            global.transform_point(at),
                            (global.affine().transform_vector3(normal)).normalize_or_zero(),
                        )
                    }));
                    *first
                }
                _ => continue,
            };
            if was.len() != combed.now.len() || !moved {
                was.clear();
                was.extend(combed.now.iter().map(|&(at, _)| at));
            }
            match held {
                Held::Dangly { .. } => slots.write(
                    first,
                    (combed.now.iter().zip(was.iter())).map(|(&(at, _), &was)| (at, was)),
                ),
                Held::Skinned { .. } => slots.write(
                    first,
                    (combed.now.iter().zip(was.iter()))
                        .flat_map(|(&(at, normal), &was)| [(at, was), (normal, normal)]),
                ),
            }
            was.clear();
            was.extend(combed.now.iter().map(|&(at, _)| at));
        }
    }
}
