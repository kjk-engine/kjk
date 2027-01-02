//! The suns now (`SkyNow`). Every system that lights, shades or draws by a
//! sun reads it from here each frame, so a sun may move from one frame to
//! the next. A system that has to store something worked out for a sun's
//! place keeps that place beside it and compares it with `SkyNow`
//! (`has_moved`).
//!
//! `SkyNow` starts from the area's sky (`SceneSky`): its sky file's suns, or
//! without a file the suns its bake was made with. It takes them again when
//! the area or its sky file changes. Whatever moves a sun writes `SkyNow`.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bevy::prelude::*;

use crate::light_probes::fallback_suns;
use crate::lights::GpuLight;
use crate::sky_file::Sky;

/// A sun: the way toward it (Bevy's space) and its linear light on a surface
/// that faces it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    pub way: Vec3,
    pub colour: Vec3,
}

/// An area's suns, two at most.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Suns {
    pub first: Option<Sun>,
    pub second: Option<Sun>,
    /// The curve that a legacy bake's probes go through with the first sun's
    /// light (`probes-sun.txt`), and 1 for every other bake that holds suns.
    /// None when no bake does.
    pub curve: Option<Vec3>,
}

impl Suns {
    /// The suns that are there, the first one first.
    pub fn iter(&self) -> impl Iterator<Item = Sun> {
        self.first.into_iter().chain(self.second)
    }

    /// Both suns as a shader takes them: each one's way with w 1, or zero
    /// for none, and its colour.
    pub fn packed(&self) -> [(Vec4, Vec4); 2] {
        [self.first, self.second].map(|sun| {
            sun.map_or((Vec4::ZERO, Vec4::ZERO), |sun| {
                (
                    sun.way.normalize_or_zero().extend(1.0),
                    sun.colour.extend(0.0),
                )
            })
        })
    }
}

/// What the baked light of an area is made for, for a bake that holds its
/// light in parts (`split_light`). The colours are linear.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BakedLight {
    /// The suns whose bounced light the area shows.
    pub suns: Suns,
    /// The light of the high part of the sky, and of its part near the
    /// horizon.
    pub sky_high: Vec3,
    pub sky_low: Vec3,
    /// The share of their light that the area's lamps give.
    pub lamps: f32,
}

/// The shares of the light that clouds let through. 1 takes nothing away.
/// `game_sky` writes them, slowly and in steps. A cloud's shadow on one
/// place is not among them: it takes its share of the direct sun where the
/// surfaces add that sun (`cloud_shade`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clouds {
    /// Of the suns' bounced light. It follows the mean shade over the area.
    pub bounced: f32,
    /// Of the light of the sky's two parts, by colour.
    pub sky_high: Vec3,
    pub sky_low: Vec3,
}

impl Default for Clouds {
    fn default() -> Clouds {
        Clouds {
            bounced: 1.0,
            sky_high: Vec3::ONE,
            sky_low: Vec3::ONE,
        }
    }
}

/// What an area's sky was loaded from.
#[derive(Clone, Debug, Default)]
pub struct SceneSky {
    /// The area's sky file. None under Classic lighting too.
    pub file: Option<Arc<Sky>>,
    /// The suns the area's bake holds.
    pub baked: Suns,
    /// The sky the shown bake was made for (`RECORD_FILE`). None for a bake
    /// that does not say, and without a bake.
    pub record: Option<Record>,
    /// The parts of the light that the shown bake holds, when it holds its
    /// light in parts.
    pub parts: Option<Arc<crate::split_light::Index>>,
}

impl SceneSky {
    /// The light the area starts with, for a bake that holds it in parts:
    /// its sky file's, and what the file leaves out as the bake was made.
    pub fn baked_light(&self) -> Option<BakedLight> {
        let parts = self.parts.as_ref()?;
        let made_for = parts.made_for();
        let soft = (self.file.as_ref())
            .and_then(|file| file.soft_light)
            .map(|soft| {
                Vec3::from_array(soft.map(|part| part as f32)).powf(crate::stored_fill::GAMMA)
            });
        Some(BakedLight {
            suns: match self.file {
                Some(_) => self.suns(),
                None => made_for.suns,
            },
            sky_high: soft.unwrap_or(made_for.sky_high),
            sky_low: soft.unwrap_or(made_for.sky_low),
            lamps: 1.0,
        })
    }

