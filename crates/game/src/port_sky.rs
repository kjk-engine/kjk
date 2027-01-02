//! Day and night at the ports on planets and moons (`server_ports`).
//!
//! A port stands at a place on its planet, and the planet turns around itself and goes round its
//! star. [`Site`] works out from the records where the star and the other bodies are in the sky of
//! the port at a moment of the galaxy's time. `space_sky` paints them, with the air of the planet
//! in front of them. X is the east of the port, Y is the north and Z is up.
//!
//! The star lights the port by day. At night the lamp of the port does. [`renew`] turns the light
//! with the star, and it has the sky painted again on a thread whenever the star has moved by its
//! own width.
//!
//! The areas of the games and of mods keep the light that is baked into them. The port of a
//! station has the lamp and the stars at any time.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Mutex, PoisonError};

use asset_odyssey::texture::TextureIr;
use bevy::math::{DMat3, DQuat, DVec3, Vec3};
use bevy::prelude::*;
use level_data::area::Sun;
use sim::{InternId, Level};
use space_api::records::LookRecord;
use space_api::{BodyDef, UniverseCatalog};

use crate::active_scenes::{ActiveScenes, RenderCell};
use crate::lights::{GpuLight, lamp_kind};
use crate::scene::{SceneLights, game_to_bevy};
use crate::server_ports::LAMP;
use crate::shadows::SUN_RADIUS;
use crate::sim_host::{OwnView, PresentedSnapshot, SceneSwap};
use crate::space_sky::{Sky, smooth, turned};
use crate::space_view;
use crate::teardown::SessionResources;

#[cfg(feature = "probes")]
pub mod probes;

/// The light on a side that no lamp reaches, at night.
pub const NIGHT_SHADE: [f32; 3] = [0.13, 0.14, 0.18];

/// How strong the lamp of the port is at night. The one of a station has 1.
const NIGHT_LAMP: f32 = 0.55;

/// The least light on the ground at any hour, as a share of the light that the lamp gives it at
/// night.
const LEAST_LIGHT: f32 = 0.8;

/// How strongly the air lights every side by day.
const AIR_LIGHT: f32 = 0.30;

/// The light that comes back from the ground of a moon without air by day.
const GROUND_LIGHT: f32 = 0.05;

/// The light that comes from every side reaches the whole port, in metres.
const EVERYWHERE: f32 = 1.0e9;

/// What the light of a scene's sun reaches (`GpuLight::kind`). The light of the air reaches the
/// same.
const REACHES: u32 = 2;

/// The cosine of the angle by which the star moves before the sky is painted again. It is about
/// as wide as the star.
const SAME_SKY: f32 = 0.999_96;

/// The cosine of the angle by which the star moves before the port is lit again.
const SAME_WAY: f32 = 0.999_99;

/// By how much the colour of a light changes before the port is lit again.
const SAME_COLOUR: f32 = 0.004;

/// How often the game works out where the star is, in milliseconds.
const LOOKS_MS: u64 = 250;

const HOURS: f64 = 24.0;
const MS_PER_HOUR: f64 = 3_600_000.0;

/// The place of a port on its planet or its moon.
pub struct Site<'a> {
    universe: &'a UniverseCatalog,
    body: &'a BodyDef,
    system: InternId,
    /// The direction from the middle of the planet, along the axes that turn with it.
    way: DVec3,
}

impl<'a> Site<'a> {
    /// That of the port `level`. Another area has none, and neither has the port of a station.
    pub fn of(level: &'a Level) -> Option<Self> {
        if !server_port::is_port(level.name()) {
            return None;
        }
        let universe = level.universe();
        let site = universe.landable_in(level.name())?;
        let body = universe.body(site.of)?;
        let [latitude, longitude] = site.record.at_deg.map(|deg| f64::from(deg).to_radians());
        let flat = latitude.cos();
        Some(Self {
            universe,
            body,
            system: universe.place(site.of)?.system,
            way: DVec3::new(
                flat * longitude.cos(),
                flat * longitude.sin(),
                latitude.sin(),
            ),
        })
    }

    /// The sky over the port at `galaxy_ms`.
    pub fn sky(&self, galaxy_ms: u64) -> Option<Sky> {
        let turn = turned(self.body.turned(galaxy_ms));
        let up = turn * self.way;
        let east = (turn * DVec3::Z).cross(up);
        // Every way from a pole goes to the south or to the north.
        let east = east.try_normalize().unwrap_or(turn * DVec3::X);
        let axes = DQuat::from_mat3(&DMat3::from_cols(east, up.cross(east), up));

        // The viewer is a little below the ground, so the planet itself is not in the sky.
        let deep_mm = up * (self.body.record.radius_km * 1e6 * 0.999);
        let middle = self.universe.place_mm(self.body.id, galaxy_ms)?;
        let deep_mm = deep_mm.to_array();
        let here = std::array::from_fn(|axis| middle[axis] + deep_mm[axis] as i64);
        let sky = Sky::at(self.universe, self.system, here, galaxy_ms)?;

        let plain = LookRecord::default();
        let look = self.universe.look(self.body.record.look.as_deref());
        let look = look.map_or(&plain, |look| &look.record);
        Some(sky.leaning(axes.inverse().as_quat()).standing_on(look))
    }

