//! Hair, lekku and the other danglymeshes of a character, moved by the
//! strand solver (`loose::Tresses`) in play.
//!
//! The locks are made once per body and head models (`loose_wear::hair`).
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

use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::VertexAttributeValues;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::prelude::*;
use loose_wear::hair::Drawn;
pub(crate) use loose_wear::hair::Hairdo;

use super::Solving;
use crate::dangly::{Dangly, NO_SLOT, SLOT, SwaySlots, SwaySpace};

/// How one lock's mesh is drawn now, and whether the comb turned its
/// frustum culling off (`unculled`), which a release turns back on.
enum Held {
    /// The danglymesh's entity.
    Dangly { entity: Entity, unculled: bool },
    /// The skinned mesh entities (one, or a body/head split pair), each
    /// entity's own mesh, whether it was unculled, and the shared copy's first slot.
    Skinned {
        entities: Vec<(Entity, Handle<Mesh>, bool)>,
        first: u32,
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
pub struct Combing {
    combed: HashMap<Entity, Combed>,
}

impl Combing {
    /// Shifts cached previous Bevy-world vertex positions by `-shift_bevy` ONLY
    /// for `Held::Skinned` locks (`SwaySpace::World`). `Held::Dangly` locks live
    /// in mesh-local space and are NOT shifted (`B7`).
    pub fn shift_origin(&mut self, shift_bevy: Vec3) {
        for combed in self.combed.values_mut() {
            for (held, was) in combed.held.iter().zip(&mut combed.was) {
                if matches!(held, Some(Held::Skinned { .. })) {
                    for p in was {
                        *p -= shift_bevy;
                    }
                }
            }
        }
    }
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
                    let matching: Vec<(Entity, Handle<Mesh>, Mesh, bool)> = skinned
                        .iter()
                        .filter_map(|(entity, mesh, child_of, culled_off)| {
                            if child_of.parent() != parent {
                                return None;
                            }
                            let copy = meshes
                                .get(&mesh.0)
                                .filter(|m| m.count_vertices() == *count)
                                .cloned()?;
                            Some((entity, mesh.0.clone(), copy, culled_off))
                        })
                        .collect();
                    if matching.is_empty() {
                        return None;
                    }
                    let wanted = 2 * free.len() as u32;
                    let first = slots.take(wanted)?;
                    let mut slot_of = vec![NO_SLOT; *count];
                    for (k, &vertex) in free.iter().enumerate() {
                        slot_of[vertex as usize] = first + 2 * k as u32;
                    }
                    let mut entities = Vec::with_capacity(matching.len());
                    for (idx, (entity, own, mut copy, culled_off)) in
                        matching.into_iter().enumerate()
                    {
                        copy.insert_attribute(SLOT, VertexAttributeValues::Uint32(slot_of.clone()));
                        let handle = meshes.add(copy);
                        if idx == 0 {
                            slots.hold_run_with_space(handle.id(), first, wanted, SwaySpace::World);
                        }
                        commands
                            .entity(entity)
                            .try_insert((Mesh3d(handle), NoFrustumCulling));
                        entities.push((entity, own, !culled_off));
                    }
                    Some(Held::Skinned { entities, first })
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
            Held::Skinned { entities, .. } => {
                for (entity, own, unculled) in entities {
                    commands.entity(entity).try_insert(Mesh3d(own));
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