    /// The stencil of the first sun.
    pub fn stencil(&self) -> Option<&crate::sky_file::Stencil> {
        self.file.as_ref()?.stencil()
    }

    /// Whether clouds of the area shade its land.
    pub fn cloud_shade(&self) -> bool {
        (self.file.as_ref())
            .filter(|file| file.calculated)
            .and_then(|file| file.clouds.as_ref())
            .is_some_and(|clouds| clouds.shade > 0.0)
    }

    /// What of the sky file the shown bake was not made for.
    pub fn misfit(&self) -> Option<String> {
        self.record.as_ref()?.misfit(self.file.as_deref()?)
    }

    /// The suns the area starts with.
    pub fn suns(&self) -> Suns {
        let Some(file) = &self.file else {
            return self.baked;
        };
        let sun = |index: usize| {
            file.lights.get(index).map(|light| Sun {
                way: light.way(),
                colour: light.linear(),
            })
        };
        Suns {
            first: sun(0),
            second: sun(1),
            curve: self.baked.curve,
        }
    }
}

/// The share of its light that a sun gives the area at the height `up` over
/// the horizon, as a sine. Its disc sinks from 0.7 degrees over the horizon to
/// 0.7 degrees below it.
pub fn share_up(up: f32) -> f32 {
    let t = (up / 0.024 + 0.5).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A system that reads the suns, by its place in `SkyNow::reads`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader {
    /// The main shader, the grass and the water, through the probes' list.
    Surfaces,
    Particles,
    TracedSuns,
    BouncedLight,
    SunShafts,
    Air,
    /// The fog's shadow map, which is drawn again when the sun has moved.
    FogMap,
    Waterfalls,
    Fires,
    PlantShadows,
    /// The colours of the grass in rooms without a lightmap, made again when
    /// the sun has moved.
    Grass,
    FarTrees,
    /// The crowns of the trees, which work out again how much of the sun
    /// reaches each twig when it has moved.
    Crowns,
    /// The map of the shadows between the sand's ripples, drawn again when a
    /// sun has moved.
    Sand,
    /// The calculated sky, with its suns' discs.
    Sky,
    /// The land beyond the area.
    FarLand,
    /// The ships of the sky file's lanes.
    Ships,
    /// How far the eye is used to the dark (`night_eye`).
    NightEye,
    /// The sand that the wind blows off high edges.
    BlownSand,
    /// kjk Studio's Sky window.
    Editor,
    /// The baked light of an area whose bake holds it in parts, added up
    /// again when it has changed (`split_light`).
    BakedLight,
}

impl Reader {
    pub const ALL: [Reader; 21] = [
        Reader::Surfaces,
        Reader::Particles,
        Reader::TracedSuns,
        Reader::BouncedLight,
        Reader::SunShafts,
        Reader::Air,
        Reader::FogMap,
        Reader::Waterfalls,
        Reader::Fires,
        Reader::PlantShadows,
        Reader::Grass,
        Reader::FarTrees,
        Reader::Crowns,
        Reader::Sand,
        Reader::Sky,
        Reader::FarLand,
        Reader::Ships,
        Reader::NightEye,
        Reader::BlownSand,
        Reader::Editor,
        Reader::BakedLight,
    ];
}

/// The one owner of the suns at run time.
#[derive(Resource, Debug)]
pub struct SkyNow {
    suns: Suns,
    /// The light of the sky and of the lamps, for a bake that holds its light
    /// in parts. Its suns are not read: `suns` has them.
    soft: Option<BakedLight>,
    clouds: Clouds,
    /// The area's sky file, when it has one. The game's lamps then never
    /// stand in for a sun.
    file: Option<Arc<Sky>>,
    /// Counts the changes of the suns.
    revision: u64,
    /// The revision each reader read last, 0 for one that does not run. The
    /// state dump shows which readers are up to date.
    reads: [AtomicU64; Reader::ALL.len()],
}

impl Default for SkyNow {
    fn default() -> SkyNow {
        SkyNow {
            suns: Suns::default(),
            soft: None,
            clouds: Clouds::default(),
            file: None,
            revision: 1,
            reads: Default::default(),
        }
    }
}

impl SkyNow {
    /// The suns now, for `reader`. A sun that has set gives the area no light
    /// any more. The sky itself still takes light from it.
    pub fn suns(&self, reader: Reader) -> Suns {
        self.reads[reader as usize].store(self.revision, Ordering::Relaxed);
        if self.file.is_none() || matches!(reader, Reader::Sky | Reader::NightEye | Reader::Editor)
        {
            return self.suns;
        }
        let up = |sun: Sun| Sun {
            colour: sun.colour * share_up(sun.way.y),
            ..sun
        };
        Suns {
            first: self.suns.first.map(up),
            second: self.suns.second.map(up),
            curve: self.suns.curve,
        }
    }

    /// The suns now for `reader`, or in an area without any the game's own
    /// sun lamps among `lamps`.
    pub fn suns_or(&self, reader: Reader, lamps: &[GpuLight]) -> Suns {
        let suns = self.suns(reader);
        if suns.first.is_some() || self.file.is_some() {
            return suns;
        }
        let (first, second) = fallback_suns(lamps);
        let sun = |(way, colour)| Sun { way, colour };
        Suns {
            first: first.map(sun),
            second: second.map(sun),
            curve: None,
        }
    }

    /// The light that the area's baked light is added up for, when its bake
    /// holds it in parts.
    pub fn baked_light(&self) -> Option<BakedLight> {
        let soft = self.soft?;
        let mut suns = self.suns(Reader::BakedLight);
        for sun in suns.first.iter_mut().chain(&mut suns.second) {
            sun.colour *= self.clouds.bounced;
        }
        Some(BakedLight {
            suns,
            sky_high: soft.sky_high * self.clouds.sky_high,
            sky_low: soft.sky_low * self.clouds.sky_low,
            lamps: soft.lamps,
        })
    }

    /// Changes the linear light of the sky's high part and of its part near
    /// the horizon, and the share of their light that the lamps give. It does
    /// nothing in an area whose bake does not hold its light in parts.
    pub fn set_soft(&mut self, sky_high: Vec3, sky_low: Vec3, lamps: f32) {
        if let Some(soft) = &mut self.soft {
            *soft = BakedLight {
                sky_high,
                sky_low,
                lamps,
                ..*soft
            };
        }
    }

    /// What clouds let through now.
    pub fn clouds(&self) -> Clouds {
        self.clouds
    }

    /// Changes what clouds let through.
    pub fn set_clouds(&mut self, clouds: Clouds) {
        self.clouds = clouds;
    }

    /// The area's sky file, when it has one.
    pub fn file(&self) -> Option<&Arc<Sky>> {
        self.file.as_ref()
    }

    /// The area's sky file, when it asks for a calculated sky.
    /// `KJK_SKY=original` keeps the game's own sky in every area, for a
    /// benchmark. The perf server can change it while kjk runs (`live_env`).
    pub fn calculated(&self) -> Option<&Arc<Sky>> {
        static ORIGINAL: crate::live_env::Cached<bool> = crate::live_env::Cached::new();
        let original = || crate::live_env::var("KJK_SKY").as_deref() == Some("original");
        (self.file.as_ref()).filter(|sky| sky.calculated && !ORIGINAL.get(original))
    }

    /// Moves or colours the suns.
    pub fn set_suns(&mut self, suns: Suns) {
        if self.suns != suns {
            self.suns = suns;
            self.revision += 1;
        }
    }

    /// The owner of the light that an area with `sky` starts with.
    pub fn of(sky: &SceneSky) -> SkyNow {
        let mut now = SkyNow::default();
        now.take(sky);
        now
    }

    /// The suns of an area that is not the shown one, as it starts with them.
    pub fn at_rest(sky: &SceneSky) -> SkyNow {
        let mut now = SkyNow::default();
        now.take(sky);
        now
    }

    /// Takes the sky an area starts with.
    pub fn take(&mut self, sky: &SceneSky) {
        self.file = sky.file.clone();
        self.soft = sky.baked_light();
        self.clouds = Clouds::default();
        self.set_suns(sky.suns());
    }

    /// The readers that have read the suns, and whether each has read them
    /// since they last changed.
    pub fn readers(&self) -> impl Iterator<Item = (Reader, bool)> {
        Reader::ALL.into_iter().filter_map(|reader| {
            let read = self.reads[reader as usize].load(Ordering::Relaxed);
            (read > 0).then_some((reader, read == self.revision))
        })
    }
}

/// The way (game space) toward a light at `bearing` degrees counterclockwise
/// from east and `height` degrees over the horizon.
pub fn light_placed(bearing: f32, height: f32) -> Vec3 {
    let (bearing, height) = (bearing.to_radians(), height.to_radians());
    Vec3::new(
        height.cos() * bearing.cos(),
        height.cos() * bearing.sin(),
        height.sin(),
    )
}

/// Where the way `toward` (game space) points, as `light_placed` takes it.
pub fn seen_at(toward: [f64; 3]) -> (f32, f32) {
    let [x, y, z] = toward;
    (
        y.atan2(x).to_degrees() as f32,
        z.atan2(x.hypot(y)).to_degrees() as f32,
    )
}

/// Whether `now` stands more than `degrees` from `made_for`, or one of them
/// is missing: what was stored for `made_for` is then made again.
pub fn has_moved(made_for: Option<Vec3>, now: Option<Vec3>, degrees: f32) -> bool {
    match (made_for, now) {
        (None, None) => false,
        (Some(a), Some(b)) => a != b && a.angle_between(b).to_degrees() > degrees,
        _ => true,
    }
}

/// The set in which `SkyNow` takes the area's sky, before the scene spawns.
/// A system that writes a moving sun runs after it, and every reader after
/// that.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SkySet;

pub struct SkyNowPlugin;

impl Plugin for SkyNowPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SkyNow>().add_systems(
            Update,
            (
                (follow_scene, take_asked_sun)
                    .chain()
                    .in_set(SkySet)
                    .before(crate::scene::SceneSpawn),
                state_facts.before(console::ConsoleQueue),
            ),
        );
    }
}

