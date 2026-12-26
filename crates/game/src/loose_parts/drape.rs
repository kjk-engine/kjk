//! The cloth of the bodies, drawn in play: the robe skirts that are cloth
//! sheets (`loose::Cloth`), and the loose cloth of remade outfits
//! (`loose::drape`).
//!
//! The first time a body's sheet is drawn, each of its skinned meshes with
//! a drawn vertex is replaced by a copy that gives each vertex a slot in the
//! sway list (`dangly::SwayVertex`). A drawn vertex has two slots. The
//! first holds its place in the world now and in the frame before, which
//! give the motion vectors. The second holds its normal. Every other vertex
//! has `NO_SLOT` and is skinned by the shader. The main pass, the prepass
//! and the shadow tiles read the same slots (`cloth.wesl`,
//! `shadow_tiles.wesl`).
//!
//! The sheet steps with the body's other solvers in `solve`, in the space
//! of the model's parent. This system runs after Bevy propagates the
//! transforms, puts the drawn vertices in Bevy's world, and writes them to
//! their slots. A body whose sheet is no longer stepped, or that is gone,
//! shows its own meshes again.
//!
//! A remade body has smaller models for the distance, which show the same
//! cloth. Only the model that is shown writes its slots.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use bevy::camera::visibility::NoFrustumCulling;
use bevy::math::Affine3;
use bevy::mesh::VertexAttributeValues;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::prelude::*;

use super::Solving;
use super::sewn::Sewn;
use crate::dangly::{NO_SLOT, SLOT, SwaySlots, SwaySpace};

/// A skinned mesh (or split body/head sibling pair) of a body replaced by
/// copies sharing the same sway slots.
struct Swapped {
    entities: Vec<(Entity, Handle<Mesh>, AssetId<Mesh>)>,
    first: u32,
}

/// One body's sheet as it is drawn.
struct Draped {
    /// Each sheet's copy, when the cloth draws some of its vertices.
    swapped: Vec<Option<Swapped>>,
    /// Each sheet's drawn vertices' places in the frame before.
    was: Vec<Vec<Vec3>>,
    /// The places and normals of the frame, in Bevy's world.
    now: Vec<(Vec3, Vec3)>,
    /// The body's sheet pattern and its node entities, to notice a change
    /// of model or a body spawned again.
    pattern: usize,
    nodes: usize,
}

impl Draped {
    /// Each copied mesh's entity shows its own mesh again. Dropping the
    /// copy gives its slots back (`dangly::free_slots`).
    fn undrape(self, commands: &mut Commands) {
        for swapped in self.swapped.into_iter().flatten() {
            for (entity, own, _) in swapped.entities {
                commands
                    .entity(entity)
                    .try_insert(Mesh3d(own))
                    .try_remove::<NoFrustumCulling>();
            }
        }
    }
}

#[derive(Resource, Default)]
pub struct Draping {
    draped: HashMap<Entity, Draped>,
}

impl Draping {
    /// The first sway slot and latest Bevy-world positions of a draped mesh entity.
    pub fn world_places_of(&self, entity: Entity) -> Option<(u32, &[Vec3])> {
        for draped in self.draped.values() {
            for (sheet, swapped) in draped.swapped.iter().enumerate() {
                if let Some(swapped) = swapped
                    && swapped.entities.iter().any(|&(e, ..)| e == entity)
                {
                    return Some((swapped.first, &draped.was[sheet]));
                }
            }
        }
        None
    }

    /// The draped cloth of a body as `(mesh_entity, original_whole_handle,
    /// first_sway_slot, latest_bevy_world_positions)` for each draped mesh.
    pub fn cloth_of(&self, root: Entity) -> Vec<(Entity, Handle<Mesh>, u32, Vec<Vec3>)> {
        let mut out = Vec::new();
        if let Some(draped) = self.draped.get(&root) {
            for (sheet, swapped) in draped.swapped.iter().enumerate() {
                let Some(swapped) = swapped else {
                    continue;
                };
                let world_pos = draped.was.get(sheet).cloned().unwrap_or_else(Vec::new);
                for (entity, own, _) in &swapped.entities {
                    out.push((*entity, own.clone(), swapped.first, world_pos.clone()));
                }
            }
        }
        out
    }

