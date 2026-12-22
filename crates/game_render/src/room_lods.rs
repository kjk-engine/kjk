//! Draws a far room mesh as a lighter version of itself.
//!
//! A mod's replacement of a room may bring lighter versions of the meshes
//! it adds, each with the most its surface lies from the full mesh's
//! (`kjk_game::replacement::LighterMesh`). All versions are spawned with the
//! room. Each frame this module shows one version of each mesh and hides the
//! others. It shows the lightest version whose error covers at most
//! `LIMIT_PX` pixels at the mesh's nearest point to the camera. The surface
//! then moves by less than a pixel when the version changes, so the change
//! needs no fade.
//!
//! The rays that meet the rooms (`ray_structures`) only ever trace one
//! version, the lightest one within `RAY_ERROR_M` of the full mesh. They
//! carry blurred light and reflections, where a few centimetres do not show.
//!
//! `KJK_ROOM_LODS=off` draws every mesh in full. `KJK_ROOM_LOD_PX` sets
//! another limit in pixels. The dump's `room_lods` counts the meshes
//! shown at each level.

use std::sync::OnceLock;

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use console::DumpFacts;
use kjk_game::scene::FlyCamera;

/// The most pixels the surface may move when a lighter version is shown.
const LIMIT_PX: f32 = 0.7;

/// A lighter version is taken only once its error has shrunk to this share
/// of the limit, so a camera that sways at the border does not switch back
/// and forth.
const EASE: f32 = 0.9;

/// How far the version that rays meet may lie from the full mesh (metres).
const RAY_ERROR_M: f32 = 0.06;

fn limit_px() -> f32 {
    static LIMIT: OnceLock<f32> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        std::env::var("KJK_ROOM_LOD_PX")
            .ok()
            .and_then(|value| value.trim().parse().ok())
            .filter(|px: &f32| px.is_finite() && *px > 0.0)
            .unwrap_or(LIMIT_PX)
    })
}

/// One room mesh in all its versions, on the entity of the full one.
#[derive(Component)]
struct RoomLods {
    /// Each version's entity and error in metres, the full mesh first.
    levels: Vec<(Entity, f32)>,
    /// The full mesh's box in the space of its own transform.
    low: Vec3,
    high: Vec3,
    shown: usize,
}

pub struct RoomLodsPlugin;

impl Plugin for RoomLodsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            choose
                .after(TransformSystems::Propagate)
                .before(VisibilitySystems::VisibilityPropagate),
        );
    }
}

/// Joins the versions `levels` of one mesh, the full one first with the
/// corners `positions`, and shows the full one.
pub(crate) fn group(commands: &mut Commands, levels: &[(Entity, f32)], positions: &[[f32; 3]]) {
    let Some(&(full, _)) = levels.first() else {
        return;
    };
    let corners = || positions.iter().copied().map(Vec3::from_array);
    let traced = ray_level(levels);
    for (index, (entity, _)) in levels.iter().enumerate() {
        let mut entity = commands.entity(*entity);
        if index != 0 {
            entity.insert(Visibility::Hidden);
        }
        if index != traced {
            entity.remove::<(
                crate::ray_structures::RayRoom,
                crate::ray_structures::RayTriSurface,
            )>();
        }
    }
    commands.entity(full).insert(RoomLods {
        levels: levels.to_vec(),
        low: corners().fold(Vec3::splat(f32::MAX), Vec3::min),
        high: corners().fold(Vec3::splat(f32::MIN), Vec3::max),
        shown: 0,
    });
}

/// The version that rays meet.
fn ray_level(levels: &[(Entity, f32)]) -> usize {
    levels
        .iter()
        .rposition(|(_, error)| *error <= RAY_ERROR_M)
        .unwrap_or(0)
}

/// The version to show where a metre at the mesh covers `px_per_m` pixels,
/// when `shown` is shown now.
fn level_at(
    errors: impl DoubleEndedIterator<Item = f32> + ExactSizeIterator,
    px_per_m: f32,
    shown: usize,
    limit: f32,
) -> usize {
    errors
        .enumerate()
        .rev()
        .find(|(index, error)| {
            let limit = if *index > shown { limit * EASE } else { limit };
            error * px_per_m <= limit
        })
        .map_or(0, |(index, _)| index)
}

fn choose(
    cameras: Query<(&Camera, &GlobalTransform, &Projection), With<FlyCamera>>,
    mut meshes: Query<(&mut RoomLods, &GlobalTransform)>,
    mut shown: Query<&mut Visibility>,
    mut facts: ResMut<DumpFacts>,
) {
    if meshes.is_empty() {
        return;
    }
    let Ok((camera, eye, Projection::Perspective(lens))) = cameras.single() else {
        return;
    };
    let Some(size) = camera.physical_viewport_size() else {
        return;
    };
    let px_at_1m = size.y as f32 / (2.0 * (lens.fov * 0.5).tan());
    let mut counts = Vec::new();
    for (mut mesh, placed) in &mut meshes {
        let at = placed
            .affine()
            .inverse()
            .transform_point3(eye.translation());
        let gap = placed
            .affine()
            .transform_vector3(at - at.clamp(mesh.low, mesh.high))
            .length();
        let errors: Vec<f32> = mesh.levels.iter().map(|(_, error)| *error).collect();
        let level = level_at(
            errors.into_iter(),
            px_at_1m / gap.max(0.01),
            mesh.shown,
            limit_px(),
        );
        if counts.len() <= level {
            counts.resize(level + 1, 0u32);
        }
        counts[level] += 1;
        if level == mesh.shown {
            continue;
        }
        for (index, (entity, _)) in mesh.levels.iter().enumerate() {
            if let Ok(mut visibility) = shown.get_mut(*entity) {
                visibility.set_if_neq(match index == level {
                    true => Visibility::Inherited,
                    false => Visibility::Hidden,
                });
            }
        }
        mesh.shown = level;
    }
    if facts.wanted() {
        facts.0.insert(
            "room_lods".into(),
            serde_json::json!({ "meshes_at_level": counts }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ERRORS: [f32; 3] = [0.0, 0.01, 0.05];

    fn level(px_per_m: f32, shown: usize) -> usize {
        level_at(ERRORS.into_iter(), px_per_m, shown, 0.7)
    }

    #[test]
    fn the_lightest_version_under_the_limit_is_shown() {
        assert_eq!(level(500.0, 0), 0, "1 cm covers 5 pixels");
        assert_eq!(level(40.0, 0), 1, "1 cm covers 0.4 pixels, 5 cm 2 pixels");
        assert_eq!(level(5.0, 0), 2, "5 cm covers a quarter of a pixel");
    }

    #[test]
    fn a_camera_at_the_border_does_not_switch_back_and_forth() {
        // 1 cm covers 0.65 pixels: under the limit, but not yet under the
        // limit for taking the lighter version.
        assert_eq!(level(65.0, 0), 0);
        assert_eq!(level(65.0, 1), 1);
        assert_eq!(level(71.0, 1), 0);
    }

    #[test]
    fn rays_meet_the_lightest_version_near_the_full_mesh() {
        let versions = |errors: &[f32]| -> Vec<(Entity, f32)> {
            errors
                .iter()
                .map(|error| (Entity::PLACEHOLDER, *error))
                .collect()
        };
        assert_eq!(ray_level(&versions(&[0.0, 0.01, 0.05, 0.2])), 2);
        assert_eq!(ray_level(&versions(&[0.0, 0.2])), 0);
    }
}
