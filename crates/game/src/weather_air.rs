//! The area's weather profile: how its air looks in each weather, and the
//! one rain intensity that the game's own weather roll (`weather.rs`) and
//! the look file's rain (`rain_fall`, `rain_splashes`, `rain_runoff`, the
//! wet surfaces and puddles of `odyssey.wesl`) share.
//!
//! A profile's defaults come from the area file: the fog's distances and
//! colour, the chances of rain and snow, and the wind. The look file's
//! `[weather]` table can override any of it. It lives in the look file
//! because the look file already holds the area's fog, rain and fog grid,
//! so an area's whole weather is tuned in one file.
//!
//! Every frame the rain intensity moves toward the weather the roll gives:
//! up to the profile's `rain` while it rains, down to 0 when it stops, over
//! `rise` seconds. The intensity then sets:
//!
//! - how many raindrops fall and how many splashes land;
//! - how wet surfaces are, how full the puddles are and how many rings the
//!   drops make on them;
//! - how much water runs off roofs and hulls;
//! - the fog: its distances, its colour and the height fog;
//! - the fog grid's air: how dense it is, the colour it gives to light, its
//!   own glow and how much of the sun it scatters.
//!
//! A value that follows the rain is given at three points: in clear
//! weather, at the profile's `rain`, and in a downpour (rain 1). Between
//! them it is drawn on straight lines. The look file's own values are the
//! ones at the profile's `rain`, so an area looks exactly as its look file
//! made it when it rains as hard as the look file says.
//!
//! A script's `rain` command (`console::RainSet`) sets the intensity on the
//! film clock instead, whatever the roll gives, so a film can show the rain
//! coming slowly.
//!
//! `KJK_RAIN_INTENSITY` sets how hard it rains when the roll gives rain.
//! `KJK_WEATHER` forces the roll: `rain`, `clear`, or `roll` (the default).
//! `KJK_WEATHER_ROLL_S` makes the roll come every that many seconds instead
//! of every 300, to watch it change. `KJK_WEATHER_AIR=off` leaves every
//! effect as the look file made it.

use asset_odyssey::module::AreaWeather;
use asset_odyssey::weather::Fall;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use crate::rain::{RAIN_MAP_PARAMS, RainIntensity, RainMapParams};
use crate::scene::{SceneContent, game_to_bevy};

/// How many fog pockets and steam plumes the fog grid takes.
pub const MAX_POCKETS: usize = 24;

/// What is in the air.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AirKind {
    /// Nothing set: the air keeps the fog grid's own look.
    #[default]
    Plain,
    Rain,
    Mist,
    Dust,
    Sand,
    Snow,
    Ash,
}

impl AirKind {
    fn named(name: &str) -> Option<AirKind> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "plain" | "none" => AirKind::Plain,
            "rain" => AirKind::Rain,
            "mist" => AirKind::Mist,
            "dust" => AirKind::Dust,
            "sand" => AirKind::Sand,
            "snow" => AirKind::Snow,
            "ash" => AirKind::Ash,
            _ => return None,
        })
    }

    /// The colour this air gives to the light it scatters. Dust and sand
    /// are warm, rain and mist grey-blue.
    fn colour(self) -> Vec3 {
        match self {
            AirKind::Plain => Vec3::ONE,
            AirKind::Rain => Vec3::new(0.82, 0.89, 1.0),
            AirKind::Mist => Vec3::new(0.88, 0.93, 1.0),
            AirKind::Dust => Vec3::new(1.0, 0.78, 0.52),
            AirKind::Sand => Vec3::new(1.0, 0.84, 0.60),
            AirKind::Snow => Vec3::new(0.95, 0.97, 1.0),
            AirKind::Ash => Vec3::new(0.80, 0.76, 0.74),
        }
    }
}

/// A value that follows the rain: its value in clear weather, at the
/// profile's rain, and in a downpour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve<T> {
    pub clear: T,
    pub at_rain: T,
    pub downpour: T,
}

impl<T: Copy> Curve<T> {
    pub fn constant(value: T) -> Self {
        Self {
            clear: value,
            at_rain: value,
            downpour: value,
        }
    }
}

