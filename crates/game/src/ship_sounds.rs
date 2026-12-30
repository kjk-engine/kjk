//! The sounds of vehicles and ships: their engines, their guns, what shots hit and what breaks up.
//!
//! - The view of the shots asks for sounds that play once ([`ShipSounds`]). The engines come from
//!   the state of each craft, and so do the parts that begin to work or break.
//! - A sound comes from the player's own ship or from outside of it (`audio::HullWay`). The setting
//!   `sound.space` ([`SpaceSound`]) and the place of the camera say how much is left of both
//!   ([`passages`]). The hull around a cabin takes the high notes away.
//! - The mixer treats these sounds as all others (`sound::mix`). On the ground a wall muffles them,
//!   they come round it through a doorway, and the room has its echo. A sound that comes through a
//!   hull meets no walls of the area, because the area is then a room inside of the ship.
//! - Open space has no echo, and a room that kjk builds inside of a ship has a short one
//!   ([`room_of`]).
//! - Something that comes closer sounds higher, and something that goes away sounds lower
//!   ([`shift`]). In space sounds go up to 10 km far.
//! - A record names a sound file of the game, or one of the engines that kjk makes itself
//!   ([`engines`]).

mod engines;
#[cfg(feature = "probes")]
pub mod probes;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use audio::{Channel, Clip, Falloff, HullWay, Passage};
use bevy::prelude::*;
use bevy::tasks::AsyncComputeTaskPool;
use sim::craft::{Contact, CraftBody, CraftState, FittedPart, vehicle_buttons};
use sim::{SimId, Snapshot};
use vehicle_api::records::PartRecord;
use vehicle_api::{VehicleCatalog, VehicleDef};
use vfs::resolver::Resolver;

use crate::lifecycle_view::SceneCamera;
use crate::net_join::Joined;
use crate::scene::RenderOrigin;
use crate::script_fx::Loaded;
use crate::ship_inside;
use crate::sim_host::{OwnView, PresentedSnapshot, SceneSwap};
use crate::sound::{Added, Cue, Forget, Hold, Mixing};
use crate::vehicle_use::{Cockpit, DrawnCraft, DrawnCrafts, VehicleUse};
use crate::view_clock::view_ms;

const UNIT: f32 = asset_ja::UNIT;

/// The names of clips that this view brings into the bank begin with this.
const OWN_CLIPS: &str = "craft/";
/// A sound that plays once waits so long for its file, in milliseconds. A later one is out of
/// place.
const WAITS_MS: f64 = 500.0;
/// Sounds that would be softer than this are not played.
const LEAST_HEARD: f32 = 0.004;
/// The most engines that are heard at once. They are the loudest ones.
const MOST_ENGINES: usize = 8;
/// How loud an engine is while it idles, and how much louder it is at full work.
const IDLE_GAIN: f32 = 0.16;
const WORK_GAIN: f32 = 0.4;
/// How fast the clip of an engine plays while it idles, how much faster it plays at full work, and
/// how many times as fast with boost.
const IDLE_RATE: f32 = 0.72;
const WORK_RATE: f32 = 0.42;
const BOOST_RATE: f32 = 1.18;
/// The time in which an engine follows the lever, in seconds.
const FOLLOWS_S: f32 = 0.35;
/// The time in which an engine starts or stops, in seconds.
const STARTS_S: f32 = 0.8;
/// How fast the clip plays when the engine has just started, as a share of its usual speed.
const START_RATE: f32 = 0.55;
/// How loud a gun, a hit, a part and a ship that breaks up are.
const ONCE_GAIN: f32 = 0.9;

/// The speed of sound on the ground, in metres per second.
const SOUND_M_S: f32 = 343.0;
/// The speed of sound that ships in space are heard with. Ships are much faster than cars, so with
/// the real number every ship that comes closer would sound as high as possible.
const SOUND_IN_SPACE_M_S: f32 = 1_200.0;
/// The most that a sound becomes higher or lower by speed, as a factor.
const MOST_SHIFT: f32 = 2.0;
/// How far sounds go in space and on the ground, in metres.
const FAR_IN_SPACE_M: f32 = 10_000.0;
const FAR_M: f32 = 1_200.0;

