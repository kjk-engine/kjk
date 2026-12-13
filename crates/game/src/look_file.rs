//! An area's look file: `looks/<module>.toml` in a mod of the profile,
//! which a texture pack, a remaster or a kjk Studio project ships to tune
//! how its area is drawn. The latest mod in the load order that has the
//! file wins, whether it is a mod folder or a packed mod
//! (`Resolver::mod_file`). An area without one is drawn with the defaults.
//! The file is read once per area load, on the loader thread, and kept in
//! `LoadedScene::look`. Never read by `sim`.

use bevy::prelude::*;
use vfs::resolver::Resolver;

/// The look file of `module` from the profile's mods, when one has it. A
/// file that does not read or does not parse is reported and left out.
pub fn load(resolver: &Resolver, module: &str) -> Option<toml_edit::DocumentMut> {
    let module = module.trim().to_ascii_lowercase();
    if module.is_empty() {
        return None;
    }
    let relative = format!("looks/{module}.toml");
    let (name, bytes) = resolver.mod_file(&relative)?;
    let place = format!("mod/{name}/{relative}");
    let text = match bytes.and_then(|bytes| String::from_utf8(bytes).map_err(|e| e.to_string())) {
        Ok(text) => text,
        Err(error) => {
            warn!("look file {place}: {error}");
            return None;
        }
    };
    match text.parse() {
        Ok(document) => {
            info!("look file: {place}");
            Some(document)
        }
        Err(error) => {
            warn!("look file {place}: {error}");
            None
        }
    }
}

/// The number `key` holds in `table`, whether written as a float or as an
/// integer. A key that holds something else, or a number that is not
/// finite, is reported and left out.
pub fn number(table: &toml_edit::Table, key: &str) -> Option<f32> {
    let value = table.get(key)?.as_value().and_then(finite);
    if value.is_none() {
        warn!("look file: {key} is not a number, its default is kept");
    }
    value
}

/// Three numbers `key` holds in `table` as an array `[x, y, z]`, such as a
/// position. A key that holds anything else is reported and left out.
pub fn vec3(table: &toml_edit::Table, key: &str) -> Option<[f32; 3]> {
    let item = table.get(key)?;
    let value = item
        .as_array()
        .filter(|array| array.len() == 3)
        .and_then(|array| {
            Some([
                finite(array.get(0)?)?,
                finite(array.get(1)?)?,
                finite(array.get(2)?)?,
            ])
        });
    if value.is_none() {
        warn!("look file: {key} is not an array of three numbers, it is left out");
    }
    value
}

/// `value` as a finite number, whether written as a float or an integer.
fn finite(value: &toml_edit::Value) -> Option<f32> {
    value
        .as_float()
        .map(|value| value as f32)
        .or_else(|| value.as_integer().map(|value| value as f32))
        .filter(|value| value.is_finite())
}

/// Two numbers `key` holds in `table`, such as a wind.
pub fn vec2(table: &toml_edit::Table, key: &str) -> Option<[f32; 2]> {
    let array = table.get(key)?.as_array()?;
    let at = |index: usize| {
        let value = array.get(index)?;
        value
            .as_float()
            .map(|v| v as f32)
            .or_else(|| value.as_integer().map(|v| v as f32))
    };
    Some([at(0)?, at(1)?])
}

/// A count `key` holds in `table`.
fn count(table: &toml_edit::Table, key: &str) -> Option<i64> {
    table.get(key)?.as_integer()
}

/// One rising steam plume (`[[steam]]`), drawn only for the view.
#[derive(Clone, Debug)]
pub struct SteamPlume {
    /// Where it starts, in game coordinates, metres.
    pub pos: [f32; 3],
    /// How far its puffs spread, in metres.
    pub radius: f32,
    /// How high it rises, in metres.
    pub height: f32,
    /// How many puffs make the column.
    pub puffs: usize,
    /// The most a puff hides of what lies behind it, from 0 to 1.
    pub alpha: f32,
    pub tint: [f32; 3],
    /// How fast it rises, in metres a second.
    pub speed: f32,
}