/// The area's name, its sky file and its suns that were taken last.
type Taken = (String, Option<Arc<Sky>>, Suns, Option<BakedLight>);

/// Takes the shown area's sky when it is another than the last one taken.
pub fn follow_scene(
    primary: crate::scene::PrimaryScene,
    mut taken: Local<Option<Taken>>,
    mut now: ResMut<SkyNow>,
) {
    let Some(scene) = primary.get() else { return };
    let sky = &scene.sky;
    let suns = sky.suns();
    let same = taken.as_ref().is_some_and(|(name, file, held, light)| {
        *name == scene.name
            && *held == suns
            && *light == sky.baked_light()
            && match (file, &sky.file) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    });
    if same {
        return;
    }
    *taken = Some((
        scene.name.clone(),
        sky.file.clone(),
        suns,
        sky.baked_light(),
    ));
    now.take(sky);
}

/// Moves the first sun where a script asked for it (`sun X Y Z`).
fn take_asked_sun(
    asked: Option<Res<console::SunRequest>>,
    mut now: ResMut<SkyNow>,
    mut commands: Commands,
) {
    let Some(asked) = asked else { return };
    commands.remove_resource::<console::SunRequest>();
    let [x, y, z] = asked.0;
    let mut suns = now.suns;
    if let Some(sun) = &mut suns.first {
        sun.way = Vec3::new(x, z, -y).normalize_or_zero();
        now.set_suns(suns);
    }
}