    /// The hour of the day at `galaxy_ms`, from 0 to 24. A day has 24 hours on every planet, and
    /// the star is highest at 12.
    pub fn hour(&self, galaxy_ms: u64) -> Option<f64> {
        let system = self.universe.system(self.system)?;
        let star = InternId::of(system.record.stars.first()?);
        let [from, to] = [self.body.id, star].map(|place| self.universe.place_mm(place, galaxy_ms));
        let (from, to) = (from?, to?);
        let way = DVec3::from_array(std::array::from_fn(|axis| (to[axis] - from[axis]) as f64));
        let way = turned(self.body.turned(galaxy_ms)).inverse() * way;
        let behind = self.way.y.atan2(self.way.x) - way.y.atan2(way.x);
        Some((HOURS / 2.0 + behind / std::f64::consts::TAU * HOURS).rem_euclid(HOURS))
    }

    /// A moment of the galaxy's time at which it is `hour` at the port. There is none on a planet
    /// that always shows the same side to its star.
    pub fn at_hour(&self, hour: f64) -> Option<u64> {
        let turn_ms = self.body.record.spin.as_ref()?.period_h * MS_PER_HOUR;
        let left = |galaxy_ms: f64| {
            let left = hour - self.hour(galaxy_ms as u64)?;
            Some((left + HOURS / 2.0).rem_euclid(HOURS) - HOURS / 2.0)
        };
        // The planet goes round its star meanwhile, so a day is not as long as a turn. Each step
        // comes closer. The first turn leaves room for steps back.
        let mut galaxy_ms = turn_ms * 2.0;
        for _ in 0..12 {
            galaxy_ms = (galaxy_ms + left(galaxy_ms)? / HOURS * turn_ms).max(0.0);
        }
        (left(galaxy_ms)?.abs() < 0.01).then_some(galaxy_ms as u64)
    }
}

/// What lights a port.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    /// The star by day and the lamp at night. Neither of them shines while they take turns. The
    /// port is lit from every side then.
    pub sun: Sun,
    /// The light that comes from every side, beside [`NIGHT_SHADE`].
    pub air: Vec3,
}

/// The light under `sky`. There is none for a sky that nobody sees from the ground.
pub fn light(sky: &Sky) -> Option<Light> {
    let (around, star) = (sky.around()?, sky.sun()?);
    let direct = around.direct();
    let sun = if direct > 0.0 {
        let colour = Vec3::from_array(star.colour) * around.low_light();
        Sun {
            colour: colour.to_array(),
            multiplier: star.multiplier * direct,
            ..star
        }
    } else {
        // The lamp becomes bright while the star goes down below the horizon.
        Sun {
            multiplier: NIGHT_LAMP * smooth(0.02, 0.12, -around.sun.z),
            ..LAMP
        }
    };
    let air = match around.air {
        Some(colour) => colour.lerp(Vec3::ONE, 0.4) * around.low_light() * AIR_LIGHT,
        None => Vec3::splat(GROUND_LIGHT),
    };
    // The star does not light the ground much when it is low, and the lamp is not on yet.
    let least = on_ground(&LAMP) * NIGHT_LAMP * LEAST_LIGHT;
    let air = (air * around.day()).max(least - on_ground(&sun));
    Some(Light { sun, air })
}

/// How much of the light of `sun` falls on level ground.
fn on_ground(sun: &Sun) -> Vec3 {
    let height = Vec3::from_array(sun.at).normalize_or_zero().z.max(0.0);
    Vec3::from_array(sun.colour) * sun.multiplier * height
}

/// The pictures of a sky, each with the name of its side.
type Sides = Vec<(String, TextureIr)>;

/// Paints the sky of the port that is shown.
#[derive(Resource, Default)]
struct Painter {
    cell: Option<RenderCell>,
    /// Where the star is in the sky that was painted last or is painted now.
    star: Option<Vec3>,
    job: Option<Mutex<Receiver<Sides>>>,
    /// The sides of the new sky that are not in the scene yet.
    ready: Sides,
    /// The galaxy's time when the port was looked at last.
    looked_ms: Option<u64>,
}

impl Painter {
    /// Paints `sky` for the port `name` on a thread. The first one is painted on all cores,
    /// because the scene can have been made for another time of the day.
    fn begin(&mut self, sky: Sky, name: String) {
        let (sender, painted) = channel();
        let is_first = self.star.is_none();
        self.star = sky.around().map(|around| around.sun);
        let paint = move || {
            let sides = match is_first {
                true => sky.model(&name, 1.0).1,
                false => sky.pictures(&name),
            };
            // Nobody waits for it when the player left the port.
            let _ = sender.send(sides);
        };
        let thread = std::thread::Builder::new().name("port sky".into());
        self.job = thread.spawn(paint).ok().map(|_| Mutex::new(painted));
    }

