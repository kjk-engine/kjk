//! A Jedi Academy level's sky box (`asset_ja::sky`) kept round the camera.
//!
//! A model whose name ends in `asset_ja::sky::SUFFIX` is marked `SkyBox`
//! when it is spawned (`scene`). A marked model is moved to the camera
//! every frame, so its sides stay as far away whatever the camera does.
//! Its meshes are never left out for being past the camera's far plane,
//! which only culls: the box is larger than the level, and may be larger
//! than that plane's distance.
//!
//! The suns, planets and moons of open space are models of the same kind
//! (`kjk_game::space_bodies`). Each of them stands in its own direction from the
//! camera.
//!
//! A level without a sky box has no marked model, so the frame's step
//! looks at nothing there.

use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;

use kjk_game::scene::{DormantCell, RenderOrigin, SceneRoot, to_game_world};
use kjk_game::space_bodies::{SkyBodies, is_body};

pub struct SkyBoxPlugin;

/// Marks the root of a sky box's model. `scene` adds it to a model whose
/// name ends in `asset_ja::sky::SUFFIX`.
#[derive(Component)]
pub struct SkyBox;

/// Whether a model of this name is a sky box.
pub fn is_sky(model: &str) -> bool {
    model.ends_with(asset_ja::sky::SUFFIX)
}

impl Plugin for SkyBoxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            follow_camera.before(bevy::transform::TransformSystems::Propagate),
        );
    }
}

/// The cameras that may draw the world.
type Cameras<'w, 's> =
    Query<'w, 's, (&'static Camera, &'static Transform), (With<Camera3d>, Without<SceneRoot>)>;

/// The roots of the sky boxes' models.
type Skies<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Name,
        &'static mut Transform,
        &'static mut Visibility,
    ),
    (With<SkyBox>, Without<Camera3d>, Without<DormantCell>),
>;

/// Moves each sky model to the camera that draws the world, and keeps its
/// meshes from being culled.
fn follow_camera(
    mut commands: Commands,
    cameras: Cameras,
    (origin, bodies): (Option<Res<RenderOrigin>>, Option<Res<SkyBodies>>),
    mut skies: Skies,
    children: Query<&Children>,
    meshes: Query<(), (With<Mesh3d>, Without<NoFrustumCulling>)>,
) {
    // The world's camera: the first one drawn that is active.
    let Some((_, eye)) = (cameras.iter())
        .filter(|(camera, _)| camera.is_active)
        .min_by_key(|(camera, _)| camera.order)
    else {
        return;
    };
    let in_game = to_game_world(eye.translation, origin.as_deref());
    for (sky, name, mut transform, mut visibility) in &mut skies {
        let mut place = Transform::from_translation(in_game);
        if is_body(name) {
            // A slot without a body is hidden.
            let body = (bodies.as_ref()).and_then(|bodies| bodies.0.get(name.as_str()));
            let shown = match body {
                Some(_) => Visibility::Inherited,
                None => Visibility::Hidden,
            };
            visibility.set_if_neq(shown);
            place = body.copied().unwrap_or(Transform::IDENTITY);
            place.translation += in_game;
        }
        transform.set_if_neq(place);
        for below in children.iter_descendants(sky) {
            if meshes.contains(below) {
                commands.entity(below).insert(NoFrustumCulling);
            }
        }
    }
}
