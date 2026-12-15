//! An area's look file: `looks/<module>.toml` in a mod of the profile,
//! which a texture pack, a remaster or a kjk Studio project ships to tune
//! how its area is drawn. The latest mod in the load order that has the
//! file wins, whether it is a mod folder or a packed mod
//! (`Resolver::mod_file`). An area without one is drawn with the defaults.
//! Texture packs tune their maps in it (`material_maps`), and the area its
//! air and weather (`AreaLook`). The file is read once, on the loader
//! thread, when its area loads (`Look::read`), and every part of the game
//! reads it from the loaded scene (`viewer::LoadedScene::look`). Never read
//! by `sim`.

use std::sync::Arc;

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

/// The keys and tables of a look file that give its area air or weather.
/// A file with none of them, such as one that tunes only texture maps
/// (`docs/TEXTURE-MAPS.md`), leaves the area's air and weather alone.
const WEATHER_KEYS: [&str; 18] = [
    "fog_color",
    "fog_colour",
    "fog_near",
    "fog_far",
    "height_fog_density",
    "water_amount",
    "wetness",
    "rain",
    "rain_zone",
    "rain_splashes",
    "rain_runoff",
    "weather",
    "fog_grid",
    "beam",
    "sky_haze",
    "steam",
    "traffic",
    "cone",
];

/// An area's look file, read and parsed once when its area loads.
#[derive(Debug)]
pub struct Look {
    /// The file's whole table, which each part of the game reads its own
    /// keys from.
    pub table: toml_edit::Table,
    /// Its air and weather, or none when it sets no key of them
    /// (`WEATHER_KEYS`).
    pub area: Option<AreaLook>,
    /// The camera's far plane in the area, in metres (`view_far`), for a
    /// sky that stands farther than Bevy's 1,000 m. None keeps 1,000 m.
    pub view_far: Option<f32>,
    /// The visual settings it tunes for the area (`VisualSettings::in_area`).
    pub visual: crate::visual_settings::AreaVisual,
}

impl Look {
    /// The look file of `module` from the profile's mods, read and parsed,
    /// when one has it.
    pub fn read(resolver: &Resolver, module: &str) -> Option<Arc<Look>> {
        let table = load(resolver, module)?.as_table().clone();
        Some(Arc::new(Look::of(table)))
    }

    /// The look of a file whose text is `text`, or why it does not parse.
    pub fn parse(text: &str) -> Result<Look, String> {
        let document: toml_edit::DocumentMut = text.parse().map_err(|error| format!("{error}"))?;
        Ok(Look::of(document.as_table().clone()))
    }

    /// The look of a file whose table is `table`.
    pub fn of(table: toml_edit::Table) -> Look {
        // A `[rain]` table with no drops (`count = 0`) turns nothing on.
        let area = Some(area_of(&table)).filter(|area| {
            area.rain.is_some()
                || WEATHER_KEYS
                    .iter()
                    .any(|key| *key != "rain" && table.contains_key(key))
        });
        let view_far = number(&table, "view_far").map(|far| far.clamp(100.0, 20_000.0));
        let visual = crate::visual_settings::AreaVisual::of_table(&table);
        Look {
            table,
            area,
            view_far,
            visual,
        }
    }

    /// Its air and weather, when it sets them.
    pub fn area(look: Option<&Look>) -> Option<&AreaLook> {
        look?.area.as_ref()
    }