/// One lane of far speeder traffic (`[[traffic]]`): glowing streaks that
/// circle an ellipse in the sky.
#[derive(Clone, Debug)]
pub struct TrafficLane {
    /// The ellipse's centre, in game coordinates, metres.
    pub center: [f32; 3],
    /// Its two radii, in metres.
    pub radius_x: f32,
    pub radius_y: f32,
    /// How many streaks circle it.
    pub count: usize,
    /// How fast they go, in metres a second. A negative speed turns the
    /// other way.
    pub speed: f32,
    /// A streak's length and width, in metres.
    pub length: f32,
    pub width: f32,
    pub tint: [f32; 3],
    pub alpha: f32,
}

/// One soft beam of lamp light in the air (`[[cone]]`), drawn as a glowing
/// card that turns to the camera.
#[derive(Clone, Debug)]
pub struct LightCone {
    /// The lamp, in game coordinates, metres.
    pub pos: [f32; 3],
    /// Where the beam points, in game coordinates.
    pub dir: [f32; 3],
    pub length: f32,
    pub top_radius: f32,
    pub bottom_radius: f32,
    pub tint: [f32; 3],
    pub alpha: f32,
    /// The fog grid draws this lamp's light in the air instead of the card
    /// (`fog_grid = true`), so the card is hidden while the grid runs.
    pub to_grid: bool,
}

/// The falling rain (`[rain]`, `rain_fall`), drawn only inside `zones`.
#[derive(Clone, Debug)]
pub struct RainConfig {
    /// The drops of the middle, near and far layers at a rain amount of 1
    /// (`count`, `near_count` and `far_count`).
    pub per_amount: [usize; 3],
    /// The drops of the middle layer, the near layer and the far haze at
    /// the look file's own rain (`AreaLook::rain_intensity`).
    pub count: usize,
    pub near_count: usize,
    pub far_count: usize,
    /// Half the middle layer's width round the camera, and its height, in
    /// metres.
    pub radius: f32,
    pub height: f32,
    pub speed: f32,
    /// The wind, in game coordinates `(x, y)`, metres a second.
    pub wind: [f32; 2],
    /// How long a streak lasts on the screen, in seconds.
    pub streak: f32,
    /// A middle-layer drop's width, in metres.
    pub width: f32,
    pub alpha: f32,
    pub tint: [f32; 3],
    /// The light every drop has, lit or not.
    pub ambient: [f32; 3],
    /// How strongly the area's lamps and the light cones light the drops.
    pub light_gain: f32,
    pub cone_gain: f32,
    /// How bright the far haze of rain is against the middle layer.
    pub haze: f32,
    /// How the drops take their light from what is round them.
    pub lit: crate::rain_fall::RainLit,
    /// The boxes, in game coordinates (`[[rain_zone]]`'s `min` and `max`),
    /// where rain falls.
    pub zones: Vec<([f32; 3], [f32; 3])>,
}

/// What an area's look file sets for its air and weather: its fog, its
/// rain, puddles and wet surfaces, its steam, traffic and light beams, its
/// fog grid and its sky haze. An area without a look file has none of it.
#[derive(Clone, Debug, Default)]
pub struct AreaLook {
    /// The distance fog's colour and distances, over the area file's.
    pub fog_color: Option<[f32; 3]>,
    pub fog_near: Option<f32>,
    pub fog_far: Option<f32>,
    /// How dense the fog is that fills low ground, such as a pit, and the
    /// height in Bevy's Y, metres, where it starts. 0 without such fog.
    pub height_fog_density: f32,
    pub height_fog_floor_y: f32,
    /// How much of the floor under open sky the puddles cover, from 0 to 1,
    /// at the look file's own rain.
    pub water_amount: f32,
    /// How rain wets every surface under it: x how wet, from 0 (dry) to 1,
    /// y the share of its colour the most porous surface keeps, z how
    /// bright the lights' highlights on the water film are, w how strongly
    /// water runs down walls and hulls in streaks. x is 1 when the look has
    /// rain and 0 otherwise, unless `wetness` sets it.
    pub wet: Vec4,
    /// The rain the look file is tuned for (`[rain]`'s `rain_intensity`),
    /// from 0 (stopped) to 1 (a downpour). 1 when unset. The counts of the
    /// rain, `wet` and `water_amount` are made for it, and the weather
    /// (`weather_air`) scales them from there.
    pub rain_intensity: f32,
    pub steam: Vec<SteamPlume>,
    pub traffic: Vec<TrafficLane>,
    pub cones: Vec<LightCone>,
    pub rain: Option<RainConfig>,
    /// The fog grid's tuning (`[fog_grid]`), which turns the grid on in the
    /// area when `KJK_FOG_GRID` is `auto`.
    pub fog_grid: Option<crate::fog_grid::FogGridLook>,
    /// The sky's light in the far haze (`[sky_haze]`).
    pub sky_haze: Option<crate::sky_haze::SkyHazeLook>,
}