    /// Takes what the thread has painted.
    fn poll(&mut self) {
        let Some(job) = self.job.as_mut() else {
            return;
        };
        let job = job.get_mut().unwrap_or_else(PoisonError::into_inner);
        match job.try_recv() {
            Err(TryRecvError::Empty) => {}
            painted => {
                self.job = None;
                self.ready = painted.unwrap_or_else(|_| Vec::new());
            }
        }
    }
}

pub struct PortSkyPlugin;

impl Plugin for PortSkyPlugin {
    fn build(&self, app: &mut App) {
        app.init_session_resource::<Painter>().add_systems(
            Update,
            renew
                .in_set(crate::crafts_around::SkyViews)
                .after(crate::charts::follow)
                .before(crate::scene::LightsPicked)
                .run_if(resource_exists::<PresentedSnapshot>)
                .run_if(resource_exists::<SceneSwap>)
                .run_if(resource_exists::<ActiveScenes>),
        );
    }
}

/// Keeps the sky and the light of the port that is shown as they are at the time of the galaxy.
fn renew(
    mut painter: ResMut<Painter>,
    (own, presented): (Option<Res<OwnView>>, Res<PresentedSnapshot>),
    (swap, scenes): (Res<SceneSwap>, Res<ActiveScenes>),
    lights: Option<ResMut<SceneLights>>,
    mut images: ResMut<Assets<Image>>,
) {
    let entry = scenes.primary_entry();
    let entry = entry.filter(|entry| space_view::shows_level(&swap, &entry.scene));
    let shown = entry.zip(Site::of(&swap.level));
    let Some((entry, site)) = shown else {
        if painter.cell.is_some() {
            *painter = Painter::default();
        }
        return;
    };
    if painter.cell != Some(entry.cell) {
        *painter = Painter {
            cell: Some(entry.cell),
            ..Painter::default()
        };
    }
    let told = own
        .as_ref()
        .and_then(|own| Some((own, own.place.as_ref()?)));
    let galaxy_ms = match told {
        Some((own, place)) => place.now(own.presented.current().time_ms).galaxy_ms,
        // No host tells the time on the stage of a port.
        None => {
            let begun_ms = entry.scene.sky_at.map_or(0, |at| at.galaxy_ms);
            begun_ms.saturating_add(presented.0.current().time_ms)
        }
    };
    painter.poll();
    // One side goes to the graphics card in each frame.
    if let Some((side, picture)) = painter.ready.pop() {
        let scene = &entry.scene.images;
        scene.replace_variants(&side, &picture, &mut images);
    }
    let is_new = |looked_ms: u64| looked_ms.abs_diff(galaxy_ms) >= LOOKS_MS;
    if !painter.looked_ms.is_none_or(is_new) {
        return;
    }
    painter.looked_ms = Some(galaxy_ms);
    let Some(sky) = site.sky(galaxy_ms) else {
        return;
    };
    if let (Some(light), Some(lights)) = (light(&sky), lights) {
        shine(lights, &light);
    }
    let star = sky.around().map(|around| around.sun);
    let has_moved = match (painter.star, star) {
        (Some(had), Some(star)) => had.dot(star) < SAME_SKY,
        (had, star) => had != star,
    };
    if has_moved && painter.job.is_none() && painter.ready.is_empty() {
        painter.begin(sky, swap.level.name().to_string());
    }
}

/// Lights the port with `light`, when it has another light than that.
fn shine(mut lights: ResMut<SceneLights>, light: &Light) {
    let is_sun = |own: &GpuLight| {
        own.kind.x == 0 && own.kind.y == REACHES && own.position_radius.w >= SUN_RADIUS
    };
    let is_air = |own: &GpuLight| own.kind.x == 1 && own.position_radius.w >= EVERYWHERE;
    let sun = GpuLight {
        position_radius: (game_to_bevy() * Vec3::from_array(light.sun.at)).extend(light.sun.radius),
        color_multiplier: Vec3::from_array(light.sun.colour).extend(light.sun.multiplier),
        kind: lamp_kind(false, REACHES),
        ..GpuLight::default()
    };
    let air = GpuLight {
        position_radius: Vec3::ZERO.extend(EVERYWHERE),
        color_multiplier: light.air.extend(1.0),
        kind: lamp_kind(true, REACHES),
        ..GpuLight::default()
    };
    let places = [
        (lights.all.iter().position(is_sun), sun),
        (lights.all.iter().position(is_air), air),
    ];
    for (place, new) in places {
        match place {
            Some(place) if is_same(&lights.all[place], &new) => continue,
            Some(place) => lights.all[place] = new,
            None => {
                lights.all.push(new);
                lights.rooms.push(None);
            }
        }
        // The shader's list is made again.
        lights.active = None;
    }
}

/// Whether a player sees no difference between two lights.
fn is_same(had: &GpuLight, new: &GpuLight) -> bool {
    let way = |light: &GpuLight| light.position_radius.truncate().normalize_or_zero();
    let colour = |light: &GpuLight| light.color_multiplier.truncate() * light.color_multiplier.w;
    let turns = new.kind.x == 0 && way(had).dot(way(new)) < SAME_WAY;
    !turns && (colour(had) - colour(new)).abs().max_element() < SAME_COLOUR
}