    /// Whether it has rain (`[rain]` with drops), which the falling rain
    /// and the runoff need. Their material plugins are added only for a
    /// profile with such a file (`profile_has_rain`).
    pub fn has_rain(&self) -> bool {
        self.area.as_ref().is_some_and(|area| area.rain.is_some())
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
pub(crate) fn finite(value: &toml_edit::Value) -> Option<f32> {
    value
        .as_float()
        .map(|value| value as f32)
        .or_else(|| value.as_integer().map(|value| value as f32))
        .filter(|value| value.is_finite())
}

/// Two numbers `key` holds in `table`, such as a wind.
pub fn vec2(table: &toml_edit::Table, key: &str) -> Option<[f32; 2]> {
    let array = table.get(key)?.as_array()?;
    let at = |index: usize| finite(array.get(index)?);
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

impl LightCone {
    /// The cone in Bevy space, as the rain and its runoff take it: its
    /// apex, its unit way, its length, the cosine of its half angle, and
    /// its colour.
    pub fn in_bevy(&self) -> (Vec3, Vec3, f32, f32, Vec3) {
        let to_bevy = crate::scene::game_to_bevy();
        let at = to_bevy * Vec3::from_array(self.pos);
        let way = (to_bevy * Vec3::from_array(self.dir)).normalize_or(Vec3::NEG_Y);
        let half_angle = ((self.bottom_radius - self.top_radius) / self.length).atan();
        let colour = Vec3::from_array(self.tint) * (self.alpha / 0.1);
        (at, way, self.length, half_angle.cos(), colour)
    }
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
    /// Where the fog of low ground gives way to a thinner fog over the far
    /// sky, in metres from the camera: it starts at x and is whole at y,
    /// and z is the most fog the far sky keeps. All 0 without such a sky
    /// (`sky_fog_start`, `sky_fog_end` and `sky_fog_most`).
    pub sky_fog: Vec3,
    /// How far above or below `height_fog_floor_y` puddles still form, in
    /// metres, with the fog of low ground. 0 lets them form at any height
    /// (`puddle_band`).
    pub puddle_band: f32,
    /// The least roughness of a room's floor where no puddle lies, so the
    /// floor between the puddles asks for no reflection. 0 keeps every
    /// floor's own roughness (`dry_floor_roughness`).
    pub dry_floor_roughness: f32,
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
    /// area unless `KJK_FOG_GRID` is `off`.
    pub fog_grid: Option<crate::fog_grid::FogGridLook>,
    /// The sky's light in the far haze (`[sky_haze]`).
    pub sky_haze: Option<crate::sky_haze::SkyHazeLook>,
}

impl RainConfig {
    /// The rain's boxes in Bevy space, each as its lowest and its highest
    /// corner.
    pub fn zones_in_bevy(&self) -> Vec<(Vec3, Vec3)> {
        let to_bevy = crate::scene::game_to_bevy();
        self.zones
            .iter()
            .map(|(min, max)| {
                let a = to_bevy * Vec3::from_array(*min);
                let b = to_bevy * Vec3::from_array(*max);
                (a.min(b), a.max(b))
            })
            .collect()
    }
}

impl AreaLook {
    /// How much rain falls against the look file's drop counts and splash
    /// rate: 1 at an intensity of 0.6 (heavy rain), 2.5 at 1 (a downpour)
    /// and 0.2 at 0.25 (light rain).
    pub fn rain_amount(&self) -> f32 {
        rain_amount(self.rain_intensity)
    }
}

/// How much rain falls at intensity `r`, from 0 (stopped) to 1 (a
/// downpour), against a look file's drop counts and splash rate: 1 at 0.6
/// (heavy rain), 2.5 at 1 and 0.2 at 0.25 (light rain).
pub fn rain_amount(r: f32) -> f32 {
    2.5 * r.max(0.0).powf(1.8)
}

/// How wet surfaces are at rain amount `amount`, against fully wet.
/// Surfaces are soaked well before a downpour, and dry when no rain falls.
pub fn wet_share(amount: f32) -> f32 {
    (0.25 + amount).min(1.0) * (amount / 0.05).clamp(0.0, 1.0)
}

/// How full the puddles are at rain amount `amount`, against the look
/// file's `water_amount`. They fill up to heavy rain and spread only a
/// little past it.
pub fn puddle_fill(amount: f32) -> f32 {
    0.4 + 0.6 * amount.min(1.0) + 0.1 * (amount - 1.0).max(0.0)
}

/// The air and weather that a look file's `table` sets.
pub fn area_of(table: &toml_edit::Table) -> AreaLook {
    let get = |key: &str| number(table, key);
    let rain = table
        .get("rain")
        .and_then(|v| v.as_table())
        .and_then(|rain| Some((rain, rain_config(table, rain)?)));
    let mut look = AreaLook {
        fog_color: vec3(table, "fog_color").or_else(|| vec3(table, "fog_colour")),
        fog_near: get("fog_near"),
        fog_far: get("fog_far"),
        height_fog_density: get("height_fog_density").unwrap_or(0.0).max(0.0),
        height_fog_floor_y: get("height_fog_floor_y").unwrap_or(0.0),
        sky_fog: match (get("sky_fog_start"), get("sky_fog_end")) {
            (Some(start), Some(end)) if end > start && start > 0.0 => Vec3::new(
                start,
                end,
                get("sky_fog_most").unwrap_or(1.0).clamp(0.0, 1.0),
            ),
            _ => Vec3::ZERO,
        },
        puddle_band: get("puddle_band").unwrap_or(0.0).max(0.0),
        dry_floor_roughness: get("dry_floor_roughness").unwrap_or(0.0).clamp(0.0, 1.0),
        water_amount: get("water_amount").unwrap_or(0.0).clamp(0.0, 1.0),
        wet: Vec4::new(
            get("wetness")
                .unwrap_or(if rain.is_some() { 1.0 } else { 0.0 })
                .clamp(0.0, 1.0),
            get("wet_darken").unwrap_or(0.40).clamp(0.1, 1.0),
            get("wet_highlight").unwrap_or(4.0).clamp(0.0, 16.0),
            get("wet_streaks").unwrap_or(1.0).clamp(0.0, 2.0),
        ),
        rain_intensity: rain
            .as_ref()
            .and_then(|(rain, _)| number(rain, "rain_intensity"))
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
    look.rain = rain.map(|(_, config)| config);
    // The fog grid works out the light of the drops in the air only for
    // rain that takes it.
    if let Some(grid) = look.fog_grid.as_mut() {
        grid.drops = look.rain.as_ref().is_some_and(|rain| rain.lit.from_grid);
    }
    let amount = look.rain_amount();
    if let Some(rain) = look.rain.as_mut() {
        let scaled = |n: usize| (n as f32 * amount).round() as usize;
        rain.count = scaled(rain.count);
        rain.near_count = scaled(rain.near_count);
        rain.far_count = scaled(rain.far_count);
        look.wet.x *= wet_share(amount);
        look.water_amount = (look.water_amount * puddle_fill(amount)).min(1.0);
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
            from_grid: rain.get("light").and_then(|v| v.as_str()).map(str::trim) != Some("screen"),
        },
        zones,
    })
}

/// Whether an enabled mod of `loaded` holds a look file
/// (`looks/<module>.toml`) with rain (`Look::has_rain`), whether it is a mod
/// folder or a packed mod. A look file that only tunes texture maps does
/// not count. A packed mod is read from the profile's opened sources, never
/// from disk again. The game asks this once when it starts
/// (`atmosphere::rain_materials_wanted`), and a profile has only a few look
/// files to parse.
pub fn profile_has_rain(loaded: &crate::profile::LoadedProfile) -> bool {
    let (profile, base_dir) = (&loaded.profile, &loaded.base_dir);
    use vfs::profile::LayerKind;
    let is_look = |path: &str| {
        let path = path.replace('\\', "/").to_ascii_lowercase();
        path.strip_prefix("looks/")
            .is_some_and(|name| !name.contains('/') && name.ends_with(".toml"))
    };
    profile
        .layers
        .iter()
        .filter(|layer| layer.enabled)
        .any(|layer| {
            let Some(path) = layer.path.as_deref() else {
                return false;
            };
            let path = if path.is_absolute() {
                path.to_path_buf()
            } else {
                base_dir.join(path)
            };
            match layer.kind {
                LayerKind::ModFolder | LayerKind::TslPatch => std::fs::read_dir(&path)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .find(|entry| entry.file_name().eq_ignore_ascii_case("looks"))
                    .and_then(|looks| std::fs::read_dir(looks.path()).ok())
                    .is_some_and(|files| {
                        files.flatten().any(|file| {
                            is_look(&format!("looks/{}", file.file_name().to_string_lossy()))
                                && file_has_rain(&file.path())
                        })
                    }),
                LayerKind::KjkMod => match loaded.sources.get(&path) {
                    Ok(record::ModSource::Archive(archive)) => {
                        archive.entries().iter().any(|entry| {
                            is_look(&entry.path)
                                && archive
                                    .read_entry(&entry.path)
                                    .is_ok_and(|bytes| text_has_rain(&bytes))
                        })
                    }
                    _ => false,
                },
                _ => false,
            }
        })
}

/// Whether the look file at `path` has rain (`Look::has_rain`).
fn file_has_rain(path: &std::path::Path) -> bool {
    std::fs::read(path).is_ok_and(|bytes| text_has_rain(&bytes))
}

/// Whether the look file whose bytes are `bytes` has rain (`Look::has_rain`).
fn text_has_rain(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| Look::parse(text).ok())
        .is_some_and(|look| look.has_rain())
}
