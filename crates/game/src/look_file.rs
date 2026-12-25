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

use crate::sky_file::traffic::{Kind, Lane, Path, Streak, Variation};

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
const WEATHER_KEYS: [&str; 25] = [
    "sky_light",
    "fog_color",
    "fog_colour",
    "fog_near",
    "fog_far",
    "height_fog_density",
    "water_amount",
    "wetness",
    "damp",
    "wet_film_follows",
    "aimed_highlights",
    "wet_sheen",
    "sky_mist",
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
    "light_sheet",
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
    /// The names, or their beginnings, of the rooms that are the area's sky
    /// (`sky_rooms`, as the bake's `--sky-rooms`), in lower case. They are
    /// read whatever other keys the file sets. A file that sets nothing but
    /// its sky rooms has no air or weather (`area`), and its sky rooms
    /// were left out with it, so the Dune Sea's sky box was lit as a room
    /// under its bake (tat_m18aa, 2026-12-21).
    pub sky_rooms: Vec<String>,
    /// Whether the sky rooms are drawn unlit under a bake, from their
    /// texture alone, as under Enhanced lighting (`sky_unlit`).
    pub sky_unlit: bool,
    /// The names, or their beginnings, of the rooms whose meshes stop the
    /// traced light although they have no floor (`shadow_rooms`), in lower
    /// case. A room without a floor is taken for a backdrop. KOTOR's
    /// Eastern Dune Sea keeps its whole walkmesh in two rooms and its dunes
    /// in a third, so the suns shone through the dunes.
    pub shadow_rooms: Vec<String>,
}

