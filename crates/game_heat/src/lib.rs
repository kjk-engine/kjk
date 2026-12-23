//! The hot air of an area (`docs/WEATHER-AND-FOG.md`, "Heat"). Where the view
//! passes low over sunlit ground, the picture behind it wavers.
//!
//! The `[heat]` table of an area's look file switches it on, under Enhanced
//! lighting. While the area loads, `map` works out where its ground lies and
//! how much sun each part of it gets. `pass` then bends the finished picture,
//! before the interface is laid over it. An area without the table runs no
//! pass and holds no memory.

use std::any::Any;
use std::sync::Arc;

use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use kjk_game::area_builds::AreaBuilder;
use kjk_game::area_wind::AreaWind;
use kjk_game::look_file::{Look, number};
use kjk_game::rolloff::LightingMode;
use kjk_game::scene::{SceneContent, animation_seconds, game_to_bevy};
use kjk_game::viewer::LoadedScene;

mod map;
mod pass;

use map::HeatMap;

pub const SHADERS: &[kjk_game::shader_checks::SystemShader] =
    &[kjk_game::system_shader!("heat.wesl")];

pub const SYSTEM: kjk_game::systems::SystemCrate = kjk_game::systems::SystemCrate {
    name: "heat",
    plugin: |app| {
        app.add_plugins(HeatPlugin);
    },
    shaders: SHADERS,
    area_builders: &[AreaBuilder {
        name: "heat",
        after: &[],
        build,
    }],
    vertex_attributes: &[],
    probes: &[],
};

/// What an area's hot air is made from while the area loads.
struct AreaHeat {
    map: HeatMap,
    wind: AreaWind,
}

/// The numbers of the `[heat]` table.
#[derive(Clone, Copy, Debug, Default)]
struct HeatLook {
    /// How many times the usual exaggeration.
    strength: f32,
    /// How many degrees hotter sunlit ground is than the air.
    hotter_by: f32,
    /// How high the hot air stands. It thins out by this height.
    height_m: f32,
    /// How wide a wave is 20 m away.
    wave_m: f32,
    /// Nothing bends nearer than this.
    start_m: f32,
    /// How many times its true angle the mirage's critical angle is.
    mirage: f32,
}

/// How many degrees hotter than the air a desert's ground is at noon.
const DESERT_NOON: f32 = 25.0;

impl HeatLook {
    fn of(table: &toml_edit::Table) -> HeatLook {
        let set = |key: &str, usual: f32, least: f32, most: f32| {
            number(table, key).unwrap_or(usual).clamp(least, most)
        };
        HeatLook {
            strength: set("strength", 1.0, 0.0, 4.0),
            hotter_by: set("hotter_by", DESERT_NOON, 0.0, 60.0),
            height_m: set("height_m", 1.5, 0.2, 10.0),
            wave_m: set("wave_m", 1.1, 0.1, 10.0),
            start_m: set("start_m", 8.0, 2.0, 200.0),
            mirage: set("mirage", 1.0, 0.0, 20.0),
        }
    }

    /// How much hotter the ground is than a desert's at noon, as a factor.
    fn warmth(&self) -> f32 {
        self.hotter_by / DESERT_NOON
    }

    /// The steepest view, in radians, that hot ground still mirrors: the
    /// square root of twice the change of the air's refractive index, which
    /// is 0.8 millionths a degree in hot air at sea level.
    fn critical_angle(&self) -> f32 {
        (2.0 * 0.8e-6 * self.hotter_by).sqrt() * self.mirage
    }
}

fn build(scene: &LoadedScene, _: vfs::Game) -> Option<Arc<dyn Any + Send + Sync>> {
    let look = scene.look.as_deref()?;
    look.heat()?;
    let started = std::time::Instant::now();
    let rooms =
        match distance::area::rooms(&scene.rooms, &scene.models, &scene.area_data, &|_| None) {
            Ok(rooms) => rooms,
            Err(why) => {
                warn!("heat: {why}");
                return None;
            }
        };
    let to_game = game_to_bevy().inverse();
    let suns: Vec<(Vec3, f32)> = (scene.sky.suns().iter())
        .map(|sun| {
            let bright = sun.colour.dot(Vec3::new(0.2126, 0.7152, 0.0722));
            (to_game * sun.way.normalize_or_zero(), bright)
        })
        .collect();
    if suns.is_empty() {
        warn!("heat: the area has no sun that warms its ground");
        return None;
    }
    let map = HeatMap::of(&rooms, &look.sky_rooms, &suns)?;
    info!(
        "heat: a map of {} x {} m in {} ms",
        map.size.x,
        map.size.y,
        started.elapsed().as_millis()
    );
    Some(Arc::new(AreaHeat {
        map,
        wind: AreaWind::of(scene),
    }))
}

/// The hot air drawn now.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
struct HeatNow {
    heat: Option<Arc<AreaHeat>>,
    look: HeatLook,
    seconds: f32,
    /// A multiple of the look file's strength.
    more: f32,
    debug: bool,
}

struct HeatPlugin;

impl Plugin for HeatPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HeatNow>()
            .add_plugins(ExtractResourcePlugin::<HeatNow>::default())
            .add_systems(Update, follow.after(kjk_game::scene::SceneSpawn));
        pass::add(app);
    }
}

/// Takes the shown area's hot air and the clock. The numbers come from the
/// look file as it is now, so kjk Studio changes them in the drawn scene.
/// `KJK_HEAT` is a multiple of the strength, or `off`, and `KJK_HEAT_DEBUG=1`
/// shows how much heat each place of the picture is seen through.
fn follow(
    scene: Option<Res<SceneContent>>,
    lighting: Option<Res<LightingMode>>,
    visual: Option<Res<kjk_game::visual_settings::VisualSettings>>,
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    mut read: Local<Option<(Arc<Look>, HeatLook)>>,
    mut made: Local<Option<(String, Option<Arc<AreaHeat>>)>>,
    mut now: ResMut<HeatNow>,
) {
    let more = match kjk_game::live_env::var("KJK_HEAT").as_deref() {
        Some("off") => 0.0,
        Some(value) => value.parse().unwrap_or(1.0),
        None => 1.0,
    };
    let wanted = lighting.is_some_and(|mode| mode.enhanced())
        && kjk_game::visual_settings::active(visual.as_deref()).heat_haze
        && more > 0.0;
    let next = scene.filter(|_| wanted).and_then(|scene| {
        let look = scene.0.look.as_ref()?;
        look.heat()?;
        let heat = scene.0.builds.shared::<AreaHeat>().or_else(|| {
            // kjk Studio gave the drawn area its first `[heat]` table.
            if (made.as_ref()).is_none_or(|(area, _)| *area != scene.0.name) {
                let heat = build(&scene.0, vfs::Game::Kotor1).and_then(|heat| heat.downcast().ok());
                *made = Some((scene.0.name.clone(), heat));
            }
            made.as_ref()?.1.clone()
        })?;
        if !(read.as_ref()).is_some_and(|(of, _)| Arc::ptr_eq(of, look)) {
            *read = Some((look.clone(), HeatLook::of(look.heat()?)));
        }
        let look = read.as_ref()?.1;
        (look.strength > 0.0 && look.hotter_by > 0.0).then_some((heat, look))
    });
    let Some((heat, look)) = next else {
        if now.heat.is_some() {
            *now = HeatNow::default();
        }
        return;
    };
    *now = HeatNow {
        heat: Some(heat),
        look,
        seconds: animation_seconds(&time, &held),
        more,
        debug: kjk_game::live_env::var("KJK_HEAT_DEBUG").is_some(),
    };
}