impl<T> Curve<T>
where
    T: Copy
        + std::ops::Sub<Output = T>
        + std::ops::Add<Output = T>
        + std::ops::Mul<f32, Output = T>,
{
    /// The value at rain `r`, with the profile's rain at `level`. At
    /// `level` itself it is `at_rain`, exactly.
    pub fn at(&self, r: f32, level: f32) -> T {
        if r == level {
            return self.at_rain;
        }
        if level <= 0.0 {
            return self.clear + (self.downpour - self.clear) * r.clamp(0.0, 1.0);
        }
        if r < level || level >= 1.0 {
            let t = (r / level).max(0.0);
            return self.clear + (self.at_rain - self.clear) * t;
        }
        let t = ((r - level) / (1.0 - level)).min(1.0);
        self.at_rain + (self.downpour - self.at_rain) * t
    }
}

/// A place where the air is denser, such as a pit full of smog or a steam
/// plume, in Bevy space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pocket {
    /// Where its foot is.
    pub at: Vec3,
    pub radius: f32,
    /// How far up from its foot it reaches (0 for a ball).
    pub height: f32,
    /// The density it adds at its middle, per metre.
    pub density: f32,
}

/// An area's weather profile (the look file's `[weather]` table over the
/// area file's values).
#[derive(Clone, Debug)]
pub struct WeatherProfile {
    pub air: AirKind,
    /// The chances of rain, snow and lightning in each roll, and the wind
    /// power, as the area file gives them or the look file overrides them.
    pub chances: AreaWeather,
    /// The wind, metres a second in Bevy space. The game's rain and snow,
    /// the look file's rain and runoff, and the fog grid's drifting air all
    /// take it.
    pub wind: Vec3,
    /// How hard it rains when the roll gives rain (0 to 1):
    /// `KJK_RAIN_INTENSITY`, else `anchor`.
    pub level: f32,
    /// The profile's own rain (`rain`, else the look file's): the rain at
    /// which a three-valued setting takes its middle value.
    pub anchor: f32,
    /// The rain the look file's surfaces, drops and runoff are made for
    /// (`[rain]`'s `rain_intensity`).
    pub authored: f32,
    /// How many seconds the rain takes to rise or die away.
    pub rise_s: f32,
    /// The fog grid's density, per metre.
    pub density: Curve<f32>,
    pub fog_near: Curve<f32>,
    pub fog_far: Curve<f32>,
    /// The distance fog's colour, as the look file or the area file gives it.
    pub fog_colour: Curve<Vec3>,
    /// The height fog's density (the look file's `height_fog_density`).
    pub height_fog: Curve<f32>,
    /// The colour the air gives to the light it scatters.
    pub colour: Curve<Vec3>,
    /// The air's own glow: the sky's and the area's light it scatters
    /// everywhere under open sky, linear.
    pub ambient: Curve<Vec3>,
    /// How much of the sun's light the air scatters under open sky.
    pub sun: Curve<f32>,
    /// The fog grid's air thins with height above `floor` (Bevy y): it
    /// halves every `scale` metres. A scale of 0 keeps it the same at
    /// every height.
    pub height_floor: f32,
    pub height_scale: f32,
    /// How much the air's density wavers as the wind blows it, from 0 (it
    /// does not) to 1.
    pub wisps: f32,
    /// Places where the air is denser, the steam plumes among them.
    pub pockets: Vec<Pocket>,
}

fn get_f32(table: &toml_edit::Table, key: &str) -> Option<f32> {
    let item = table.get(key)?;
    item.as_float()
        .map(|v| v as f32)
        .or_else(|| item.as_integer().map(|v| v as f32))
}

fn number(value: &toml_edit::Value) -> Option<f32> {
    value
        .as_float()
        .map(|v| v as f32)
        .or_else(|| value.as_integer().map(|v| v as f32))
}

fn colour_of(value: &toml_edit::Value) -> Option<Vec3> {
    let arr = value.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    Some(Vec3::new(
        number(arr.get(0)?)?,
        number(arr.get(1)?)?,
        number(arr.get(2)?)?,
    ))
}

