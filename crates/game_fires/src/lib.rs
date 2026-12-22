//! The fires and the smoke of an area: volumes of smoke and flame from a
//! fluid simulation, played back in a loop and lit by the area's suns.
//!
//! A mod gives an area its fires in `fires/<module>.toml` (`file.rs`), beside
//! the volumes it names. Under Enhanced lighting they are drawn in place of
//! the KOTOR emitters that the file lists. Classic lighting keeps KOTOR's own.
//!
//! `draw.rs` marches through the volumes at half the picture's size and lays
//! the result over the scene. A volume out of view costs nothing, and an area
//! without the file runs no pass and holds no memory.

use std::any::Any;
use std::sync::Arc;

use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};

use game_render::water_falls::ReplacedEmitters;
use kjk_game::area_builds::AreaBuilder;
use kjk_game::lights::{GpuLight, LIGHT_COMBAT};
use kjk_game::rolloff::LightingMode;
use kjk_game::scene::{FireLights, SceneContent, game_to_bevy};
use kjk_game::viewer::LoadedScene;

mod draw;
mod file;

use file::{AreaFires, Glow};

pub const SHADERS: &[kjk_game::shader_checks::SystemShader] =
    &[kjk_game::system_shader!("fires.wesl")];

pub const SYSTEM: kjk_game::systems::SystemCrate = kjk_game::systems::SystemCrate {
    name: "fires",
    plugin: |app| {
        app.add_plugins(FiresPlugin);
    },
    shaders: SHADERS,
    area_builders: &[AreaBuilder {
        name: "fires",
        after: &[],
        build,
    }],
    vertex_attributes: &[],
    probes: &[],
};

const OWNER: &str = "fires";

fn build(scene: &LoadedScene, _: vfs::Game) -> Option<Arc<dyn Any + Send + Sync>> {
    let fires: Arc<dyn Any + Send + Sync> = Arc::new(file::read(scene)?);
    Some(fires)
}

/// The fires drawn now, and what of the area they need each frame.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
struct FiresNow {
    fires: Option<Arc<AreaFires>>,
    clock: f32,
    /// The way toward each sun and its colour, in the area's own space.
    suns: [(Vec3, Vec3); 2],
    fog_colour: Vec3,
    /// Where the distance fog starts and where it is whole, or zero.
    fog_range: Vec2,
}

/// Whether a camera can draw the fires. One with multisampling cannot, and
/// the area then keeps KOTOR's own.
#[derive(Resource, Default, PartialEq)]
struct CanDraw(bool);

struct FiresPlugin;

impl Plugin for FiresPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FiresNow>()
            .init_resource::<CanDraw>()
            .init_resource::<FireLights>()
            .init_resource::<ReplacedEmitters>()
            .add_plugins(ExtractResourcePlugin::<FiresNow>::default())
            .add_systems(
                Update,
                (
                    follow.after(kjk_game::scene::SceneSpawn).run_if(changed),
                    tick,
                )
                    .chain(),
            );
        draw::add(app);
    }
}

fn changed(
    scene: Option<Res<SceneContent>>,
    lighting: Option<Res<LightingMode>>,
    can: Res<CanDraw>,
) -> bool {
    can.is_changed()
        || scene.is_some_and(|s| s.is_changed())
        || lighting.is_some_and(|l| l.is_changed())
}

/// Takes up the drawn area's fires, or lets the last area's go.
fn follow(
    scene: Option<Res<SceneContent>>,
    lighting: Option<Res<LightingMode>>,
    can: Res<CanDraw>,
    mut now: ResMut<FiresNow>,
    mut replaced: ResMut<ReplacedEmitters>,
    mut lights: ResMut<FireLights>,
) {
    let enhanced = lighting.is_some_and(|mode| mode.enhanced());
    let scene = scene.as_deref().map(|scene| &scene.0);
    let fires = scene
        .filter(|_| enhanced && can.0)
        .and_then(|scene| scene.builds.shared::<AreaFires>());
    replaced.set(
        OWNER,
        fires
            .as_ref()
            .map_or_else(Default::default, |fires| fires.replaced.clone()),
    );
    let mut next = FiresNow::default();
    if let (Some(fires), Some(scene)) = (fires, scene) {
        let to_game = game_to_bevy().inverse();
        if let Some(sun) = scene.probes.sun {
            next.suns[0] = (to_game * sun.way.normalize_or_zero(), sun.colour);
        }
        if let Some((way, colour)) = scene.probes.sun2 {
            next.suns[1] = (to_game * way.normalize_or_zero(), colour);
        }
        if let Some(fog) = scene.fog.as_ref() {
            next.fog_colour = Vec3::from_array(fog.color).max(Vec3::ZERO).powf(2.2);
            next.fog_range = Vec2::new(fog.near, fog.far);
        }
        info!(
            "fires: {} volumes, suns {:?}",
            fires.volumes.len(),
            next.suns
        );
        next.fires = Some(fires);
    } else {
        lights.set_if_neq(FireLights::default());
    }
    *now = next;
}

/// Moves the fires' clock on and lets their light waver.
fn tick(
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    mut now: ResMut<FiresNow>,
    mut lights: ResMut<FireLights>,
) {
    let Some(fires) = now.fires.clone() else {
        return;
    };
    let clock = kjk_game::scene::animation_seconds(&time, &held);
    if now.clock != clock {
        now.clock = clock;
    }
    let to_bevy = game_to_bevy();
    lights.set_if_neq(FireLights(
        fires
            .glows
            .iter()
            .enumerate()
            .map(|(n, glow)| light(glow, to_bevy * glow.at, clock + n as f32 * 13.7))
            .collect(),
    ));
}

fn light(glow: &Glow, at: Vec3, clock: f32) -> GpuLight {
    GpuLight {
        position_radius: at.extend(glow.reach),
        color_multiplier: glow
            .colour
            .extend(glow.strength * (1.0 + glow.waver * waver(clock))),
        kind: UVec4::new(0, kjk_game::lights::LIGHT_DYNAMIC_ALL, LIGHT_COMBAT, 0),
        ..default()
    }
}

/// A fire's unsteady brightness, from -1 to 1. The shader has the same.
fn waver(t: f32) -> f32 {
    0.45 * (t * 7.3).sin() + 0.33 * (t * 12.1 + 1.7).sin() + 0.22 * (t * 21.7 + 0.6).sin()
}