impl AreaLook {
    /// How much rain falls against the look file's drop counts and splash
    /// rate: 1 at an intensity of 0.6 (heavy rain), 2.5 at 1 (a downpour)
    /// and 0.2 at 0.25 (light rain).
    pub fn rain_amount(&self) -> f32 {
        2.5 * self.rain_intensity.powf(1.8)
    }
}

/// The air and weather that `module`'s look file sets, when it has one.
pub fn area(module: &str) -> Option<AreaLook> {
    let document = load(module)?;
    Some(area_of(document.as_table()))
}

/// The air and weather that a look file's `table` sets.
pub fn area_of(table: &toml_edit::Table) -> AreaLook {
    let get = |key: &str| number(table, key);
    let rain_table = table.get("rain").and_then(|v| v.as_table());
    let mut look = AreaLook {
        fog_color: vec3(table, "fog_color"),
        fog_near: get("fog_near"),
        fog_far: get("fog_far"),
        height_fog_density: get("height_fog_density").unwrap_or(0.0).max(0.0),
        height_fog_floor_y: get("height_fog_floor_y").unwrap_or(9.6),
        water_amount: get("water_amount").unwrap_or(0.0).clamp(0.0, 1.0),
        wet: Vec4::new(
            get("wetness")
                .unwrap_or(if rain_table.is_some() { 1.0 } else { 0.0 })
                .clamp(0.0, 1.0),
            get("wet_darken").unwrap_or(0.40).clamp(0.1, 1.0),
            get("wet_highlight").unwrap_or(4.0).clamp(0.0, 16.0),
            get("wet_streaks").unwrap_or(1.0).clamp(0.0, 2.0),
        ),
        rain_intensity: rain_table
            .and_then(|rain| number(rain, "rain_intensity"))
            .unwrap_or(1.0)
            .clamp(0.0, 1.0),
        fog_grid: crate::fog_grid::parse_look(table),
        sky_haze: crate::sky_haze::parse_look(table),
        ..AreaLook::default()
    };
    let tables = |key: &str| {
        table
            .get(key)
            .and_then(|v| v.as_array_of_tables())
            .into_iter()
            .flat_map(|array| array.iter())
    };
    for entry in tables("steam") {
        let Some(pos) = vec3(entry, "pos") else {
            continue;
        };
        look.steam.push(SteamPlume {
            pos,
            radius: number(entry, "radius").unwrap_or(2.8).max(0.3),
            height: number(entry, "height").unwrap_or(11.0).max(1.0),
            puffs: count(entry, "puffs").map_or(10, |n| n.clamp(2, 32) as usize),
            alpha: number(entry, "alpha").unwrap_or(0.18).clamp(0.01, 0.9),
            tint: vec3(entry, "tint").unwrap_or([0.78, 0.82, 0.84]),
            speed: number(entry, "speed").unwrap_or(0.85).max(0.05),
        });
    }
    for entry in tables("traffic") {
        let Some(center) = vec3(entry, "center") else {
            continue;
        };
        let radius = number(entry, "radius").unwrap_or(280.0).max(40.0);
        look.traffic.push(TrafficLane {
            center,
            radius_x: number(entry, "radius_x").unwrap_or(radius).max(40.0),
            radius_y: number(entry, "radius_y").unwrap_or(radius).max(40.0),
            count: count(entry, "count").map_or(10, |n| n.clamp(1, 64) as usize),
            speed: number(entry, "speed").unwrap_or(55.0),
            length: number(entry, "length").unwrap_or(22.0).max(2.0),
            width: number(entry, "width").unwrap_or(1.5).max(0.2),
            tint: vec3(entry, "tint").unwrap_or([1.0, 0.78, 0.45]),
            alpha: number(entry, "alpha").unwrap_or(0.95).clamp(0.05, 4.0),
        });
    }
    for entry in tables("cone") {
        let Some(pos) = vec3(entry, "pos") else {
            continue;
        };
        look.cones.push(LightCone {
            pos,
            dir: vec3(entry, "dir").unwrap_or([0.0, 0.0, -1.0]),
            length: number(entry, "length").unwrap_or(8.0).max(0.5),
            top_radius: number(entry, "top_radius").unwrap_or(0.35).max(0.05),
            bottom_radius: number(entry, "bottom_radius").unwrap_or(2.6).max(0.1),
            tint: vec3(entry, "tint").unwrap_or([0.85, 0.90, 0.96]),
            alpha: number(entry, "alpha").unwrap_or(0.07).clamp(0.005, 0.6),
            to_grid: entry
                .get("fog_grid")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        });
    }
    if let Some(rain) = rain_table {
        look.rain = rain_config(table, rain);
    }
    let amount = look.rain_amount();
    if let Some(rain) = look.rain.as_mut() {
        let scaled = |n: usize| (n as f32 * amount).round() as usize;
        rain.count = scaled(rain.count);
        rain.near_count = scaled(rain.near_count);
        rain.far_count = scaled(rain.far_count);
        // Surfaces are soaked well before a downpour, and puddles fill up
        // to heavy rain and spread only a little past it.
        look.wet.x *= (0.25 + amount).min(1.0);
        let fill = 0.4 + 0.6 * amount.min(1.0) + 0.1 * (amount - 1.0).max(0.0);
        look.water_amount = (look.water_amount * fill).min(1.0);
    }
    look
}