impl Reader {
    /// Whether the reader keeps what it read. Particles read the suns each
    /// time one is lit, so with none in view they have not read them lately
    /// and still show no old sun.
    pub fn keeps_suns(self) -> bool {
        self != Reader::Particles
    }
}

/// The suns and their readers in the state dump.
fn state_facts(now: Res<SkyNow>, mut facts: ResMut<console::DumpFacts>) {
    if !facts.wanted() {
        return;
    }
    let sun = |sun: Sun| {
        let way = crate::scene::game_to_bevy().inverse() * sun.way;
        serde_json::json!({ "toward": way.to_array(), "colour": sun.colour.to_array() })
    };
    let (current, stale): (Vec<_>, Vec<_>) = now.readers().partition(|(_, current)| *current);
    let (idle, stale): (Vec<_>, Vec<_>) =
        (stale.into_iter()).partition(|(reader, _)| !reader.keeps_suns());
    let names = |readers: Vec<(Reader, bool)>| -> Vec<String> {
        readers
            .iter()
            .map(|(reader, _)| format!("{reader:?}"))
            .collect()
    };
    facts.0.insert(
        "sky".into(),
        serde_json::json!({
            "file": now.file.is_some(),
            "suns": now.suns.iter().map(sun).collect::<Vec<_>>(),
            "revision": now.revision,
            "readers": names(current),
            "stale_readers": names(stale),
            "idle_readers": names(idle),
        }),
    );
}

