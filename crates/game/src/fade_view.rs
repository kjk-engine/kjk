//! The screen's fade as scripts set it (`SetGlobalFadeOut`,
//! `SetGlobalFadeIn`; render side only: it reads the presented snapshots'
//! `sim::Fade`): a full-screen quad of the fade's colour, its alpha the
//! fade's at the moment the views show (`sim_host::view_ms`).
//!
//! It is drawn by a camera of its own, as the loading screen is
//! (`lifecycle_view`): over the scene, under the loading screen, the HUD and
//! the conversation's bars (a faded cutscene still shows its lines), so it
//! shows in headless captures too. The camera comes with the first fade and
//! draws into what the scene's camera draws into.
//!
//! The air around a ship that flies down to an area is drawn in the same way
//! (`landing_view`), as long as no fade of a script covers more.

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{OrthographicProjection, Projection, ScalingMode};
use bevy::prelude::*;

use crate::landing_view::Air;
use crate::lifecycle_view::{OverlayCamera, SceneCamera};
use crate::sim_host::{PresentedSnapshot, view_ms};
use crate::view_material::ViewMaterial;

/// The fade's layer; its camera's order is between the scene's (1) and the
/// loading screen's (10).
const LAYER: usize = 6;
const ORDER: isize = 5;

/// The fade's camera: while it draws, the video effect grades its frame
/// (`video_effect::grade`), the world under it included.
#[derive(Component)]
pub(crate) struct FadeCamera;

/// The fade's plugin, which draws the fade with the material `M`.
pub struct FadeViewPlugin<M>(std::marker::PhantomData<fn() -> M>);

impl<M> Default for FadeViewPlugin<M> {
    fn default() -> Self {
        FadeViewPlugin(std::marker::PhantomData)
    }
}

impl<M: ViewMaterial> Plugin for FadeViewPlugin<M> {
    fn build(&self, app: &mut App) {
        app.init_resource::<FadeLayer>().add_systems(
            Update,
            fade::<M>
                .in_set(FadeSet)
                .run_if(resource_exists::<PresentedSnapshot>),
        );
    }
}

/// Holds the fade overlay's camera and quad so session teardown can despawn
/// them when returning to the main menu mid-fade.
#[derive(Resource, Default)]
struct FadeLayer(Option<Layer>);

/// Despawns the fade camera and quad on return to the main menu.
pub(crate) fn uninstall(world: &mut World) {
    if let Some(mut air) = world.get_resource_mut::<Air>() {
        *air = Air::default();
    }
    let layer = world
        .get_resource_mut::<FadeLayer>()
        .and_then(|mut res| res.0.take());
    if let Some(layer) = layer {
        for entity in [layer.quad, layer.camera] {
            if let Ok(entity) = world.get_entity_mut(entity) {
                entity.despawn();
            }
        }
    }
}

/// The fade's system: what asks whether its camera draws comes after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct FadeSet;

/// The fade's camera and quad, once a fade has come; the scene camera its
/// target was copied from. The material is the fade plugin's own type
/// (`FadeViewPlugin`), untyped so that `uninstall` needs no type.
struct Layer {
    camera: Entity,
    quad: Entity,
    material: UntypedHandle,
    copied: Option<Entity>,
}

/// How covered the screen is at the moment the views show (0 clear, 1 the
/// fade's colour).
pub(crate) fn covered(presented: &sim::Presented) -> f32 {
    presented
        .current()
        .fade
        .map_or(0.0, |fade| fade.alpha(view_ms(presented) as u64))
}

#[allow(clippy::too_many_arguments)]
fn fade<M: ViewMaterial>(
    mut commands: Commands,
    presented: Res<PresentedSnapshot>,
    scene: Query<(Entity, Option<&bevy::camera::RenderTarget>), SceneCamera>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<M>>,
    mut shown: Query<&mut Visibility>,
    mut cameras: Query<&mut Camera>,
    mut facts: ResMut<console::DumpFacts>,
    mut layer_res: ResMut<FadeLayer>,
    air: Option<Res<Air>>,
) {
    let layer = &mut layer_res.0;
    let fade = presented.0.current().fade;
    let now_ms = view_ms(&presented.0) as u64;
    let alpha = covered(&presented.0);
    if facts.wanted() {
        facts.0.insert(
            "fade".into(),
            serde_json::json!(fade.map(|fade| serde_json::json!({
                "out": fade.out,
                "colour": fade.colour,
                "start_ms": fade.start_ms,
                "wait_ms": fade.wait_ms,
                "length_ms": fade.length_ms,
                "conversation": fade.conversation,
                "now_ms": now_ms,
                "alpha": alpha,
            }))),
        );
    }
    let air = air.map_or(Air::default(), |air| *air);
    let shown_fade = match fade {
        Some(fade) if alpha >= air.alpha => Some((fade.colour, alpha)),
        _ => (air.alpha > 0.0).then_some((air.color, air.alpha)),
    };
    let Some((colour, alpha)) = shown_fade else {
        if let Some(layer) = layer.as_ref() {
            if let Ok(mut visibility) = shown.get_mut(layer.quad) {
                *visibility = Visibility::Hidden;
            }
            show_camera(&mut cameras, layer.camera, false);
        }
        return;
    };
    let layer = layer.get_or_insert_with(|| {
        let camera = commands
            .spawn((
                crate::reshade::overlay_camera(),
                crate::scene::over_world(ORDER),
                Projection::Orthographic(OrthographicProjection {
                    scaling_mode: ScalingMode::FixedVertical {
                        viewport_height: 480.0,
                    },
                    ..OrthographicProjection::default_3d()
                }),
                // Blended in the stored values, as the game's was: half
                // covered by black shows half as bright.
                crate::scene::encoded_view(),
                Transform::from_xyz(0.0, 0.0, 100.0),
                RenderLayers::layer(LAYER),
                OverlayCamera,
                FadeCamera,
            ))
            .id();
        let material = materials.add(M::overlay(Vec4::ZERO, None));
        // To the screen's edges, whatever its shape.
        let quad = commands
            .spawn((
                Mesh3d(meshes.add(Rectangle::new(1.0, 1.0))),
                MeshMaterial3d(material.clone()),
                Transform::from_scale(Vec3::new(8000.0, 960.0, 1.0)),
                RenderLayers::layer(LAYER),
                Visibility::Hidden,
            ))
            .id();
        Layer {
            camera,
            quad,
            material: material.untyped(),
            copied: None,
        }
    });
    if let Some((camera, target)) = scene.iter().next()
        && layer.copied != Some(camera)
    {
        layer.copied = Some(camera);
        if let Some(target) = target {
            commands.entity(layer.camera).insert(target.clone());
        }
    }
    // Changed only when it changes: a material touched is prepared again.
    let [r, g, b] = colour;
    let tint = Vec4::new(r, g, b, alpha);
    let material = layer.material.id().typed::<M>();
    if materials
        .get(material)
        .is_some_and(|material| material.tint() != tint)
        && let Some(mut material) = materials.get_mut(material)
    {
        material.set_tint(tint);
    }
    if let Ok(mut visibility) = shown.get_mut(layer.quad) {
        *visibility = if alpha > 0.0 {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
    show_camera(&mut cameras, layer.camera, alpha > 0.0);
}

/// The fade's camera renders only while the fade covers something: an
/// overlay camera with nothing to draw still runs the whole 3D pass.
fn show_camera(cameras: &mut Query<&mut Camera>, camera: Entity, active: bool) {
    if let Ok(mut camera) = cameras.get_mut(camera)
        && camera.is_active != active
    {
        camera.is_active = active;
    }
}