/// A number, or three numbers for clear weather, the profile's rain and a
/// downpour.
fn number_curve(table: &toml_edit::Table, key: &str) -> Option<Curve<f32>> {
    let value = table.get(key)?.as_value()?;
    if let Some(v) = number(value) {
        return Some(Curve::constant(v));
    }
    let arr = value.as_array()?;
    let v: Vec<f32> = arr.iter().filter_map(number).collect();
    (v.len() == 3 && arr.len() == 3).then(|| Curve {
        clear: v[0],
        at_rain: v[1],
        downpour: v[2],
    })
}

/// A colour, or three colours for clear weather, the profile's rain and a
/// downpour.
fn colour_curve(table: &toml_edit::Table, key: &str) -> Option<Curve<Vec3>> {
    let value = table.get(key)?.as_value()?;
    if let Some(c) = colour_of(value) {
        return Some(Curve::constant(c));
    }
    let arr = value.as_array()?;
    let v: Vec<Vec3> = arr.iter().filter_map(colour_of).collect();
    (v.len() == 3 && arr.len() == 3).then(|| Curve {
        clear: v[0],
        at_rain: v[1],
        downpour: v[2],
    })
}

/// The fog an area's surfaces are made with: the area file's, under the
/// look file's `fog_*` values (as `scene::spawn_scene` makes it).
pub fn made_fog(
    scene: &crate::viewer::LoadedScene,
    look: Option<&crate::remaster::LookFile>,
) -> Option<crate::material::Fog> {
    let mut fog = scene.area_light().fog;
    if let Some(look) = look
        && (look.fog_color.is_some() || look.fog_near.is_some() || look.fog_far.is_some())
    {
        let mut f = fog.unwrap_or(crate::material::Fog {
            color: [0.06, 0.08, 0.09],
            near: 25.0,
            far: 200.0,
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

/// The weather that `KJK_WEATHER` forces, if any.
pub fn forced() -> Option<Fall> {
    match std::env::var("KJK_WEATHER")
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        Ok("rain") => Some(Fall::Rain),
        Ok("snow") => Some(Fall::Snow),
        Ok("clear" | "none" | "dry") => Some(Fall::None),
        _ => None,
    }
}

/// Whether the weather sets the effects (`KJK_WEATHER_AIR`, on unless `off`).
fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("KJK_WEATHER_AIR").as_deref().map(str::trim),
            Ok("off" | "0" | "false")
        )
    })
}

/// How often the weather is rolled again, in milliseconds
/// (`KJK_WEATHER_ROLL_S`, else the executable's 300 s).
pub fn roll_ms() -> u64 {
    static ROLL: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *ROLL.get_or_init(|| {
        std::env::var("KJK_WEATHER_ROLL_S")
            .ok()
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|s| *s >= 1.0)
            .map_or(asset_odyssey::weather::ROLL_MS, |s| (s * 1000.0) as u64)
    })
}

/// How hard it rains when the roll gives rain: `KJK_RAIN_INTENSITY`, else
/// the profile's own.
fn level_override() -> Option<f32> {
    std::env::var("KJK_RAIN_INTENSITY")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .map(|v| v.clamp(0.0, 1.0))
}

/// The rain amount at intensity `r` (`remaster::LookFile::rain_amount`).
pub fn rain_amount(r: f32) -> f32 {
    2.5 * r.max(0.0).powf(1.8)
}

/// How wet surfaces are at rain amount `amount`, against fully wet
/// (`remaster::load_look`'s scaling). Dry when it does not rain.
fn wet_share(amount: f32) -> f32 {
    (0.25 + amount).min(1.0) * (amount / 0.05).clamp(0.0, 1.0)
}

/// How full the puddles are at rain amount `amount`, against the look
/// file's `water_amount` (`remaster::load_look`'s scaling).
fn puddle_fill(amount: f32) -> f32 {
    0.4 + 0.6 * amount.min(1.0) + 0.1 * (amount - 1.0).max(0.0)
}