/// What a hull leaves of the sounds of the own ship for somebody inside of it.
const THROUGH_THE_SHIP: Passage = Passage {
    gain: 0.7,
    cutoff_hz: 1_400.0,
};
/// What a hull leaves of the sounds from outside of it.
const THROUGH_THE_HULL: Passage = Passage {
    gain: 0.5,
    cutoff_hz: 700.0,
};
const SILENT: Passage = Passage {
    gain: 0.0,
    cutoff_hz: 700.0,
};

/// What the player hears of ships in space: the setting `sound.space`.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SpaceSound {
    /// Engines and guns are heard in space, as in the films.
    #[default]
    Cinematic,
    /// Only what reaches the listener through the own ship is heard.
    Cockpit,
    /// Space is silent. Somebody inside of a ship still hears this ship.
    Vacuum,
}

impl SpaceSound {
    /// The name of the setting.
    pub const KEY: &str = ui::screens::options::SPACE_SOUND;

    /// The style with this value of the setting. A value that nobody knows is the default.
    pub fn named(value: &str) -> Self {
        match value {
            "cockpit" => Self::Cockpit,
            "vacuum" => Self::Vacuum,
            _ => Self::Cinematic,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Cinematic => "cinematic",
            Self::Cockpit => "cockpit",
            Self::Vacuum => "vacuum",
        }
    }
}

/// What is left of the sounds of the own ship and of the sounds from outside. `is_space` says
/// whether the ship is in space, and `in_cabin` whether the camera is inside of the ship.
fn passages(style: SpaceSound, is_space: bool, in_cabin: bool) -> [Passage; 2] {
    match style {
        SpaceSound::Cockpit if is_space => [THROUGH_THE_SHIP, SILENT],
        SpaceSound::Vacuum if is_space && !in_cabin => [SILENT, SILENT],
        SpaceSound::Vacuum if is_space => [THROUGH_THE_SHIP, SILENT],
        _ if in_cabin => [THROUGH_THE_SHIP, THROUGH_THE_HULL],
        _ => [Passage::OPEN, Passage::OPEN],
    }
}

/// The kind of a room without a special echo (`audio::room::KINDS`).
const PLAIN_ROOM: u8 = 0;

/// The kind of room whose echo is heard (`audio::room::KINDS`), where the area itself says none.
/// `is_inside` says whether the area is a room that kjk builds inside of a ship. An area of the games
/// has its own echo, also when it is inside of a ship.
fn room_of(is_inside: bool, is_open_space: bool) -> Option<u8> {
    match (is_inside, is_open_space) {
        (true, _) => Some(PLAIN_ROOM),
        (false, true) => Some(audio::room::DRY),
        (false, false) => None,
    }
}

/// What makes a sound that plays once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Gun,
    Hit,
    Part,
    BreakUp,
}

impl Source {
    /// Within this distance the sound is as loud as it can be, in metres.
    const fn near_m(self, is_space: bool) -> f32 {
        match (self, is_space) {
            (Self::Gun | Self::Hit, true) => 120.0,
            (Self::Gun, false) => 40.0,
            (Self::Hit, false) => 30.0,
            (Self::Part, true) => 40.0,
            (Self::Part, false) => 10.0,
            (Self::BreakUp, true) => 400.0,
            (Self::BreakUp, false) => 120.0,
        }
    }
}

/// A sound of a vehicle that plays once.
#[derive(Debug, Clone)]
pub struct ShipSound {
    /// The name of the sound file of the game.
    pub file: String,
    pub source: Source,
    /// Where it is, in metres.
    pub at: Vec3,
    /// How fast the thing is that makes it, in metres per second.
    pub vel: Vec3,
    /// The craft that makes it, or that is hit.
    pub craft: Option<SimId>,
}

/// The sounds that the view of vehicles asks for in this frame.
#[derive(Resource, Default)]
pub struct ShipSounds(pub Vec<ShipSound>);