impl Look {
    /// The `[heat]` table, which the hot air of the whole picture reads
    /// (`game_heat`). In an area that has it, the older hot air over the
    /// dunes is not drawn and the far land does not waver, so nothing is bent
    /// twice.
    pub fn heat(&self) -> Option<&toml_edit::Table> {
        self.table.get("heat")?.as_table()
    }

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
        let rooms = |key: &str| -> Vec<String> {
            table
                .get(key)
                .and_then(|v| v.as_array())
                .map(|names| {
                    names
                        .iter()
                        .filter_map(|name| name.as_str().map(str::to_ascii_lowercase))
                        .collect()
                })
                .unwrap_or_else(Vec::new)
        };
        let sky_rooms = rooms("sky_rooms");
        let shadow_rooms = rooms("shadow_rooms");
        let sky_unlit = table
            .get("sky_unlit")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        Look {
            table,
            area,
            view_far,
            visual,
            sky_rooms,
            sky_unlit,
            shadow_rooms,
        }
    }

    /// The look an area is drawn with. Under Classic lighting the game
    /// draws KOTOR's own air and weather, so the file's air and weather
    /// (`area`) and its far plane are left out. Its texture maps and visual
    /// settings stay, since those apply only under Enhanced lighting
    /// already. The lighting the area loads with decides, as for its bakes.
    pub fn drawn(look: Option<Arc<Look>>, classic: bool) -> Option<Arc<Look>> {
        let look = look?;
        if !classic || (look.area.is_none() && look.view_far.is_none() && look.sky_rooms.is_empty())
        {
            return Some(look);
        }
        Some(Arc::new(Look {
            table: look.table.clone(),
            area: None,
            view_far: None,
            visual: look.visual,
            sky_rooms: Vec::new(),
            sky_unlit: false,
            shadow_rooms: Vec::new(),
        }))
    }

    /// Whether the room `name` stops the traced light although it has no
    /// floor (`shadow_rooms`).
    pub fn casts_without_floor(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        self.shadow_rooms
            .iter()
            .any(|room| name.starts_with(room.as_str()))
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
pub fn finite(value: &toml_edit::Value) -> Option<f32> {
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

impl TrafficLane {
    /// The entry as a lane of the sky's traffic, with its one kind of ship,
    /// whose place in the list of kinds is `kind`.
    pub fn as_lane(&self, kind: usize) -> (Kind, Lane) {
        let ship = Kind {
            name: "streak".into(),
            model: None,
            streak: Some(Streak {
                length: self.length.into(),
                width: self.width.into(),
                colour: self.tint.map(f64::from),
                alpha: self.alpha.into(),
            }),
            streak_from_m: 0.0,
            streak_at_night: false,
            size: 1.0,
            trail: None,
            glint: 0.0,
        };
        let lane = Lane {
            name: "traffic".into(),
            path: Path::Ellipse {
                centre: self.center.map(f64::from),
                radius_x: self.radius_x.into(),
                // The entries circle clockwise seen from above.
                radius_y: -f64::from(self.radius_y),
            },
            kinds: vec![kind],
            count: self.count,
            speed: self.speed.into(),
            timed: false,
            height: 0.0,
            variation: Variation {
                spacing: 0.55,
                radius: 0.14,
                speed: 0.24,
                size: 0.44,
                height: 14.0,
            },
            flight: None,
            bank_deg: 30.0,
            rest_s: 0.0,
            delay_s: 0.0,
            fade_m: 0.0,
            fade_end_m: 0.0,
            on: true,
            wing: 1,
            wing_gap_m: 0.0,
        };
        (ship, lane)
    }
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

/// The flat sheet of sunlight that falls through one gap, such as the gap
/// between two slats of a blind (`[[light_sheet]]`).
#[derive(Clone, Debug, PartialEq)]
pub struct LightSheet {
    /// The corners of the gap in game coordinates, in order around it. The
    /// first two are the ends of one long edge.
    pub corners: [[f32; 3]; 4],
    /// The way the light goes, in game coordinates.
    pub dir: [f32; 3],
    pub length: f32,
    pub tint: [f32; 3],
    /// The light the sheet adds for each metre of a line of sight inside it.
    pub strength: f32,
    /// How fast its long edges soften on the way, for each metre (`soften`).
    pub soften: f32,
    /// The share of its length after which it fades out (`fade_from`).
    pub fade_from: f32,
    /// How much brighter it is for an eye that looks toward its source
    /// (`toward`).
    pub toward: f32,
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
    pub lit: RainLit,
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
    /// The least wetness of every surface, from 0 (dry) to 1, whatever the
    /// weather and under cover too, such as in a damp cave (`damp`). The
    /// rain only makes a surface wetter than this.
    pub damp: f32,
    /// How much the water film on top of a surface takes the roughness of
    /// the surface under it, from 0 (the film's own, 0.24) to 1, so wet mud
    /// is glossy in its hollows and satin on its clods
    /// (`wet_film_follows`).
    pub wet_film_follows: f32,
    /// How much a baked room's highlight from its directional lightmap is
    /// kept to the share of its light that comes from one way, from 0 (as
    /// before) to 1 (`aimed_highlights`). A sky that lights a surface
    /// evenly from every way above it gives the lightmap a strength of two
    /// thirds. At 1, a surface whose strength is that or less has no such
    /// highlight, and its gloss comes from the reflections alone.
    pub aimed_highlights: f32,
    /// How strongly wet ground keeps a broad, blurred sheen where its film
    /// thins (far from the camera and in the hollows, under
    /// `wet_film_follows`), and how strongly the water in a print's bottom
    /// mirrors, from 0 (as before) to 1 (`wet_sheen`).
    pub wet_sheen: f32,
    /// How much the sky drawn on the sky rooms gives way to the fog's
    /// colour near the horizon, as rain's mist hides the far sky, from 0
    /// (as before) to 1 (`sky_mist`).
    pub sky_mist: f32,
    /// The sky that the area's bake lit it with, drawn on the rooms that
    /// are its sky (`sky_light`, `sky_horizon`, `Look::sky_rooms`). `sky_light`
    /// is the light a level surface under the whole sky takes, as the bake's
    /// `--sun` gives the sky's colour. `sky_horizon` is the sky's brightness
    /// at the horizon over its brightness straight up (the bake's
    /// `--sky-horizon`). A sky room's texel then shows its texture's
    /// brightness against the texture's mean, times the sky's light in the
    /// way the camera looks, so the sky that is seen and mirrored is the
    /// sky that lit the floors. None keeps the rooms' own light.
    pub sky_light: Option<[f32; 3]>,
    pub sky_horizon: f32,
    /// The rain the look file is tuned for (`[rain]`'s `rain_intensity`),
    /// from 0 (stopped) to 1 (a downpour). 1 when unset. The counts of the
    /// rain, `wet` and `water_amount` are made for it, and the weather
    /// (`weather_air`) scales them from there.
    pub rain_intensity: f32,
    pub steam: Vec<SteamPlume>,
    pub traffic: Vec<TrafficLane>,
    pub cones: Vec<LightCone>,
    pub light_sheets: Vec<LightSheet>,
    pub rain: Option<RainConfig>,
    /// The fog grid's tuning (`[fog_grid]`), which turns the grid on in the
    /// area unless `KJK_FOG_GRID` is `off`.
    pub fog_grid: Option<FogGridLook>,
    /// The sky's light in the far haze (`[sky_haze]`).
    pub sky_haze: Option<SkyHazeLook>,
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
        damp: get("damp").unwrap_or(0.0).clamp(0.0, 1.0),
        wet_film_follows: get("wet_film_follows").unwrap_or(0.0).clamp(0.0, 1.0),
        aimed_highlights: get("aimed_highlights").unwrap_or(0.0).clamp(0.0, 1.0),
        wet_sheen: get("wet_sheen").unwrap_or(0.0).clamp(0.0, 1.0),
        sky_mist: get("sky_mist").unwrap_or(0.0).clamp(0.0, 1.0),
        sky_light: vec3(table, "sky_light"),
        sky_horizon: get("sky_horizon").unwrap_or(1.0).clamp(0.05, 16.0),
        rain_intensity: rain
            .as_ref()
            .and_then(|(rain, _)| number(rain, "rain_intensity"))
            .unwrap_or(1.0)
            .clamp(0.0, 1.0),
        fog_grid: fog_grid_look(table),
        sky_haze: sky_haze_look(table),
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
    for entry in tables("light_sheet") {
        let (Some(corners), Some(dir)) = (corners(entry), vec3(entry, "dir")) else {
            continue;
        };
        look.light_sheets.push(LightSheet {
            corners,
            dir,
            length: number(entry, "length").unwrap_or(8.0).max(0.5),
            tint: vec3(entry, "tint").unwrap_or([1.0; 3]),
            strength: number(entry, "strength").unwrap_or(0.05).clamp(0.0, 4.0),
            soften: number(entry, "soften").unwrap_or(0.0).clamp(0.0, 8.0),
            fade_from: number(entry, "fade_from").unwrap_or(0.5).clamp(0.0, 0.99),
            toward: number(entry, "toward").unwrap_or(0.0).clamp(0.0, 16.0),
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

/// The four corners of a `[[light_sheet]]`, each a list of three numbers.
fn corners(entry: &toml_edit::Table) -> Option<[[f32; 3]; 4]> {
    let list = entry.get("corners")?.as_array()?;
    let corners: Vec<[f32; 3]> = list
        .iter()
        .filter_map(|corner| {
            let numbers: Vec<f32> = corner
                .as_array()?
                .iter()
                .filter_map(|n| n.as_float().or_else(|| n.as_integer().map(|n| n as f64)))
                .map(|n| n as f32)
                .collect();
            numbers.try_into().ok()
        })
        .collect();
    corners.try_into().ok()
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
    let base = RainLit::default();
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
        lit: RainLit {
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

// The look file's sections that rendering systems read: the fog grid's
// (`[fog_grid]`), the sky haze's (`[sky_haze]`) and the light the rain
// takes (`[rain]`).

/// How the drops take their light from what is round them (the look file's
/// `[rain]`). A drop takes the frame round it where the surface it shows is
/// close behind it, so rain shows under signs and lit walls and fades in the
/// dark between them.
#[derive(Clone, Copy, Debug)]
pub struct RainLit {
    /// How much of the frame round a drop it takes.
    pub surround: f32,
    /// How wide that round is, a share of the frame's height.
    pub reach: f32,
    /// The metres past which a surface behind a drop lights it less, as the
    /// square of its distance.
    pub behind_m: f32,
    /// The most light one tap of the frame gives, so a few small bright
    /// windows do not light the rain like a wall.
    pub cap: f32,
    /// The share of that light the near and far layers take.
    pub near_share: f32,
    pub far_share: f32,
    /// How much a surface facing up (a floor the drops fall toward) lights
    /// them against a wall.
    pub floor_share: f32,
    /// How sharply the area's lights fade with distance: a drop at a share
    /// `d` of a light's radius takes `(1 - d)` to this power more.
    pub light_falloff: f32,
    /// The near layer's brightness and its drops' width against the middle
    /// layer's.
    pub near_gain: f32,
    pub near_width: f32,
    /// How bright the fog grid's light in the air makes a drop
    /// (`air_light.rs`), against the area's lights' `light_gain`.
    pub grid_gain: f32,
    /// The share of the frame's light (`surround`) a drop keeps when the fog
    /// grid lights it.
    pub grid_surround: f32,
    /// Whether the drops take the fog grid's light in the air, where the
    /// grid runs (`[rain]`'s `light = "grid"`, the default), or only the
    /// frame drawn round each drop (`light = "screen"`).
    pub from_grid: bool,
}

impl Default for RainLit {
    fn default() -> Self {
        Self {
            surround: 30.0,
            reach: 0.03,
            behind_m: 15.0,
            cap: 1.0,
            near_share: 1.0,
            far_share: 0.1,
            floor_share: 0.0,
            light_falloff: 1.5,
            near_gain: 0.6,
            near_width: 1.2,
            grid_gain: 1.0,
            grid_surround: 0.0,
            from_grid: true,
        }
    }
}

/// How the grid is tuned in an area: the look file's `[fog_grid]` table.
#[derive(Clone, Debug)]
pub struct FogGridLook {
    /// How much of the light the air scatters, per metre.
    pub density: f32,
    /// How bright the scattered light is, times the Volumetric Strength.
    pub gain: f32,
    /// How far a lamp lights the air, as a share of how far it lights surfaces.
    pub reach: f32,
    /// The radius of a lamp's bright core in the air, in metres. Past it the
    /// lamp's light in the air falls off with the square of the distance.
    pub core: f32,
    /// The radius of the core of a lamp aimed one way, such as a floodlight,
    /// as a share of its reach in the air. The wider core spreads the same
    /// light along the beam instead of round the lamp.
    pub beam: f32,
    /// How bright an aimed lamp's beam is in the air, against a plain lamp's halo.
    pub beam_gain: f32,
    /// The narrowest an aimed lamp's beam is in the air, as the cosine of the
    /// angle from its aim where the beam ends. A wide panel that lights the
    /// floor round it then still shows a beam in the air.
    pub beam_cone: f32,
    /// How much more light the air scatters forward than to the side, from 0
    /// (the same every way) to under 1.
    pub anisotropy: f32,
    /// How far the grid reaches, in metres.
    pub far: f32,
    /// How much of the previous frame's grid each frame keeps, from 0 to 0.98.
    pub history: f32,
    /// Whether the grid draws every hand-placed cone's lamp itself, and the
    /// cones are hidden while it runs (`replace_cones = true`). A single cone
    /// hands its lamp to the grid with `fog_grid = true`.
    pub replace_cones: bool,
    /// The radius of a lamp's core in the light it shines on rain and steam
    /// (`air_light.rs`), in metres. A drop nearer the lamp than this is lit
    /// about as much as one at this distance.
    pub drop_core: f32,
    /// How much the lamps' light brightens the look file's steam plumes:
    /// a puff's colour is its tint times one plus this times the light.
    pub steam_light: f32,
    /// Whether the area's rain takes the grid's light, so the grid works
    /// out the light of the drops in the air (`air_light.rs`). Set from the
    /// look file's rain, not read as a key.
    pub drops: bool,
}

impl Default for FogGridLook {
    fn default() -> Self {
        Self {
            density: 0.012,
            gain: 1.0,
            reach: 1.5,
            core: 0.4,
            beam: 0.25,
            beam_gain: 1.0,
            beam_cone: 0.0,
            anisotropy: 0.4,
            far: 200.0,
            history: 0.9,
            replace_cones: false,
            drop_core: 0.5,
            steam_light: 0.0,
            drops: false,
        }
    }
}

/// Reads a look file's `[fog_grid]` table.
pub fn fog_grid_look(table: &toml_edit::Table) -> Option<FogGridLook> {
    let grid = table.get("fog_grid")?.as_table()?;
    let base = FogGridLook::default();
    let look = FogGridLook {
        density: number(grid, "density").unwrap_or(base.density).max(0.0),
        gain: number(grid, "gain").unwrap_or(base.gain).max(0.0),
        reach: number(grid, "reach").unwrap_or(base.reach).clamp(0.25, 8.0),
        core: number(grid, "core").unwrap_or(base.core).clamp(0.05, 10.0),
        beam: number(grid, "beam").unwrap_or(base.beam).clamp(0.0, 1.0),
        beam_gain: number(grid, "beam_gain").unwrap_or(base.beam_gain).max(0.0),
        beam_cone: number(grid, "beam_cone")
            .unwrap_or(base.beam_cone)
            .clamp(0.0, 0.99),
        anisotropy: number(grid, "anisotropy")
            .unwrap_or(base.anisotropy)
            .clamp(-0.9, 0.9),
        far: number(grid, "far").unwrap_or(base.far).clamp(20.0, 1000.0),
        history: number(grid, "history")
            .unwrap_or(base.history)
            .clamp(0.0, 0.98),
        replace_cones: grid
            .get("replace_cones")
            .and_then(|v| v.as_bool())
            .unwrap_or(base.replace_cones),
        drop_core: number(grid, "drop_core")
            .unwrap_or(base.drop_core)
            .clamp(0.05, 10.0),
        steam_light: number(grid, "steam_light")
            .unwrap_or(base.steam_light)
            .max(0.0),
        drops: false,
    };
    Some(look)
}

/// How the haze is tuned in an area: the look file's `[sky_haze]` table.
#[derive(Clone, Debug, PartialEq)]
pub struct SkyHazeLook {
    /// How far a pixel must be, in metres, for its light to feed the haze.
    pub source: f32,
    /// Over how many metres past `source` the light fades in.
    pub source_fade: f32,
    /// The distance given to empty sky, in metres.
    pub sky_distance: f32,
    /// How wide the light is blurred, as a share of the view's height.
    pub blur: f32,
    /// Where the haze starts, in metres from the camera.
    pub start: f32,
    /// How fast the haze thickens past `start`, per metre.
    pub density: f32,
    /// The most of a pixel the haze can cover, from 0 to 1.
    pub most: f32,
    /// How much of what lies behind the haze it hides, from 0 (none: the
    /// haze only adds light) to 1.
    pub dim: f32,
    /// How bright the haze's light is against the far light it comes from.
    /// The haze is a power mean of the far light (`sky_haze.wesl`), so the
    /// gain acts raised to 1 / 2.2: a gain of 2 brightens it 1.37 times.
    pub gain: f32,
    /// The share of far pixels round a direction under which the unseen
    /// rest count as dark, from 0 to 1. Higher keeps a lone sign seen
    /// through a gap from colouring the haze round it.
    pub fill: f32,
    /// The brightest a far pixel counts as, in the frame's values (1 is
    /// white). A few hot pixels, such as a speeder's streak, then do
    /// not outweigh the many lit windows round them.
    pub ceiling: f32,
    /// How much of the previous frame's far light each frame keeps, from 0
    /// to 0.98.
    pub history: f32,
}

impl Default for SkyHazeLook {
    fn default() -> Self {
        Self {
            source: 200.0,
            source_fade: 60.0,
            sky_distance: 1000.0,
            blur: 0.06,
            start: 30.0,
            density: 0.0025,
            most: 0.6,
            dim: 0.6,
            gain: 1.0,
            fill: 0.5,
            ceiling: 1.0,
            history: 0.9,
        }
    }
}

/// Reads a look file's `[sky_haze]` table.
pub fn sky_haze_look(table: &toml_edit::Table) -> Option<SkyHazeLook> {
    let haze = table.get("sky_haze")?.as_table()?;
    let base = SkyHazeLook::default();
    let get = |key: &str, default: f32, lo: f32, hi: f32| {
        number(haze, key).unwrap_or(default).clamp(lo, hi)
    };
    Some(SkyHazeLook {
        source: get("source", base.source, 0.0, 5000.0),
        source_fade: get("source_fade", base.source_fade, 1.0, 5000.0),
        sky_distance: get("sky_distance", base.sky_distance, 1.0, 10000.0),
        blur: get("blur", base.blur, 0.0, 0.5),
        start: get("start", base.start, 0.0, 5000.0),
        density: get("density", base.density, 0.0, 1.0),
        most: get("most", base.most, 0.0, 1.0),
        dim: get("dim", base.dim, 0.0, 1.0),
        gain: get("gain", base.gain, 0.0, 64.0),
        fill: get("fill", base.fill, 0.001, 1.0),
        ceiling: get("ceiling", base.ceiling, 0.05, 16.0),
        history: get("history", base.history, 0.0, 0.98),
    })
}

/// The fog an area's surfaces are made with: the area file's `fog`, under
/// the look file's `fog_*` values (`viewer::LoadedScene::area_light`).
pub fn look_fog(
    mut fog: Option<crate::lights::Fog>,
    look: Option<&crate::look_file::AreaLook>,
) -> Option<crate::lights::Fog> {
    if let Some(look) = look
        && (look.fog_color.is_some() || look.fog_near.is_some() || look.fog_far.is_some())
    {
        let mut f = fog.unwrap_or(crate::lights::Fog {
            color: [0.06, 0.08, 0.09],
            near: 25.0,
            far: 200.0,
            haze: None,
        });
        if let Some(c) = look.fog_color {
            f.color = c;
        }
        if let Some(n) = look.fog_near {
            f.near = n;
        }
        if let Some(v) = look.fog_far {
            f.far = v;
        }
        fog = Some(f);
    }
    fog
}