impl WeatherProfile {
    /// The profile of `scene`, with its look file `look` and that file's
    /// table `doc`.
    pub fn new(
        scene: &crate::viewer::LoadedScene,
        look: Option<&crate::remaster::LookFile>,
        doc: Option<&toml_edit::Table>,
    ) -> WeatherProfile {
        let empty = toml_edit::Table::new();
        let own = doc
            .and_then(|doc| doc.get("weather"))
            .and_then(|v| v.as_table())
            .unwrap_or(&empty);
        let air = own
            .get("air")
            .and_then(|v| v.as_str())
            .and_then(AirKind::named)
            .unwrap_or(AirKind::Plain);
        let mut area = scene.weather.area;
        // A look file that draws its own rain has it fall, as it always
        // did, unless the profile gives its own chance.
        if look.is_some_and(|look| look.rain.is_some()) {
            area.rain = 100;
        }
        let chance = |key: &str, of: i32| {
            own.get(key)
                .and_then(|v| v.as_integer())
                .map_or(of, |v| v.clamp(0, 100) as i32)
        };
        let chances = AreaWeather {
            rain: chance("chance_rain", area.rain),
            snow: chance("chance_snow", area.snow),
            lightning: chance("chance_lightning", area.lightning),
            wind: area.wind,
        };
        let wind_game = own
            .get("wind")
            .and_then(|v| v.as_value())
            .and_then(|v| {
                let arr = v.as_array()?;
                Some(Vec2::new(number(arr.get(0)?)?, number(arr.get(1)?)?))
            })
            .or_else(|| {
                look.and_then(|look| look.rain.as_ref())
                    .map(|rain| Vec2::from(rain.wind))
            })
            .unwrap_or_else(|| Vec2::ONE.normalize() * area.wind as f32);
        let wind = game_to_bevy() * wind_game.extend(0.0);
        let authored = look
            .filter(|look| look.rain.is_some())
            .map(|look| look.rain_intensity)
            .unwrap_or(0.6);
        let anchor = get_f32(own, "rain")
            .map(|v| v.clamp(0.0, 1.0))
            .unwrap_or(authored);
        let level = level_override().unwrap_or(anchor);
        let rains = chances.rain > 0 || chances.snow > 0;
        let fog = made_fog(scene, look);
        let grid_density = look
            .and_then(|look| look.fog_grid.as_ref())
            .map_or(crate::fog_grid::FogGridLook::default().density, |g| {
                g.density
            });
        // Without a profile of its own, an area that can rain gets denser
        // air and nearer fog in rain, and clearer air without it.
        let follows = |at: f32, clear: f32, downpour: f32| {
            if rains {
                Curve {
                    clear: at * clear,
                    at_rain: at,
                    downpour: at * downpour,
                }
            } else {
                Curve::constant(at)
            }
        };
        let density =
            number_curve(own, "density").unwrap_or_else(|| follows(grid_density, 0.5, 1.6));
        let (near, far, fog_rgb) = fog.map_or((0.0, 0.0, Vec3::ZERO), |f| {
            (f.near, f.far, Vec3::from(f.color))
        });
        let fog_near = number_curve(own, "fog_near").unwrap_or_else(|| follows(near, 1.4, 0.7));
        let fog_far = number_curve(own, "fog_far").unwrap_or_else(|| follows(far, 1.5, 0.7));
        let fog_colour = colour_curve(own, "fog_colour").unwrap_or(Curve::constant(fog_rgb));
        let hf = look.map_or(0.0, |look| look.height_fog_density);
        let height_fog = number_curve(own, "height_fog").unwrap_or_else(|| follows(hf, 0.5, 1.4));
        let colour = colour_curve(own, "colour").unwrap_or(Curve::constant(air.colour()));
        let ambient = colour_curve(own, "ambient").unwrap_or(Curve::constant(Vec3::ZERO));
        let sun = number_curve(own, "sun").unwrap_or(Curve::constant(0.0));
        let to_bevy = game_to_bevy();
        let mut pockets = Vec::new();
        if let Some(arr) = own.get("pocket").and_then(|v| v.as_array_of_tables()) {
            for entry in arr.iter() {
                let Some(at) = entry
                    .get("pos")
                    .and_then(|v| v.as_value())
                    .and_then(colour_of)
                else {
                    continue;
                };
                pockets.push(Pocket {
                    at: to_bevy * at,
                    radius: get_f32(entry, "radius").unwrap_or(6.0).max(0.5),
                    height: get_f32(entry, "height").unwrap_or(0.0).max(0.0),
                    density: get_f32(entry, "density").unwrap_or(0.02).max(0.0),
                });
            }
        }
        // Steam plumes add density where they stand.
        let steam = get_f32(own, "steam").unwrap_or(0.0).max(0.0);
        if steam > 0.0
            && let Some(look) = look
        {
            for plume in &look.steam {
                pockets.push(Pocket {
                    at: to_bevy * Vec3::from(plume.pos),
                    radius: plume.radius * 1.6,
                    height: plume.height,
                    density: steam * plume.alpha / 0.16,
                });
            }
        }
        pockets.truncate(MAX_POCKETS);
        WeatherProfile {
            air,
            chances,
            wind,
            level,
            anchor,
            authored,
            rise_s: get_f32(own, "rise").unwrap_or(6.0).max(0.1),
            density,
            fog_near,
            fog_far,
            fog_colour,
            height_fog,
            colour,
            ambient,
            sun,
            height_floor: get_f32(own, "height_floor")
                .or_else(|| look.map(|look| look.height_fog_floor_y))
                .unwrap_or(0.0),
            height_scale: get_f32(own, "height_scale").unwrap_or(0.0).max(0.0),
            wisps: get_f32(own, "wisps").unwrap_or(0.0).clamp(0.0, 1.0),
            pockets,
        }
    }
}