/// The sounds of vehicles for the mixer (`sound::mix`).
#[derive(Resource)]
pub(crate) struct ShipMix {
    /// What is left of the sounds of the own ship and of those from outside.
    pub passages: [Passage; 2],
    pub cues: Vec<Cue>,
    /// The engines. Each is known by its craft (`Hold::who`), however fast that is.
    pub loops: Vec<Hold>,
    /// The kind of room whose echo is heard, when the area does not say it.
    pub room: Option<u8>,
}

impl Default for ShipMix {
    fn default() -> Self {
        Self {
            passages: [Passage::OPEN; 2],
            cues: Vec::new(),
            loops: Vec::new(),
            room: None,
        }
    }
}

impl ShipMix {
    /// What a dump says about the sounds of vehicles.
    pub fn fact(&self, style: SpaceSound) -> serde_json::Value {
        let [own, outside] = self.passages.map(
            |passage| serde_json::json!({ "gain": passage.gain, "cutoff_hz": passage.cutoff_hz }),
        );
        let engines = self.loops.iter().map(|hold| {
            serde_json::json!({
                "name": hold.name,
                "craft": hold.who,
                "way": format!("{:?}", hold.hull),
                "gain": hold.gain,
                "rate": hold.rate,
            })
        });
        serde_json::json!({
            "style": style.name(),
            "own": own,
            "outside": outside,
            "room": self.room.map(audio::room::name),
            "engines": engines.collect::<Vec<_>>(),
        })
    }
}

/// A clip of this view.
struct Asked {
    /// The name that it has in the bank.
    name: String,
    clip: Loaded<Option<Clip>>,
    /// Whether it is a file of the game. Another area can have another file with this name.
    is_file: bool,
}

/// What the view remembers of a craft.
#[derive(Default)]
struct Kept {
    /// How far its engines have started, from 0 to 1.
    runs: f32,
    /// How hard they work, from 0 to 1.
    work: f32,
    /// The parts with sounds: whether each is broken, and how long it still waits.
    parts: Vec<(bool, u16)>,
    /// Whether its files were asked for.
    is_known: bool,
}

/// What the view keeps from one frame to the next.
#[derive(Default)]
pub(crate) struct View {
    generation: u32,
    clips: BTreeMap<String, Asked>,
    crafts: BTreeMap<SimId, Kept>,
    waiting: Vec<(ShipSound, f64)>,
    /// Whether the own ship was in space when the client last knew it.
    is_space: bool,
}

impl View {
    fn ask(&mut self, sound: &str, resolver: Option<&Arc<Resolver>>) {
        if self.clips.contains_key(sound) {
            return;
        }
        let (own, name) = (sound.to_string(), format!("{OWN_CLIPS}{sound}"));
        let engine = engines::named(sound);
        let is_file = engine.is_none();
        let resolver = resolver.cloned();
        let read = async move {
            if let Some(engine) = engine {
                return Some(engine.clip());
            }
            let bytes = crate::sound::kotor_file(resolver.as_deref()?, &own)?;
            Clip::kotor(&bytes).ok()
        };
        let clip = Loaded::Loading(AsyncComputeTaskPool::get().spawn(read));
        self.clips.insert(
            sound.to_string(),
            Asked {
                name,
                clip,
                is_file,
            },
        );
    }

    /// The name of the sound in the bank. The outer answer is none while it is read, and the inner
    /// one when the game has no such file.
    fn clip(&mut self, sound: &str, bank: &Mixing, added: &mut Added) -> Option<Option<String>> {
        let asked = self.clips.get_mut(sound)?;
        let Some(clip) = asked.clip.poll()? else {
            return Some(None);
        };
        let is_in =
            bank.has_clip(&asked.name) || added.0.iter().any(|(name, _)| *name == asked.name);
        if !is_in {
            added.0.push((asked.name.clone(), clip.clone()));
        }
        Some(Some(asked.name.clone()))
    }
}

/// Who hears, in metres.
struct Ear {
    at: Vec3,
    vel: Vec3,
    /// The ship that the player's character is in.
    ship: Option<SimId>,
    is_space: bool,
    passages: [Passage; 2],
}

impl Ear {
    fn way(&self, craft: Option<SimId>) -> HullWay {
        match craft.is_some() && craft == self.ship {
            true => HullWay::Own,
            false => HullWay::Outside,
        }
    }