/// The falling rain of a look file whose `[rain]` table is `rain`, or none
/// when its `count` is 0.
fn rain_config(table: &toml_edit::Table, rain: &toml_edit::Table) -> Option<RainConfig> {
    let drops = |key: &str, default: usize| {
        count(rain, key).map_or(default, |n| n.clamp(0, 200_000) as usize)
    };
    let count = drops("count", 16_000);
    if count == 0 {
        return None;
    }
    let get = |key: &str| number(rain, key);
    let zones = table
        .get("rain_zone")
        .and_then(|v| v.as_array_of_tables())
        .into_iter()
        .flat_map(|array| array.iter())
        .filter_map(|zone| Some((vec3(zone, "min")?, vec3(zone, "max")?)))
        .collect();
    // The weather profile's wind (`weather_air`) is the rain's too.
    let wind = table
        .get("weather")
        .and_then(|v| v.as_table())
        .and_then(|weather| vec2(weather, "wind"))
        .or_else(|| vec2(rain, "wind"))
        .unwrap_or([1.4, 0.8]);
    let base = crate::rain_fall::RainLit::default();
    let lit = |key: &str, default: f32| get(key).unwrap_or(default).max(0.0);
    let (near_count, far_count) = (drops("near_count", 1_500), drops("far_count", 8_000));
    Some(RainConfig {
        per_amount: [count, near_count, far_count],
        count,
        near_count,
        far_count,
        radius: get("radius").unwrap_or(16.0).max(4.0),
        height: get("height").unwrap_or(24.0).max(4.0),
        speed: get("speed").unwrap_or(15.0).max(2.0),
        wind,
        streak: get("streak").unwrap_or(1.0 / 30.0).clamp(0.002, 0.2),
        width: get("width").unwrap_or(0.004).clamp(0.0005, 0.05),
        alpha: get("alpha").unwrap_or(0.18).clamp(0.0, 20.0),
        tint: vec3(rain, "tint").unwrap_or([0.65, 0.78, 0.86]),
        ambient: vec3(rain, "ambient").unwrap_or([0.02, 0.022, 0.026]),
        light_gain: get("light_gain").unwrap_or(1.0).max(0.0),
        cone_gain: get("cone_gain").unwrap_or(1.0).max(0.0),
        haze: get("haze").unwrap_or(10.0).max(0.0),
        lit: crate::rain_fall::RainLit {
            surround: lit("surround", base.surround),
            reach: lit("surround_reach", base.reach),
            behind_m: lit("surround_behind", base.behind_m).max(0.1),
            cap: lit("surround_cap", base.cap),
            near_share: lit("surround_near", base.near_share),
            far_share: lit("surround_far", base.far_share),
            floor_share: lit("surround_floor", base.floor_share),
            light_falloff: lit("light_falloff", base.light_falloff),
            near_gain: lit("near_gain", base.near_gain),
            near_width: lit("near_width", base.near_width).max(0.1),
            grid_gain: lit("grid_light", base.grid_gain),
            grid_surround: lit("grid_surround", base.grid_surround).clamp(0.0, 1.0),
        },
        zones,
    })
}
