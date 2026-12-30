//! Hair, lekku and the other danglymeshes of a character, moved by the
//! strand solver (`loose::Tresses`) in play.
//!
//! The locks are made once per body and head models (`loose_wear::hair`).
//!
//! A body's locks step with its other solvers in `solve`. This system runs
//! after Bevy propagates the transforms and draws each lock. A danglymesh
//! gets its vertices in its node's space in its own sway slots, as the sway
//! writes them (`dangly`), and the sway leaves it alone meanwhile. A skinned
//! lock is replaced by a copy whose free vertices are skinned to its node
//! and to one more joint for each point of its strands. Each frame moves
//! only those joints, about ten for a ponytail, and the graphics card moves
//! the vertices with the rest of the head. A body whose locks are no longer
//! stepped gets its meshes back.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::VertexAttributeValues;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::*;
use loose::Tresses;
use loose_wear::hair::Drawn;
pub(crate) use loose_wear::hair::Hairdo;

use super::Solving;
use crate::dangly::{Dangly, SwaySlots};

/// A joint that carries hair as one point of its strand moves. It hangs on
/// the node of its lock.
#[derive(Component)]
pub struct StrandJoint;

/// How one lock's mesh is drawn now, and whether the comb turned its
/// frustum culling off (`unculled`), which a release turns back on.
enum Held {
    /// The danglymesh's entity.
    Dangly { entity: Entity, unculled: bool },
    /// The skinned mesh entities (one, or a body/head split pair), each
    /// with its own mesh and skin and whether it was unculled, and the
    /// joints of the strands, each with its number among `Tress::moves`.
    Skinned {
        entities: Vec<(Entity, Handle<Mesh>, SkinnedMesh, bool)>,
        joints: Vec<(usize, Entity)>,
    },
}

/// One body's locks as they are drawn, and each lock's drawn vertices in
/// the frame before.
struct Combed {
    held: Vec<Option<Held>>,
    was: Vec<Vec<Vec3>>,
    /// The body's tresses and its node entities, to notice a change of
    /// model or a body spawned again.
    tresses: usize,
    nodes: usize,
}

#[derive(Resource, Default)]
pub struct Combing {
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
        &'static SkinnedMesh,
        &'static ChildOf,
        Has<NoFrustumCulling>,
    ),
>;

/// The numbers of the joints at each vertex, and their weights.
type Shares = (Vec<[u16; 4]>, Vec<[f32; 4]>);

fn weights(mesh: &Mesh) -> Option<Shares> {
    let joints = match mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX)? {
        VertexAttributeValues::Uint16x4(joints) => joints.clone(),
        _ => return None,
    };
    let weights = match mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)? {
        VertexAttributeValues::Float32x4(weights) => weights.clone(),
        _ => return None,
    };
    Some((joints, weights))
}

/// Skins the vertices of `mesh` that the strands of lock `index` carry to
/// the joint `first`, which is the lock's node, and to the joints after it,
/// one for each strand node in `used`. A vertex that two of the mesh's own
/// joints hold keeps them, and only the two strongest strand nodes carry it,
/// since a vertex has four joints.
fn carry(
    mesh: &mut Mesh,
    (tresses, index, lock): (&Tresses, usize, &loose_wear::hair::Skinned),
    (first, used): (usize, &[usize]),
) -> Option<()> {
    let (mut joints, mut shares) = weights(mesh)?;
    let mut places = match mesh.attribute(Mesh::ATTRIBUTE_POSITION)? {
        VertexAttributeValues::Float32x3(places) => places.clone(),
        _ => return None,
    };
    for v in 0..lock.count {
        let Some(carried) = tresses.carried(index, v) else {
            continue;
        };
        let at = carried.map(|(node, _)| used.binary_search(&node).unwrap_or(0));
        let [a, b, c] = at.map(|at| (first + 1 + at) as u16);
        joints[v] = [first as u16, a, b, c];
        let [a, b, c] = carried.map(|(_, share)| share);
        shares[v] = [1.0 - a - b - c, a, b, c];
        if let Some(&[one, two]) = lock.held.get(v).filter(|held| held[1].1 > 0.0) {
            let free = a + b + c;
            let mut nodes = [1, 2, 3].map(|k| (joints[v][k], shares[v][k]));
            nodes.sort_unstable_by(|x, y| y.1.total_cmp(&x.1));
            let whole = |sum: f32, of: f32| if sum > 0.0 { of / sum } else { 0.0 };
            let (hold, pull) = (
                whole(one.1 + two.1, 1.0 - free),
                whole(nodes[0].1 + nodes[1].1, free),
            );
            joints[v] = [one.0, two.0, nodes[0].0, nodes[1].0];
            shares[v] = [
                one.1 * hold,
                two.1 * hold,
                nodes[0].1 * pull,
                nodes[1].1 * pull,
            ];
        }
        places[v] = lock.rest[v];
    }
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_JOINT_INDEX,
        VertexAttributeValues::Uint16x4(joints),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, shares);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, places);
    Some(())
}