    /// How loud a sound is at `at`, about as the mixer makes it. It is 0 when it comes a way that
    /// is silent.
    fn loudness(&self, at: Vec3, near_m: f32, way: HullWay) -> f32 {
        let [own, outside] = self.passages;
        let left = if way == HullWay::Own { own } else { outside }.gain;
        let away = self.at.distance(at);
        let far = self.far_m();
        if away >= far {
            return 0.0;
        }
        left * near_m / away.max(near_m) * (1.0 - away / far).max(0.0)
    }

    const fn far_m(&self) -> f32 {
        if self.is_space { FAR_IN_SPACE_M } else { FAR_M }
    }

    fn range(&self, near_m: f32) -> Falloff {
        Falloff::Range {
            near: near_m / UNIT,
            far: self.far_m() / UNIT,
            placed: true,
        }
    }

    fn shift(&self, at: Vec3, vel: Vec3) -> f32 {
        let speed = if self.is_space {
            SOUND_IN_SPACE_M_S
        } else {
            SOUND_M_S
        };
        shift((self.at, self.vel), (at, vel), speed)
    }
}

/// How many times as high something sounds for a listener. Both have a place and a speed, in
/// metres and metres per second, and `sound_m_s` is the speed of sound.
fn shift(listener: (Vec3, Vec3), source: (Vec3, Vec3), sound_m_s: f32) -> f32 {
    let way = (source.0 - listener.0).normalize_or_zero();
    let closing = (listener.1 - source.1).dot(way);
    let left = (sound_m_s - closing).max(sound_m_s / MOST_SHIFT);
    (sound_m_s / left).max(1.0 / MOST_SHIFT)
}

/// An engine that is heard.
struct Engine {
    loudness: f32,
    craft: SimId,
    sound: String,
    at: Vec3,
    near_m: f32,
    gain: f32,
    rate: f32,
    way: HullWay,
}

fn craft_in(snapshot: &Snapshot, id: SimId) -> Option<&CraftState> {
    let at = (snapshot.crafts).binary_search_by_key(&id, |(id, _)| *id);
    Some(&snapshot.crafts[at.ok()?].1)
}

/// Whether the engines of a craft run. They run as long as somebody flies it or sits in it. The
/// engines of a ship with rooms also run while its crew walks about in space.
fn runs(vehicle: &VehicleDef, state: &CraftState, body: &CraftBody) -> bool {
    let sits = || {
        let seats = state.seats.iter().flat_map(|seats| &seats.0);
        seats.into_iter().any(|seat| seat.occupant.is_some())
    };
    let has_crew = || {
        let is_flown = state.pilot.is_some() || state.helm.is_some() || state.travel.is_some();
        let has_rooms = vehicle.record.inside.is_some() && vehicle.is_in_space(body);
        is_flown || has_rooms || sits()
    };
    state.object.is_none()
        && !vehicle.is_fixed()
        && !matches!(body.contact, Contact::Docked(..))
        && !vehicle.is_disabled(state.systems.as_ref())
        && has_crew()
}

/// How hard the engines of a craft work, from 0 to 1.
pub fn work(state: &CraftState, body: &CraftBody) -> f32 {
    let control = &body.control;
    let keys = control.translate.iter().map(|asked| asked.unsigned_abs());
    let keys = f32::from(keys.max().unwrap_or(0)) / 127.0;
    let lever = f32::from(control.throttle) / 255.0;
    let top = state.stats.as_ref().map_or(0.0, |stats| stats.top_speed);
    let goes = if top > 0.0 {
        Vec3::from_array(body.body.vel).length() / top * 0.5
    } else {
        0.0
    };
    keys.max(lever).max(goes).min(1.0)
}

/// Whether the pilot of a craft boosts.
pub fn boosts(body: &CraftBody) -> bool {
    body.control.buttons & vehicle_buttons::BOOST != 0 && body.control.translate[0] > 0
}