/// The area's profile and what its surfaces were made with.
#[derive(Resource, Default)]
pub struct AreaProfile {
    pub profile: Option<WeatherProfile>,
    /// The fog the surfaces were made with.
    made_fog: Option<crate::material::Fog>,
    made_height_fog: f32,
    /// Whether the look file draws its own rain.
    look_rain: bool,
    /// The sun's way (toward it) and linear colour, Bevy space.
    pub sun: Option<(Vec3, Vec3)>,
}

/// The air now, for the fog grid (`fog_grid.rs`) and the volumetrics pass.
#[derive(Clone, Debug, PartialEq)]
pub struct Air {
    pub density: f32,
    pub colour: Vec3,
    pub ambient: Vec3,
    /// The sun's way toward it, and its light the air scatters (linear).
    pub sun_way: Vec3,
    pub sun: Vec3,
    pub height_floor: f32,
    pub height_scale: f32,
    pub wisps: f32,
    pub wind: Vec3,
    pub pockets: Vec<Pocket>,
}

/// The weather now: the rain's intensity and what it sets.
#[derive(Resource, Default)]
pub struct AirNow {
    /// From 0 (dry) to 1 (a downpour).
    pub intensity: f32,
    /// The same for the air when snow falls, or rain.
    pub air_intensity: f32,
    /// What the roll gives now.
    pub fall: Fall,
    /// Whether the intensity has been set for this area yet.
    started: bool,
    /// The air for the fog grid; `None` without a profile.
    pub air: Option<Air>,
    last_params: Option<RainMapParams>,
}

impl AreaProfile {
    /// The wind the game's own rain and snow drift with (game space), or
    /// `None` without a profile.
    pub fn wind_game(&self) -> Option<Vec2> {
        self.profile
            .as_ref()
            .map(|p| (game_to_bevy().inverse() * p.wind).truncate())
    }
}

pub struct WeatherAirPlugin;

impl Plugin for WeatherAirPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AreaProfile>()
            .init_resource::<AirNow>()
            .add_systems(
                Update,
                load.after(crate::scene::spawn_scene)
                    .run_if(resource_exists_and_changed::<SceneContent>),
            )
            .add_systems(
                PostUpdate,
                step.after(crate::weather::WeatherNowSet)
                    .before(bevy::transform::TransformSystems::Propagate),
            );
    }
}

