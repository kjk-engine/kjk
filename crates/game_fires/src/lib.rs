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

use game_render::warmup::WarmupMesh;
use game_render::water_falls::ReplacedEmitters;
use kjk_game::area_builds::AreaBuilder;
use kjk_game::fire_glow::Glow;
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::light_mode;
use kjk_game::lights::{GpuLight, LIGHT_COMBAT};
use kjk_game::render_options::RayQueries;
use kjk_game::rolloff::LightingMode;
use kjk_game::scene::{FireLights, LampFlicker, SceneContent, SceneEntity, game_to_bevy};
use kjk_game::sky_now::{Reader, SkyNow};
use kjk_game::viewer::LoadedScene;

mod draw;
mod file;

use file::{AreaFires, Place};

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
    places: Vec<Place>,
    glows: Vec<Glow>,
    /// Whether the fitted lights draw the lamps among `glows`, and whether
    /// they do while rays are traced.
    lamps_fitted: bool,
    lamps_traced: bool,
    clock: f32,
    /// The area's wind in Bevy space, metres a second.
    wind: Vec3,
    /// The way toward each sun and its colour, in the area's own space.
    suns: [(Vec3, Vec3); 2],
    fog_colour: Vec3,
    /// Where the distance fog starts and where it is whole, or zero.
    fog_range: Vec2,
    /// `low_most` of the haze that the area shares with the land beyond it
    /// (`distance_file::Haze`). `fog_range` then holds its other two numbers.
    haze_most: f32,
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
            .init_resource::<LampFlicker>()
            .init_resource::<ReplacedEmitters>()
            .add_plugins(ExtractResourcePlugin::<FiresNow>::default())
            .add_systems(
                Update,
                (
                    follow.after(kjk_game::scene::SceneSpawn).run_if(changed),
                    tick,
                    hang_air.before(kjk_game::pipelines::WarmupStart),
                    face,
                )
                    .chain(),
            );
        #[cfg(feature = "disk-shaders")]
        app.add_systems(
            Update,
            follow_file
                .before(tick)
                .run_if(bevy::time::common_conditions::on_real_timer(
                    std::time::Duration::from_millis(500),
                )),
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
    (mut lights, mut flicker): (ResMut<FireLights>, ResMut<LampFlicker>),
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
        if let Some(fog) = scene.fog.as_ref() {
            next.fog_colour = Vec3::from_array(fog.color);
            next.fog_range = Vec2::new(fog.near, fog.far);
            if let Some(haze) = fog.haze {
                next.haze_most = haze.low_most;
                next.fog_range = Vec2::new(haze.low_m, haze.thin_m);
            }
        }
        info!(
            "fires: {} places of {} volumes",
            fires.places.len(),
            fires.volumes.len()
        );
        if let Some(wind) = scene
            .look
            .as_deref()
            .and_then(|look| look.table.get("weather"))
            .and_then(|weather| weather.as_table())
            .and_then(|weather| kjk_game::look_file::vec2(weather, "wind"))
        {
            next.wind = game_to_bevy() * Vec3::new(wind[0], wind[1], 0.0);
        }
        next.places = fires.places.clone();
        next.glows = fires.glows.clone();
        next.lamps_fitted = scene.lit && light_mode::wanted_in_mode(scene.lighting_mode);
        next.lamps_traced =
            scene.lit && light_mode::wanted_in_rt_mode(scene.lighting_mode, scene.baked);
        next.fires = Some(fires);
    } else {
        lights.set_if_neq(FireLights::default());
        flicker.set_if_neq(LampFlicker::default());
    }
    *now = next;
}

/// Takes up the looks and lights of the fires file again when it is saved.
/// Only a development build does.
#[cfg(feature = "disk-shaders")]
fn follow_file(mut now: ResMut<FiresNow>, mut seen: Local<Option<std::time::SystemTime>>) {
    let Some(fires) = now.fires.clone() else {
        *seen = None;
        return;
    };
    let Some(path) = fires.path.as_ref() else {
        return;
    };
    let saved = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    if *seen == saved {
        return;
    }
    if seen.is_some() {
        let read = std::fs::read_to_string(path).map_err(|e| e.to_string());
        match read.and_then(|text| file::again(&text, &fires)) {
            Ok((places, glows)) => {
                info!("fires: the file's looks are taken up again");
                now.places = places;
                now.glows = glows;
            }
            Err(why) => warn!("fires: {why}"),
        }
    }
    *seen = saved;
}

