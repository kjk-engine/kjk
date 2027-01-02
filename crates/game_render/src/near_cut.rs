//! The own body looked through in first person, cut near the eye: each mesh
//! under a `first_person::NearCutRoot` (but the weapons it lists) is given
//! `first_person::NEAR_CUT_TAG` and a copy of its material with `near_cut`
//! set, which the main material's shaders cut away near the eye.

use std::collections::{HashMap, HashSet};

use bevy::mesh::MeshTag;
use bevy::prelude::*;

use crate::material::OdysseyMaterial;
use kjk_game::first_person::{NEAR_CUT_TAG, NearCutMesh, NearCutRoot};

/// Cuts the own body near the eye (`near_cut_tags`).
pub struct NearCutPlugin;

impl Plugin for NearCutPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            near_cut_tags
                .in_set(kjk_game::view_material::MaterialsSwapped)
                .after(kjk_game::play_view::Drawn)
                // A droid's glow copies the materials it keys there, and
                // must not copy one cut near the eye.
                .after(kjk_game::scene::OwnFxPosed)
                .before(crate::motion_proxy::ProxiesSynced)
                .before(bevy::camera::visibility::VisibilitySystems::CheckVisibility),
        );
    }
}

/// On a near-cut mesh whose material was swapped for a copy that is cut near
/// the eye: the original material and the copy, so that the original goes
/// back once the mesh is no longer cut.
#[derive(Component)]
struct Swapped {
    original: Handle<OdysseyMaterial>,
    cloned: AssetId<OdysseyMaterial>,
}

/// Gives `NEAR_CUT_TAG` and a `near_cut = true` material specialization to
/// every mesh under a `NearCutRoot` but the weapons it lists, a mesh spawned
/// there later too (a new suit of armour), and takes the bit and original
/// material back from the meshes no longer under one. Runs before
/// `motion_proxy::ProxiesSynced` so motion proxies inherit both `near_cut`
/// and `NEAR_CUT_TAG` on the same frame.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn near_cut_tags(
    roots: Query<(Entity, &NearCutRoot)>,
    children: Query<&Children>,
    mut meshes: Query<
        (
            Option<&mut MeshTag>,
            Option<&mut MeshMaterial3d<OdysseyMaterial>>,
            Has<NearCutMesh>,
            Option<&mut Swapped>,
        ),
        With<Mesh3d>,
    >,
    marked: Query<Entity, With<NearCutMesh>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    mut cut_materials: Local<HashMap<AssetId<OdysseyMaterial>, Handle<OdysseyMaterial>>>,
    mut under: Local<HashSet<Entity>>,
    mut kept: Local<HashSet<Entity>>,
    mut commands: Commands,
) {
    if roots.is_empty() && marked.is_empty() {
        return;
    }
    under.clear();
    for (root, NearCutRoot(weapons)) in &roots {
        kept.clear();
        for &model in weapons {
            kept.insert(model);
            kept.extend(children.iter_descendants(model));
        }
        for entity in std::iter::once(root).chain(children.iter_descendants(root)) {
            if kept.contains(&entity) {
                continue;
            }
            let Ok((tag, mat, cut, existing)) = meshes.get_mut(entity) else {
                continue;
            };
            under.insert(entity);
            match tag {
                Some(mut tag) => {
                    if tag.value & NEAR_CUT_TAG == 0 {
                        tag.value |= NEAR_CUT_TAG;
                    }
                }
                None => {
                    commands
                        .entity(entity)
                        .try_insert(MeshTag::new(NEAR_CUT_TAG));
                }
            }
            let mut swapped = None;
            if let Some(mut mat) = mat {
                let id = mat.0.id();
                if materials.get(id).is_some_and(|m| !m.near_cut) {
                    let clone_handle = if let Some(cached) = cut_materials.get(&id)
                        && materials.get(cached.id()).is_some()
                    {
                        cached.clone()
                    } else {
                        let mut copied = materials.get(id).map(OdysseyMaterial::own_look).unwrap();
                        copied.near_cut = true;
                        let handle = materials.add(copied);
                        cut_materials.insert(id, handle.clone());
                        handle
                    };
                    let original = std::mem::replace(&mut mat.0, clone_handle.clone());
                    swapped = Some((original, clone_handle.id()));
                }
            }
            if !cut {
                commands.entity(entity).try_insert(NearCutMesh);
            }
            match (existing, swapped) {
                (Some(mut swap), Some((original, cloned))) => {
                    *swap = Swapped { original, cloned };
                }
                (None, Some((original, cloned))) => {
                    commands
                        .entity(entity)
                        .try_insert(Swapped { original, cloned });
                }
                (_, None) => {}
            }
        }
    }
    for entity in &marked {
        if under.contains(&entity) {
            continue;
        }
        if let Ok((tag, mat, _, existing)) = meshes.get_mut(entity) {
            if let Some(mut tag) = tag
                && tag.value & NEAR_CUT_TAG != 0
            {
                if tag.value == NEAR_CUT_TAG {
                    commands.entity(entity).try_remove::<MeshTag>();
                } else {
                    tag.value &= !NEAR_CUT_TAG;
                }
            }
            if let (Some(mut mat), Some(swap)) = (mat, existing)
                && mat.0.id() == swap.cloned
            {
                mat.0 = swap.original.clone();
            }
        }
        commands
            .entity(entity)
            .try_remove::<(NearCutMesh, Swapped)>();
    }
    if roots.is_empty() {
        cut_materials.clear();
    }
}