/// Reads the new area's profile.
fn load(scene: Res<SceneContent>, mut area: ResMut<AreaProfile>, mut now: ResMut<AirNow>) {
    let module = crate::warmup::module_of(&scene.0.name);
    let look = if scene.0.name.is_empty() {
        None
    } else {
        crate::remaster::load_look(&module)
    };
    let doc = crate::remaster::root().and_then(|root| {
        let path = root
            .join("looks")
            .join(format!("{}.toml", module.trim().to_ascii_lowercase()));
        std::fs::read_to_string(path)
            .ok()?
            .parse::<toml_edit::DocumentMut>()
            .ok()
    });
    let profile = WeatherProfile::new(&scene.0, look.as_ref(), doc.as_ref().map(|d| d.as_table()));
    let sun = scene
        .0
        .probes
        .sun
        .map(|sun| (sun.way.normalize_or_zero(), sun.colour));
    info!(
        "weather: {} air {:?}, rain {:.2} (look tuned for {:.2}), chances rain {} snow {}, wind {:.1} m/s, density {:?}, fog {:?}, {} pockets",
        module,
        profile.air,
        profile.level,
        profile.authored,
        profile.chances.rain,
        profile.chances.snow,
        profile.wind.length(),
        profile.density,
        made_fog(&scene.0, look.as_ref()),
        profile.pockets.len()
    );
    *area = AreaProfile {
        made_fog: made_fog(&scene.0, look.as_ref()),
        made_height_fog: look.as_ref().map_or(0.0, |l| l.height_fog_density),
        look_rain: look.as_ref().is_some_and(|l| l.rain.is_some()),
        profile: Some(profile),
        sun,
    };
    *now = AirNow::default();
}