/// Each lock's mesh: the child of its mesh node with a `Dangly` of the
/// lock's number of vertices, or the skinned child with that number, which
/// is replaced by a copy with the strands' joints. `None` for a lock whose
/// mesh is missing.
fn attach(
    (hairdo, nodes): (&Hairdo, &[Entity]),
    (danglies, skinned): (&mut Danglies, &Skinned),
    (meshes, binds): (&mut Assets<Mesh>, &mut Assets<SkinnedMeshInverseBindposes>),
    commands: &mut Commands,
) -> Vec<Option<Held>> {
    (hairdo.locks.iter().enumerate())
        .map(|(index, lock)| {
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
                Drawn::Skinned(own) => {
                    let head = *nodes.get(lock.node)?;
                    let mut used: Vec<usize> = (0..own.count)
                        .filter_map(|v| hairdo.tresses.carried(index, v))
                        .flat_map(|carried| carried.map(|(node, _)| node))
                        .collect();
                    used.sort_unstable();
                    used.dedup();
                    let mut joints: Vec<(usize, Entity)> = Vec::new();
                    let mut entities = Vec::new();
                    for (entity, mesh, skin, child_of, culled_off) in skinned.iter() {
                        if child_of.parent() != parent {
                            continue;
                        }
                        let copy =
                            (meshes.get(&mesh.0)).filter(|m| m.count_vertices() == own.count);
                        let (Some(mut copy), Some(bind)) =
                            (copy.cloned(), binds.get(&skin.inverse_bindposes))
                        else {
                            continue;
                        };
                        let first = skin.joints.len();
                        let of = (&*hairdo.tresses, index, own);
                        if carry(&mut copy, of, (first, &used)).is_none() {
                            continue;
                        }
                        let bind = (bind.iter().copied())
                            .chain(std::iter::repeat_n(own.bind, 1 + used.len()))
                            .collect::<Vec<Mat4>>();
                        if joints.is_empty() {
                            joints.extend(used.iter().map(|&node| {
                                let joint = (StrandJoint, Transform::IDENTITY, ChildOf(head));
                                (node, commands.spawn(joint).id())
                            }));
                        }
                        let carried = SkinnedMesh {
                            inverse_bindposes: binds.add(SkinnedMeshInverseBindposes::from(bind)),
                            joints: (skin.joints.iter().copied())
                                .chain([head])
                                .chain(joints.iter().map(|&(_, joint)| joint))
                                .collect(),
                        };
                        commands.entity(entity).try_insert((
                            Mesh3d(meshes.add(copy)),
                            carried,
                            NoFrustumCulling,
                        ));
                        entities.push((entity, mesh.0.clone(), skin.clone(), !culled_off));
                    }
                    if entities.is_empty() {
                        return None;
                    }
                    Some(Held::Skinned { entities, joints })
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
            Held::Skinned { entities, joints } => {
                for (_, joint) in joints {
                    commands.entity(joint).try_despawn();
                }
                for (entity, own, skin, unculled) in entities {
                    commands.entity(entity).try_insert((Mesh3d(own), skin));
                    if unculled {
                        commands.entity(entity).try_remove::<NoFrustumCulling>();
                    }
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
    globals: Query<&GlobalTransform, Without<StrandJoint>>,
    mut strands: Query<(&mut Transform, &mut GlobalTransform), With<StrandJoint>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut binds: ResMut<Assets<SkinnedMeshInverseBindposes>>,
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
                (&mut meshes, &mut binds),
                &mut commands,
            ),
            was: vec![Vec::new(); hairdo.locks.len()],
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
            let entity = match held {
                Held::Dangly { entity, .. } => *entity,
                Held::Skinned { joints, .. } => {
                    let Some(head) = nodes.get(lock.node).and_then(|&n| globals.get(n).ok()) else {
                        continue;
                    };
                    for &(node, joint) in joints {
                        if let Ok((mut local, mut global)) = strands.get_mut(joint) {
                            let moved = tress.moves()[node];
                            *local = GlobalTransform::from(moved).compute_transform();
                            *global = GlobalTransform::from(head.affine() * moved);
                        }
                    }
                    continue;
                }
            };
            let Ok((_, dangly, ..)) = danglies.get(entity) else {
                continue;
            };
            if was.len() != drawn.len() || !moved {
                was.clear();
                was.extend(drawn.iter().map(|&(at, _)| at));
            }
            slots.write(
                dangly.slots().0,
                (drawn.iter().zip(was.iter())).map(|(&(at, _), &was)| (at, was)),
            );
            was.clear();
            was.extend(drawn.iter().map(|&(at, _)| at));
        }
    }
}