/// Where the engines of a craft are, along its own axes, and their sound. There is none when all
/// of its engines are out of order. A vehicle without parts of the kind `engine` has its engine
/// built in at the rear.
fn engine_of<'c>(
    catalog: &'c VehicleCatalog,
    vehicle: &'c VehicleDef,
    state: &CraftState,
    body: &CraftBody,
) -> Option<(Vec3, &'c str)> {
    let model = catalog.tuning(body.tuning)?.model.id();
    let usual = (vehicle.record.engine_sound.as_deref()).unwrap_or(engines::usual(model));
    let fitted = state.systems.iter().flat_map(|systems| &systems.parts);
    let (mut has_any, mut sound, mut places) = (false, None, Vec::new());
    for part in fitted {
        let Some(record) = catalog.part(part.part).map(|part| &part.record) else {
            continue;
        };
        if record.kind != "engine" {
            continue;
        }
        has_any = true;
        if !part.on || part.hot || part.integrity == 0 {
            continue;
        }
        let mut points = vehicle.hardpoints.iter();
        places.extend(
            points
                .find(|point| point.id == part.hardpoint)
                .map(|point| Vec3::from_array(point.record.at)),
        );
        let own = (record.audio.get("engine")).or_else(|| record.audio.get("engine_loop"));
        sound = sound.or_else(|| own.map(String::as_str));
    }
    if places.is_empty() {
        let rear = vehicle.bounds.0[0] * 0.8;
        return (!has_any).then_some((Vec3::new(rear, 0.0, 0.0), usual));
    }
    let middle = places.iter().sum::<Vec3>() / places.len() as f32;
    Some((middle, sound.unwrap_or(usual)))
}

/// How many times as fast the clip of an engine plays for a vehicle of this size. The engines of
/// large ships sound lower.
fn pitch_of(vehicle: &VehicleDef) -> f32 {
    (10.0 / vehicle.reach.max(0.1)).powf(0.2).clamp(0.6, 1.3)
}

/// The sounds of a part that begins to work or breaks, by the change from `before`.
fn sounds_of_part<'r>(
    record: &'r PartRecord,
    part: &FittedPart,
    before: (bool, u16),
) -> Option<&'r String> {
    let (was_broken, waited_ms) = before;
    if part.integrity == 0 {
        return (!was_broken).then(|| record.audio.get("breaks")).flatten();
    }
    // The effect of a part begins when the part starts to wait.
    let begins = record.active.is_some() && part.wait_ms > waited_ms;
    begins.then(|| record.audio.get("active")).flatten()
}

/// The files that a craft can need.
fn files_of(
    catalog: &VehicleCatalog,
    vehicle: &VehicleDef,
    state: &CraftState,
) -> BTreeSet<String> {
    let mut files: BTreeSet<String> = vehicle.record.breaks_up_sound.iter().cloned().collect();
    for part in state.systems.iter().flat_map(|systems| &systems.parts) {
        let record = catalog.part(part.part).map(|part| &part.record);
        files.extend(record.iter().flat_map(|part| part.audio.values()).cloned());
        let shot = catalog.gun(part.part).map(|gun| &gun.shot.record);
        let of_shot = shot.iter().flat_map(|shot| [&shot.sound, &shot.hit_sound]);
        files.extend(of_shot.flatten().cloned());
    }
    files
}