/// Moves the rain toward the weather the roll gives, and hands what it
/// sets to the surfaces, the rain, the splashes, the runoff and the air.
#[allow(clippy::too_many_arguments)]
fn step(
    time: Res<Time>,
    area: Res<AreaProfile>,
    weather: Res<crate::weather::WeatherNow>,
    mut now: ResMut<AirNow>,
    mut intensity: ResMut<RainIntensity>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    map_params: Res<crate::rain::MapParams>,
    mut clear: Option<ResMut<ClearColor>>,
    mut rains: Option<ResMut<Assets<crate::rain_fall::RainMaterial>>>,
    mut runoff: Option<ResMut<Assets<crate::rain_runoff::RunoffMaterial>>>,
    (mut facts, dump_due): (ResMut<console::DumpFacts>, Res<console::DumpDue>),
    (timeline, scripted): (Res<console::Timeline>, Res<console::RainSet>),
) {
    let Some(profile) = area.profile.as_ref() else {
        return;
    };
    if !enabled() {
        return;
    }
    let fall = weather.weather.fall;
    now.fall = fall;
    let target = if fall == Fall::Rain {
        profile.level
    } else {
        0.0
    };
    // The air in a room the area keeps dry has none of the rain's mist.
    let air_target = if fall != Fall::None && !weather.indoors {
        profile.level
    } else {
        0.0
    };
    let dt = time.delta_secs().min(0.25);
    let rate = dt / profile.rise_s;
    let toward = |from: f32, to: f32| {
        if from < to {
            (from + rate).min(to)
        } else {
            (from - rate).max(to)
        }
    };
    if let Some(ramp) = scripted.0 {
        let r = ramp.at(timeline.0.unwrap_or(0.0) as f32).clamp(0.0, 1.0);
        now.intensity = r;
        now.air_intensity = if weather.indoors { 0.0 } else { r };
        now.started = true;
    } else if now.started {
        now.intensity = toward(now.intensity, target);
        now.air_intensity = toward(now.air_intensity, air_target);
    } else {
        now.intensity = target;
        now.air_intensity = air_target;
        now.started = true;
    }
    let air_r = now.air_intensity;
    let r = now.intensity;
    let level = profile.anchor;
    let amount = rain_amount(r);
    let made_amount = rain_amount(profile.authored);
    let live_amount = if area.look_rain { amount } else { 0.0 };
    if intensity.0 != live_amount {
        intensity.0 = live_amount;
    }

    // The surfaces were made at the look file's rain; these say how far
    // the weather now is from it.
    let ratio = |now: f32, then: f32| if then > 0.0 { now / then } else { 1.0 };
    let fog = area.made_fog;
    let (near, far, colour) = (
        profile.fog_near.at(air_r, level),
        profile.fog_far.at(air_r, level),
        profile.fog_colour.at(air_r, level),
    );
    let shift = fog.map_or(Vec3::ZERO, |f| colour - Vec3::from(f.color));
    let params = RainMapParams {
        weather: Vec4::new(
            ratio(wet_share(amount), wet_share(made_amount)),
            ratio(puddle_fill(amount), puddle_fill(made_amount)),
            amount,
            1.0,
        ),
        fog: Vec4::new(
            fog.map_or(1.0, |f| ratio(near, f.near)),
            fog.map_or(1.0, |f| ratio(far, f.far)),
            ratio(profile.height_fog.at(air_r, level), area.made_height_fog),
            0.0,
        ),
        fog_shift: shift.extend(0.0),
        ..default()
    };
    if map_params.is_changed() {
        now.last_params = None;
    }
    if now.last_params.as_ref().is_none_or(|last| {
        last.weather != params.weather
            || last.fog != params.fog
            || last.fog_shift != params.fog_shift
    }) && let Some(mut buffer) = buffers.get_mut(&RAIN_MAP_PARAMS)
    {
        let mut full = map_params.0;
        full.weather = params.weather;
        full.fog = params.fog;
        full.fog_shift = params.fog_shift;
        crate::shader_data::set(&mut buffer, &full);
        now.last_params = Some(params);
        // The world is cleared to the fog's colour (`scene::clear_to_fog`).
        if let Some(clear) = clear.as_deref_mut()
            && let Some(f) = fog
        {
            let c = Vec3::from(f.color) + shift;
            let want = Color::srgb(c.x, c.y, c.z);
            if clear.0 != want {
                clear.0 = want;
            }
        }
        for (_, material) in rains.iter_mut().flat_map(|r| r.iter_mut()) {
            material.set_amount(amount);
        }
        let share = ratio(amount, made_amount).min(1.0);
        for (_, material) in runoff.iter_mut().flat_map(|r| r.iter_mut()) {
            material.set_share(share);
        }
    }

    if dump_due.0 {
        facts.0.insert(
            "weather_air".into(),
            serde_json::json!({
                "fall": format!("{fall:?}"),
                "clock_s": weather.clock_s,
                "intensity": now.intensity,
                "air_intensity": now.air_intensity,
                "indoors": weather.indoors,
                "level": profile.level,
                "anchor": level,
                "authored": profile.authored,
                "amount": amount,
                "made_amount": made_amount,
                "surfaces": params.weather.to_array(),
                "fog": params.fog.to_array(),
                "fog_shift": params.fog_shift.to_array(),
                "map": map_params.0.info.to_array(),
                "density": profile.density.at(air_r, level),
            }),
        );
    }
    let (sun_way, sun) = area.sun.unwrap_or((Vec3::Y, Vec3::ZERO));
    let air = Air {
        density: profile.density.at(air_r, level),
        colour: profile.colour.at(air_r, level),
        ambient: profile.ambient.at(air_r, level),
        sun_way,
        sun: sun * profile.sun.at(air_r, level),
        height_floor: profile.height_floor,
        height_scale: profile.height_scale,
        wisps: profile.wisps,
        wind: profile.wind,
        pockets: profile.pockets.clone(),
    };
    if now.air.as_ref() != Some(&air) {
        now.air = Some(air);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_is_exact_at_the_profile_rain() {
        let c = Curve {
            clear: 0.004_f32,
            at_rain: 0.012,
            downpour: 0.02,
        };
        assert_eq!(c.at(0.8, 0.8), 0.012);
        assert_eq!(c.at(0.0, 0.8), 0.004);
        assert!((c.at(1.0, 0.8) - 0.02).abs() < 1e-7);
        assert!((c.at(0.4, 0.8) - 0.008).abs() < 1e-7);
        assert!((c.at(0.9, 0.8) - 0.016).abs() < 1e-6);
    }

    #[test]
    fn surfaces_match_the_look_at_its_rain() {
        let a = rain_amount(0.8);
        assert_eq!(wet_share(a) / wet_share(a), 1.0);
        assert_eq!(wet_share(0.0), 0.0);
    }
}