    /// Detaches a body's draped cloth entries for planar severing without
    /// calling `undrape` (which would overwrite the freshly sliced meshes on
    /// the same frame).
    pub fn detach_for_sever(&mut self, root: Entity) {
        self.draped.remove(&root);
    }

    /// Shifts cached previous Bevy-world vertex positions by `-shift_bevy` on a
    /// `RenderOrigin` rebase so skinned cloth motion vectors stay continuous (`B7`).
    pub fn shift_origin(&mut self, shift_bevy: Vec3) {
        for draped in self.draped.values_mut() {
            for sheet in &mut draped.was {
                for p in sheet {
                    *p -= shift_bevy;
                }
            }
        }
    }

    /// Whether `entity` is currently draped with swapped mesh asset `mesh_id`.
    pub fn is_draped_mesh(&self, entity: Entity, mesh_id: AssetId<Mesh>) -> bool {
        self.draped.values().any(|draped| {
            draped.swapped.iter().flatten().any(|swapped| {
                swapped
                    .entities
                    .iter()
                    .any(|&(e, _, copy)| e == entity && copy == mesh_id)
            })
        })
    }
}

/// The skinned meshes of a body that its skirt draws, each replaced by a
/// copy with a slot for each vertex. A mesh is the skinned child of the
/// sheet's node with the sheet's number of vertices. `None`, and nothing
/// replaced, when a mesh is missing that the body cannot be drawn without
/// (`Sewn::may_lack`), when no mesh is found at all, or when the slots do not
/// fit in the sway list.
fn attach(
    (sewn, nodes): (Sewn, &[Entity]),
    children: &Query<(Entity, &Mesh3d, &ChildOf), With<SkinnedMesh>>,
    meshes: &mut Assets<Mesh>,
    slots: &mut SwaySlots,
    commands: &mut Commands,
) -> Option<Vec<Option<Swapped>>> {
    let sheets = sewn.sheets();
    let mut found = Vec::with_capacity(sheets.len());
    for sheet in sheets {
        let (drawn, count) = (sheet.points, sheet.count);
        if drawn.is_empty() {
            found.push(None);
            continue;
        }
        let parent = *nodes.get(sheet.node)?;
        let matching: Vec<(Entity, Handle<Mesh>, Mesh)> = children
            .iter()
            .filter_map(|(entity, mesh, child_of)| {
                let fits = child_of.parent() == parent
                    && meshes
                        .get(&mesh.0)
                        .is_some_and(|m| m.count_vertices() == count);
                let copy = fits.then(|| meshes.get(&mesh.0).cloned()).flatten()?;
                Some((entity, mesh.0.clone(), copy))
            })
            .collect();
        if matching.is_empty() {
            if sewn.may_lack() {
                found.push(None);
                continue;
            }
            return None;
        }
        found.push(Some((matching, drawn)));
    }
    if sewn.may_lack() && found.iter().all(Option::is_none) {
        return None;
    }
    let wanted: u32 = (found.iter().flatten())
        .map(|(_, drawn)| 2 * drawn.len() as u32)
        .sum();
    let first = slots.take(wanted)?;
    let mut next = first;
    let mut swapped = Vec::with_capacity(found.len());
    for one in found {
        let Some((matching, drawn)) = one else {
            swapped.push(None);
            continue;
        };
        let vcount = matching[0].2.count_vertices();
        let mut slot_of = vec![NO_SLOT; vcount];
        for (k, &vertex) in drawn.iter().enumerate() {
            if let Some(slot) = slot_of.get_mut(vertex as usize) {
                *slot = next + 2 * k as u32;
            }
        }
        let count = 2 * drawn.len() as u32;
        let mut entities = Vec::with_capacity(matching.len());
        for (idx, (entity, own, mut copy)) in matching.into_iter().enumerate() {
            copy.insert_attribute(SLOT, VertexAttributeValues::Uint32(slot_of.clone()));
            let handle = meshes.add(copy);
            let copy_id = handle.id();
            if idx == 0 {
                slots.hold_run_with_space(copy_id, next, count, SwaySpace::World);
            }
            commands
                .entity(entity)
                .insert((Mesh3d(handle), NoFrustumCulling));
            entities.push((entity, own, copy_id));
        }
        swapped.push(Some(Swapped {
            entities,
            first: next,
        }));
        next += count;
    }
    Some(swapped)
}