/// Turns what the vehicles do into sounds for the mixer.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn play(
    (mut asked, mut mix, mut view): (ResMut<ShipSounds>, ResMut<ShipMix>, Local<View>),
    style: Res<SpaceSound>,
    (presented, swap): (Option<Res<PresentedSnapshot>>, Option<Res<SceneSwap>>),
    time: Res<Time>,
    (crafts, used, cockpit): (
        Option<Res<DrawnCrafts>>,
        Option<Res<VehicleUse>>,
        Option<Res<Cockpit>>,
    ),
    (own, joined): (Option<Res<OwnView>>, Option<Res<Joined>>),
    (cameras, origin): (
        Query<&GlobalTransform, SceneCamera>,
        Option<Res<RenderOrigin>>,
    ),
    (bank, mut added, mut forget): (Res<Mixing>, ResMut<Added>, ResMut<Forget>),
) {
    (mix.passages, mix.room) = ([Passage::OPEN; 2], None);
    let (Some(presented), Some(swap), Some(crafts)) = (presented, swap, crafts) else {
        asked.0.clear();
        *view = View::default();
        return;
    };
    let view = &mut *view;
    if swap.step_since(view.generation).is_some() {
        view.generation = swap.generation;
    }
    if view.generation != swap.generation {
        let mut clips = std::mem::take(&mut view.clips);
        let files = clips.values().filter(|asked| asked.is_file);
        forget.0.extend(files.map(|asked| asked.name.clone()));
        clips.retain(|_, asked| !asked.is_file);
        *view = View {
            generation: swap.generation,
            clips,
            ..View::default()
        };
    }
    let level = &swap.level;
    let flight = (own.as_ref()).and_then(|own| ship_inside::flight(own, level));
    let is_inside = sim::is_inside(level.name());
    mix.room = room_of(is_inside, level.is_open_space() && flight.is_none());
    if crafts.0.is_empty() && asked.0.is_empty() && view.waiting.is_empty() && flight.is_none() {
        view.crafts.clear();
        return;
    }
    let catalog = level.vehicles();
    let snapshot = presented.0.current();

    let sits_in = (used.as_ref()).and_then(|used| Some(used.seated?.vehicle));
    let ship = flight.as_ref().map(|flight| flight.ship).or(sits_in);
    if let Some(flight) = &flight {
        let cell = joined.and_then(|joined| joined.cells.is_open_space(flight.cell));
        view.is_space = cell.unwrap_or(view.is_space);
    } else {
        view.is_space = level.is_open_space();
    }
    let in_cabin = flight.is_some()
        || is_inside
        || (ship.is_some() && cockpit.is_some_and(|cockpit| cockpit.0 == ship));
    let passages = passages(*style, view.is_space, in_cabin);
    mix.passages = passages;
    let Some(camera) = cameras.iter().next() else {
        asked.0.clear();
        return;
    };
    let eye = crate::scene_camera::eye_of_with_origin(camera, origin.as_deref());
    let own_vel = match &flight {
        Some(flight) => flight.vel,
        None => (ship.and_then(|ship| crafts.0.get(&ship))).map_or(Vec3::ZERO, |craft| craft.vel),
    };
    let ear = Ear {
        at: eye.eye * UNIT,
        vel: own_vel,
        ship,
        is_space: view.is_space,
        passages,
    };

    // Somebody in a room does not see the own ship from outside, but hears it.
    let around = flight.as_ref().and_then(|flight| {
        let craft = DrawnCraft {
            vel: flight.vel,
            ..DrawnCraft::around(flight.state.body.as_ref()?)
        };
        Some((flight.ship, craft, &flight.state))
    });
    let outside = (own.as_ref()).and_then(|own| ship_inside::world_around(own, level));
    let drawn = crafts.0.iter().filter_map(|(id, craft)| {
        let there = || outside.and_then(|(outside, _)| craft_in(outside, *id));
        Some((*id, craft, craft_in(snapshot, *id).or_else(there)?))
    });
    let all = drawn.chain(
        around
            .as_ref()
            .map(|(id, craft, state)| (*id, craft, *state)),
    );

    let follows = 1.0 - (-time.delta_secs() / FOLLOWS_S).exp();
    let (mut engines, mut kept) = (Vec::new(), BTreeMap::new());
    for (id, craft, state) in all {
        // A creature that somebody rides has the sounds of a creature.
        let vehicle =
            (catalog.vehicle(craft.class)).filter(|vehicle| catalog.mount(vehicle.id).is_none());
        let (Some(vehicle), Some(body)) = (vehicle, &state.body) else {
            continue;
        };
        let mut own = view.crafts.remove(&id).unwrap_or_else(Default::default);
        let is_new = !own.is_known;
        if is_new {
            own.is_known = true;
            for file in files_of(catalog, vehicle, state) {
                view.ask(&file, swap.resolver.as_ref());
            }
        }
        let fitted = state.systems.iter().flat_map(|systems| &systems.parts);
        for (nth, part) in fitted.enumerate() {
            let now = (part.integrity == 0, part.wait_ms);
            let before = own.parts.get(nth).copied().unwrap_or(now);
            if own.parts.len() <= nth {
                own.parts.push(now);
            }
            own.parts[nth] = now;
            let Some(record) = catalog.part(part.part).map(|part| &part.record) else {
                continue;
            };
            if let Some(file) = sounds_of_part(record, part, before) {
                let mut points = vehicle.hardpoints.iter();
                let point = points.find(|point| point.id == part.hardpoint);
                let at = point.map_or(Vec3::ZERO, |point| Vec3::from_array(point.record.at));
                asked.0.push(ShipSound {
                    file: file.clone(),
                    source: Source::Part,
                    at: craft.at + craft.rot * at,
                    vel: craft.vel,
                    craft: Some(id),
                });
            }
        }
        let does_run = runs(vehicle, state, body);
        let (starts, follows) = match is_new {
            true => (1.0, 1.0),
            false => (time.delta_secs() / STARTS_S, follows),
        };
        own.runs = (own.runs + if does_run { starts } else { -starts }).clamp(0.0, 1.0);
        let engine = (own.runs > 0.0)
            .then(|| engine_of(catalog, vehicle, state, body))
            .flatten();
        if let Some((at, sound)) = engine {
            let works = if does_run { work(state, body) } else { 0.0 };
            own.work += (works - own.work) * follows;
            let at = craft.at + craft.rot * at;
            let way = ear.way(Some(id));
            let gain = (IDLE_GAIN + WORK_GAIN * own.work) * own.runs;
            let near_m = (vehicle.reach * 2.0).max(if ear.is_space { 25.0 } else { 4.0 });
            let loudness = ear.loudness(at, near_m, way) * gain;
            if loudness >= LEAST_HEARD {
                let boost = if boosts(body) { BOOST_RATE } else { 1.0 };
                engines.push(Engine {
                    loudness,
                    craft: id,
                    sound: sound.to_string(),
                    at,
                    near_m,
                    gain,
                    rate: (IDLE_RATE + WORK_RATE * own.work)
                        * START_RATE.lerp(1.0, own.runs)
                        * boost
                        * pitch_of(vehicle)
                        * ear.shift(at, craft.vel),
                    way,
                });
            }
        } else {
            (own.runs, own.work) = (0.0, 0.0);
        }
        kept.insert(id, own);
    }
    view.crafts = kept;

    engines.sort_by(|a, b| (b.loudness.total_cmp(&a.loudness)).then(a.craft.cmp(&b.craft)));
    engines.truncate(MOST_ENGINES);
    for engine in engines {
        view.ask(&engine.sound, swap.resolver.as_ref());
        let Some(Some(name)) = view.clip(&engine.sound, &bank, &mut added) else {
            continue;
        };
        mix.loops.push(Hold {
            who: Some(engine.craft.0.into()),
            falloff: ear.range(engine.near_m),
            gain: engine.gain,
            rate: f64::from(engine.rate),
            hull: engine.way,
            ..Hold::at(name, engine.at / UNIT)
        });
    }

    let now_ms = view_ms(&presented.0);
    let mut waiting = std::mem::take(&mut view.waiting);
    waiting.extend(asked.0.drain(..).map(|sound| (sound, now_ms)));
    for (sound, since_ms) in waiting {
        let (near_m, way) = (sound.source.near_m(ear.is_space), ear.way(sound.craft));
        if ear.loudness(sound.at, near_m, way) < LEAST_HEARD {
            continue;
        }
        view.ask(&sound.file, swap.resolver.as_ref());
        match view.clip(&sound.file, &bank, &mut added) {
            Some(Some(name)) => {
                mix.cues.push(Cue {
                    channel: Channel::Auto,
                    falloff: ear.range(near_m),
                    gain: ONCE_GAIN,
                    rate: f64::from(ear.shift(sound.at, sound.vel)),
                    hull: way,
                    ..Cue::at(name, sound.at / UNIT, now_ms as f32)
                });
            }
            Some(None) => {}
            None if (now_ms - since_ms).abs() < WAITS_MS => view.waiting.push((sound, since_ms)),
            None => {}
        }
    }
}
