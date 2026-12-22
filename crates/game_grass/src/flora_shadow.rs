//! The tall plants' shadows (the flora system's layers with `shadows`,
//! `flora::Layer::shadows`).
//!
//! kjk draws no other shadow map: rooms carry their shadows in their
//! lightmaps, and characters and placeables cast from capsules and boxes
//! (`shadows`). So while the area's flora has a layer that casts, on the
//! Ultra path (`grass::GrassContact`), this module keeps one directional
//! light of Bevy's in the scene, along the area's live sun, with a shadow
//! map. Only those layers' patches are drawn into it: every other material
//! has no shadow pass, and the grass's other patches are
//! `NotShadowCaster`. The ground (`odyssey.wesl`) and the grass
//! (`grass.wesl`) darken by it.
//!
//! The light lights nothing itself. Its illuminance is how dark the shadow
//! is at most (`DARK_SUN`), which the shaders read; no kjk surface is lit
//! by Bevy's lights, and a debug mesh with Bevy's own material takes less
//! than one lux. An area with no sun takes the light straight from above,
//! at `DARK_SKY`, as the grass's contact shadows do.

use bevy::light::{CascadeShadowConfigBuilder, DirectionalLight};
use bevy::prelude::*;

use kjk_game::scene::SceneContent;

/// How dark the plants' shadow is at most under a sun, and from the sky
/// alone.
pub const DARK_SUN: f32 = 0.6;
pub const DARK_SKY: f32 = 0.3;

/// The shadow map reaches this far from the camera (metres), in two
/// cascades, the first to `NEAR_M`.
const FAR_M: f32 = 45.0;
const NEAR_M: f32 = 12.0;

pub struct FloraShadowPlugin;

impl Plugin for FloraShadowPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, keep_light);
    }
}

/// The light, a child of nothing: despawned with its scene's content.
#[derive(Component)]
pub struct FloraSun;

/// Whether the scene's flora has a layer that casts.
fn casts(scene: &SceneContent) -> bool {
    scene
        .0
        .grass
        .as_ref()
        .and_then(|grass| grass.flora.as_ref())
        .is_some_and(|flora| flora.layers.iter().any(|l| l.shadows))
}

/// The light while the flora casts on the Ultra path, along the sun's way
/// (Bevy space, toward the sun), else none.
fn keep_light(
    scene: Option<Res<SceneContent>>,
    contact: Res<crate::GrassContact>,
    sky: Res<kjk_game::sky_now::SkyNow>,
    mut lights: Query<(Entity, &mut Transform, &mut DirectionalLight), With<FloraSun>>,
    mut commands: Commands,
) {
    let wanted = contact.0 && scene.as_deref().is_some_and(casts);
    if !wanted {
        for (entity, _, _) in &lights {
            commands.entity(entity).despawn();
        }
        return;
    }
    let (way, dark) = match sky.suns(kjk_game::sky_now::Reader::PlantShadows).first {
        Some(sun) if sun.way.length_squared() > 1e-6 => (sun.way.normalize(), DARK_SUN),
        _ => (Vec3::new(0.15, 1.0, 0.1).normalize(), DARK_SKY),
    };
    let place = Transform::default().looking_to(-way, Vec3::Y);
    if let Some((_, mut transform, mut light)) = lights.iter_mut().next() {
        transform.set_if_neq(place);
        if light.illuminance != dark {
            light.illuminance = dark;
        }
        return;
    }
    commands.spawn((
        FloraSun,
        DirectionalLight {
            color: Color::WHITE,
            illuminance: dark,
            shadow_maps_enabled: true,
            ..default()
        },
        CascadeShadowConfigBuilder {
            num_cascades: 2,
            minimum_distance: 0.1,
            first_cascade_far_bound: NEAR_M,
            maximum_distance: FAR_M,
            overlap_proportion: 0.2,
        }
        .build(),
        place,
    ));
}