/// Moves the fires' clock on and lets their light waver.
fn tick(
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    sky: Res<SkyNow>,
    rays: Option<Res<RayQueries>>,
    mut now: ResMut<FiresNow>,
    (mut lights, mut flicker): (ResMut<FireLights>, ResMut<LampFlicker>),
) {
    if now.fires.is_none() {
        return;
    }
    let to_game = game_to_bevy().inverse();
    let suns = sky.suns(Reader::Fires);
    let suns = [suns.first, suns.second].map(|sun| {
        sun.map_or((Vec3::ZERO, Vec3::ZERO), |sun| {
            (to_game * sun.way.normalize_or_zero(), sun.colour)
        })
    });
    if now.suns != suns {
        now.suns = suns;
    }
    let clock = kjk_game::scene::animation_seconds(&time, &held);
    if now.clock != clock {
        now.clock = clock;
    }
    let to_bevy = game_to_bevy();
    let traced = rays.is_some_and(|rays| rays.traced);
    let fitted = now.lamps_fitted || now.lamps_traced && traced;
    lights.set_if_neq(FireLights(
        now.glows
            .iter()
            .enumerate()
            .filter(|(_, glow)| !(glow.fitted && fitted))
            .map(|(n, glow)| light(glow, to_bevy * glow.at, clock + n as f32 * APART))
            .collect(),
    ));
    let flickers = [0.0, 1.0, 2.0, 3.0].map(|n| (waver(clock + n * APART) * 127.0) as i8 as u8);
    flicker.set_if_neq(LampFlicker(if fitted {
        u32::from_le_bytes(flickers)
    } else {
        0
    }));
}

/// The hot air over a fire, a card that `face` turns to the camera. What it
/// bends is the scene behind it, not itself, so it shows no card.
#[derive(Component)]
struct HotAir;

/// Hangs the hot air over the fires drawn now.
fn hang_air(
    now: Res<FiresNow>,
    hung: Query<Entity, With<HotAir>>,
    mut hung_for: Local<Option<Arc<AreaFires>>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<HeatHazeMaterial>>,
    mut commands: Commands,
) {
    let same = match (&now.fires, &*hung_for) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) && hung.iter().count() == a.shimmers.len(),
        (None, None) => true,
        _ => false,
    };
    if same {
        return;
    }
    for entity in &hung {
        commands.entity(entity).despawn();
    }
    hung_for.clone_from(&now.fires);
    let Some(fires) = &now.fires else {
        return;
    };
    let material = materials.add(HeatHazeMaterial::over_fire());
    for air in &fires.shimmers {
        let middle = game_to_bevy() * air.at + Vec3::Y * air.height * 0.5;
        commands.spawn((
            Mesh3d(meshes.add(Rectangle::new(air.width, air.height))),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(middle),
            bevy::light::NotShadowCaster,
            SceneEntity,
            WarmupMesh(&["heat_haze"]),
            HotAir,
        ));
    }
}

/// Turns the hot air's cards to the camera, upright.
fn face(
    cameras: Query<&Transform, (SceneCamera, Without<HotAir>)>,
    mut cards: Query<&mut Transform, With<HotAir>>,
) {
    let Some(eye) = cameras.iter().next().map(|t| t.translation) else {
        return;
    };
    for mut card in &mut cards {
        let away = (eye - card.translation) * Vec3::new(1.0, 0.0, 1.0);
        let turned = Quat::from_rotation_y(away.x.atan2(away.z));
        if card.rotation.angle_between(turned) > 0.002 {
            card.rotation = turned;
        }
    }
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

/// How far apart the clocks of two lights are (seconds), so that they do not
/// flicker as one.
const APART: f32 = 13.7;

/// A fire's unsteady brightness, from -1 to 1. The shader has the same.
fn waver(t: f32) -> f32 {
    0.45 * (t * 7.3).sin() + 0.33 * (t * 12.1 + 1.7).sin() + 0.22 * (t * 21.7 + 0.6).sin()
}