/// Writes each stepped body's drawn sheet to the sway list, and gives the
/// bodies whose sheet is no longer stepped their own meshes back.
#[allow(clippy::too_many_arguments)]
pub(crate) fn drape(
    mut draping: ResMut<Draping>,
    solving: Res<Solving>,
    transforms: Query<(&Transform, &GlobalTransform)>,
    shown: Query<&Visibility>,
    children: Query<(Entity, &Mesh3d, &ChildOf), With<SkinnedMesh>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut slots: ResMut<SwaySlots>,
    mut commands: Commands,
) {
    let draping = &mut *draping;
    let stale: Vec<Entity> = (draping.draped.iter())
        .filter(|&(root, draped)| {
            solving.sheet_of(*root).is_none_or(|(sewn, nodes)| {
                sewn.key() != draped.pattern || nodes.as_ptr() as usize != draped.nodes
            })
        })
        .map(|(&root, _)| root)
        .collect();
    for &root in &stale {
        if let Some(draped) = draping.draped.remove(&root) {
            draped.undrape(&mut commands);
        }
    }
    // A body undraped this frame is draped again from the next. Its meshes
    // get their own buffers back only when the commands run, and a new
    // copy made now would take the old copy for the mesh's own.
    for (root, sewn, nodes, (stepped, moved)) in solving.sheets() {
        if stale.contains(&root) {
            continue;
        }
        let Ok((local, global)) = transforms.get(root) else {
            continue;
        };
        if !stepped && draping.draped.contains_key(&root) {
            continue;
        }
        let draped = match draping.draped.entry(root) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let Some(swapped) = attach(
                    (sewn, nodes),
                    &children,
                    &mut meshes,
                    &mut slots,
                    &mut commands,
                ) else {
                    continue;
                };
                entry.insert(Draped {
                    was: vec![Vec::new(); swapped.len()],
                    swapped,
                    now: Vec::new(),
                    pattern: sewn.key(),
                    nodes: nodes.as_ptr() as usize,
                })
            }
        };
        let parent = Affine3::from(global.affine() * local.compute_affine().inverse());
        for (sheet, swapped) in draped.swapped.iter().enumerate() {
            // The model for another distance is shown.
            let hidden = swapped.as_ref().is_none_or(|swapped| {
                (swapped.entities.iter())
                    .all(|&(entity, ..)| shown.get(entity) == Ok(&Visibility::Hidden))
            });
            if hidden && sewn.may_lack() {
                draped.was[sheet].clear();
                continue;
            }
            draped.now.clear();
            sewn.places(sheet, &parent, &mut draped.now);
            let was = &mut draped.was[sheet];
            if was.len() != draped.now.len() || !moved {
                was.clear();
                was.extend(draped.now.iter().map(|&(at, _)| at));
            }
            if let Some(swapped) = swapped {
                slots.write(
                    swapped.first,
                    (draped.now.iter().zip(was.iter()))
                        .flat_map(|(&(at, normal), &was)| [(at, was), (normal, normal)]),
                );
            }
            was.clear();
            was.extend(draped.now.iter().map(|&(at, _)| at));
        }
    }
}