/// The file in a bake's set that says which sky the bake was made for. A
/// bake without it is older than sky files.
pub const RECORD_FILE: &str = "sky.txt";

/// The sky a bake was made for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    /// Each sun's way (game space) and its colour, as `Light` has them.
    pub suns: Vec<([f32; 3], [f32; 3])>,
    pub soft_light: [f32; 3],
    pub width: Option<f32>,
}

/// How far two numbers of a record may differ and still be the same sky.
const SAME: f32 = 1e-3;

impl Record {
    /// The record a bake made for `sky` leaves.
    pub fn of(sky: &Sky) -> Record {
        let f32s = |numbers: [f64; 3]| numbers.map(|number| number as f32);
        Record {
            suns: (sky.lights.iter())
                .map(|light| {
                    let way = Vec3::from_array(f32s(light.toward)).normalize_or_zero();
                    (way.to_array(), f32s(light.colour))
                })
                .collect(),
            soft_light: f32s(sky.soft_light.unwrap_or([0.0; 3])),
            width: sky.shadow_width.map(|width| width as f32),
        }
    }

    /// The text of `RECORD_FILE`.
    pub fn text(&self) -> String {
        let mut text = String::from(
            "# The sky this bake was made for: each sun's way and its colour, the colour of\n\
             # the soft light, and half the suns' width in radians.\n",
        );
        for ([x, y, z], [r, g, b]) in &self.suns {
            let _ = writeln!(text, "sun {x} {y} {z} {r} {g} {b}");
        }
        let [r, g, b] = self.soft_light;
        let _ = writeln!(text, "soft_light {r} {g} {b}");
        if let Some(width) = self.width {
            let _ = writeln!(text, "width {width}");
        }
        text
    }

    /// The record that `text` holds.
    pub fn parse(text: &str) -> Option<Record> {
        let mut record = Record::default();
        for line in text.lines().filter(|line| !line.starts_with('#')) {
            let mut words = line.split_whitespace();
            let Some(key) = words.next() else { continue };
            let numbers: Vec<f32> = words.map(str::parse).collect::<Result<_, _>>().ok()?;
            match (key, numbers.as_slice()) {
                ("sun", &[x, y, z, r, g, b]) => record.suns.push(([x, y, z], [r, g, b])),
                ("soft_light", &[r, g, b]) => record.soft_light = [r, g, b],
                ("width", &[width]) => record.width = Some(width),
                _ => return None,
            }
        }
        Some(record)
    }

    /// What of `sky` this bake was not made for, or none when they fit.
    pub fn misfit(&self, sky: &Sky) -> Option<String> {
        let now = Record::of(sky);
        let far = |a: &[f32; 3], b: &[f32; 3]| a.iter().zip(b).any(|(a, b)| (a - b).abs() > SAME);
        if self.suns.len() != now.suns.len() {
            return Some(format!(
                "it was made for {} suns and the sky has {}",
                self.suns.len(),
                now.suns.len()
            ));
        }
        let mut found = Vec::new();
        for (index, ((way, colour), (now_way, now_colour))) in
            self.suns.iter().zip(&now.suns).enumerate()
        {
            if far(way, now_way) {
                let degrees = Vec3::from_array(*way)
                    .angle_between(Vec3::from_array(*now_way))
                    .to_degrees();
                found.push(format!(
                    "sun {} stands {degrees:.1} degrees away",
                    index + 1
                ));
            }
            if far(colour, now_colour) {
                found.push(format!("sun {} has another colour", index + 1));
            }
        }
        if far(&self.soft_light, &now.soft_light) {
            found.push("the soft light has another colour".into());
        }
        if (self.width.unwrap_or(0.0) - now.width.unwrap_or(0.0)).abs() > SAME {
            found.push("the suns have another width".into());
        }
        (!found.is_empty()).then(|| found.join(", "))
    }
}
