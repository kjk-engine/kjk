//! The fight's sounds, from the presented snapshots alone: a view asks for
//! a sound at a moment of the game (`Cues`), and the mixer (`audio`)
//! starts it when the view's clock reaches that moment, placed for the
//! camera as JA places a sound for its view; the player's own sounds are
//! not placed. A window plays to the sound device. A headless run captures
//! the mix to `audio.wav` in its run folder, so `record`'s videos have their
//! sound. The file starts at the game's time when the run's sound began,
//! not at the game's 0 ms. After a save is loaded, the game's clock can be
//! many hours in, and silence from 0 ms up to it would fill gigabytes.
//!
//! Sounds go by the names JA's code gives them
//! (`sound/weapons/saber/saberhit1.wav`); one that is not there as a WAV is
//! read as the MP3 of the same name, as JA reads it (most of its sounds are
//! MP3s).

use std::collections::{BTreeMap, BTreeSet};

use audio::wav::WavFile;
use audio::{
    Bed, Bus, CAPTURE_RATE, Clip, Emitter, Holder, Listener, Mixer, Output, Sound, Stream,
};
pub use audio::{Channel, Falloff, HullWay, Way, room};
use bevy::prelude::*;
use console::{AudioMarks, DumpDue, DumpFacts, GameClock, RunFolder};
use sim::{Seat, SimId, Snapshot};
use store::{Key, Store};
use vfs::resolver::Resolver;

use crate::lifecycle_view::SceneCamera;
use crate::scene::Headless;
use crate::ship_sounds::{self, ShipMix, ShipSounds, SpaceSound};
use crate::sim_host::{OwnSeat, PresentedSnapshot, Waited, shown_ms};
use crate::teardown::SessionResources;
use crate::viewer_ja::Files;

pub mod round;
pub mod walls;
use walls::{Before, Hearing, Place, Reach, Walls};

const UNIT: f32 = asset_ja::UNIT;
/// Where walls are looked for in front of a character's sound (metres): its
/// chest, so that stairs and low curbs do not muffle its footsteps. How loud
/// the sound is and from which side goes by where the sound is.
fn chest(current: Option<&Snapshot>, who: SimId) -> Option<[f32; 3]> {
    Some(chest_at(current?.get(who)?.position))
}

/// The chest of a character who stands at `position` (metres).
pub(crate) fn chest_at([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, y, z + 0.35]
}

/// The sounds the views ask for, decoded once, by name, and those that
/// could not be read.
#[derive(Default)]
pub struct Bank {
    clips: BTreeMap<String, Clip>,
    not_read: Vec<String>,
}

/// Reads and decodes `names`; those not found or not decoded go to the
/// notes.
pub fn load(
    files: &Files,
    names: impl IntoIterator<Item = impl AsRef<str>>,
    notes: &mut Vec<String>,
) -> Bank {
    let mut bank = Bank::default();
    let store = Store::open();
    let names: Vec<String> = names
        .into_iter()
        .map(|name| name.as_ref().to_ascii_lowercase())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let clips = session::load_map(&names, |name| {
        let bytes = files.read(name).or_else(|| {
            let stem = name.strip_suffix(".wav")?;
            files.read(&format!("{stem}.mp3"))
        });
        bytes.map(|bytes| decoded(store.as_ref(), &bytes))
    });
    for (name, clip) in names.into_iter().zip(clips) {
        bank.put(name, clip);
    }
    if !bank.not_read.is_empty() {
        notes.push(format!("sounds not read: {}", bank.not_read.join(", ")));
    }
    bank
}

/// A KOTOR sound's file by resref (`Resolver::sound`).
pub fn kotor_file(resolver: &Resolver, resref: &str) -> Option<Vec<u8>> {
    resolver.sound(resref)?.read().ok()
}

/// A KOTOR music track's file by resref (`Resolver::music`).
pub fn kotor_music_file(resolver: &Resolver, resref: &str) -> Option<Vec<u8>> {
    resolver.music(resref)?.read().ok()
}

/// Whether KOTOR's sounds and music can be the file `bytes`. It decodes the
/// start of the file. The error says why the game cannot play it.
pub fn check_kotor_file(bytes: &[u8]) -> Result<(), String> {
    audio::Stream::kotor(bytes).map(drop)
}

impl Bank {
    /// Merges another loaded sound bank into this one.
    pub fn extend(&mut self, other: Bank) {
        self.clips.extend(other.clips);
        self.not_read.extend(other.not_read);
    }

    /// Whether `name` is loaded in this sound bank.
    pub fn has_clip(&self, name: &str) -> bool {
        self.clips.contains_key(name)
    }

    /// KOTOR 1's sounds by resref (WAVs), named `k1/<resref>`.
    pub fn load_kotor(
        &mut self,
        resolver: Option<&Resolver>,
        resrefs: &[&str],
        notes: &mut Vec<String>,
    ) {
        let lost = self.not_read.len();
        let clips = session::load_map(resrefs, |resref| {
            resolver
                .and_then(|r| kotor_file(r, resref))
                .map(|bytes| Clip::kotor(&bytes))
        });
        for (resref, clip) in resrefs.iter().zip(clips) {
            self.put(format!("k1/{}", resref.to_ascii_lowercase()), clip);
        }
        if self.not_read.len() > lost {
            notes.push(format!(
                "KOTOR sounds not read: {}",
                self.not_read[lost..].join(", ")
            ));
        }
    }

    /// Makes `name` play the clip of `fallback` when `name` itself was not
    /// read.
    pub fn stand_in(&mut self, name: &str, fallback: &str) {
        if !self.clips.contains_key(name)
            && let Some(clip) = self.clips.get(fallback).cloned()
        {
            self.clips.insert(name.to_string(), clip);
        }
    }

    fn put(&mut self, name: String, clip: Option<Result<Clip, String>>) {
        match clip {
            Some(Ok(clip)) => {
                self.clips.insert(name, clip);
            }
            Some(Err(error)) => self.not_read.push(format!("{name} ({error})")),
            None => self.not_read.push(name),
        }
    }
}

/// `bytes` decoded, from the store when decoded before (MP3s took about a
/// millisecond each, a hundred and more of them a run), keyed by the
/// bytes themselves.
fn decoded(store: Option<&Store>, bytes: &[u8]) -> Result<Clip, String> {
    let Some(store) = store else {
        return Clip::decode(bytes);
    };
    let key = Key::of(&format!("clip/{}", Clip::VERSION), &[bytes]);
    if let Some(clip) = store
        .get(CLIPS, &key)
        .and_then(|stored| Clip::from_encoded(&stored))
    {
        return Ok(clip);
    }
    let clip = Clip::decode(bytes)?;
    let _ = store.put(CLIPS, &key, &clip.encode());
    Ok(clip)
}

const CLIPS: &str = "import/sound/clip";

/// A sound a view asks for: by name, where (units), whose, in which of its
/// slots, whether it follows its character, at which moment (the view's
/// ms), how it falls off, at what gain and speed (`audio::Sound`).
pub struct Cue {
    pub name: String,
    pub at: Vec3,
    pub entity: Option<SimId>,
    pub channel: Channel,
    pub follows: bool,
    pub ms: f32,
    pub falloff: Falloff,
    pub gain: f32,
    pub rate: f64,
    /// A sound object's, which may stand inside a wall (`walls::open_side`).
    pub object: bool,
    /// How it comes through the hull of the ship that the listener is in.
    pub hull: HullWay,
}

impl Cue {
    /// A sound of nobody's, where it began.
    pub fn at(name: String, at: Vec3, ms: f32) -> Cue {
        Cue {
            name,
            at,
            entity: None,
            channel: Channel::Auto,
            follows: false,
            ms,
            falloff: Falloff::Normal,
            gain: 1.0,
            rate: 1.0,
            object: false,
            hull: HullWay::Direct,
        }
    }
}

/// The sounds asked for since the last frame.
#[derive(Resource, Default)]
pub struct Cues(pub Vec<Cue>);

/// A loop a view keeps playing this frame, by name, where (units), how it
/// falls off and at what gain.
pub struct Hold {
    pub name: String,
    pub at: Vec3,
    /// Whose it is, by a number that stays the same from frame to frame: it
    /// is then one sound however far it moves. Without one, the loop of this
    /// name nearest to where one was a frame ago is the same.
    pub who: Option<u64>,
    /// Where walls are looked for (units), if not where it is.
    pub core: Option<Vec3>,
    pub falloff: Falloff,
    pub gain: f32,
    /// How fast it plays (1 as recorded).
    pub rate: f64,
    /// A sound object's, which may stand inside a wall (`walls::open_side`).
    pub object: bool,
    /// The player's own, which is where the listener is: no wall hides it, and
    /// it comes round none.
    pub own: bool,
    /// How it comes through the hull of the ship that the listener is in.
    pub hull: HullWay,
}

impl Hold {
    pub fn at(name: String, at: Vec3) -> Hold {
        Hold {
            name,
            at,
            who: None,
            core: None,
            falloff: Falloff::Normal,
            gain: 1.0,
            rate: 1.0,
            object: false,
            own: false,
            hull: HullWay::Direct,
        }
    }
}

/// The beds held this frame, by name, with what they play
/// (`audio::Mixer::bed`).
#[derive(Resource, Default)]
pub struct Beds(pub Vec<(String, Stream, Bed)>);

/// The loops held this frame (`audio::Mixer::hold`).
#[derive(Resource, Default)]
pub struct Loops(pub Vec<Hold>);

/// Clips a view read itself (a conversation's voiced lines), by name, for
/// the bank before this frame's cues.
#[derive(Resource, Default)]
pub struct Added(pub Vec<(String, Clip)>);

/// Clips to take out of the bank before this frame's (a module's sounds
/// once it is left).
#[derive(Resource, Default)]
pub struct Forget(pub Vec<String>);

/// One immediate interface or 2D sound request (`Now`).
#[derive(Debug, Clone, PartialEq)]
pub struct NowSound {
    pub name: String,
    pub gain: f32,
    pub rate: f64,
}

impl NowSound {
    pub fn with_gain_rate(name: String, gain: f32, rate: f64) -> Self {
        Self { name, gain, rate }
    }
}

impl From<String> for NowSound {
    fn from(name: String) -> Self {
        Self {
            name,
            gain: 1.0,
            rate: 1.0,
        }
    }
}

impl From<&str> for NowSound {
    fn from(name: &str) -> Self {
        Self::from(name.to_string())
    }
}

/// Interface and 2D sounds (by bank name) to start now, heard alike everywhere,
/// whatever waits (`Mixer::play_now`); clips not yet in the bank come in
/// `Added`.
#[derive(Resource, Default)]
pub struct Now(pub Vec<NowSound>);

/// The beds playing after the last mix (not those played to their end).
#[derive(Resource, Default)]
pub struct Sounding(pub BTreeSet<String>);

/// The mix's clock after the last mix (ms), which a view that has no game to go
/// by times its cues with. `None` while there is no mix.
#[derive(Resource, Default)]
pub struct MixClock(pub Option<f64>);

/// Characters' slots to silence now, before this frame's cues (a voiced
/// line cut short).
#[derive(Resource, Default)]
pub struct Hush(pub Vec<(SimId, Channel)>);

/// Slots to silence now for everyone, before this frame's cues: the barks'
/// voices when a conversation's line begins (`Channel::Bark`).
#[derive(Resource, Default)]
pub struct HushAll(pub Vec<Channel>);

/// Each part of the mix's volume (0 silent, 1 as mixed), as the options
/// set them (`settings`); all 1 where there are no options.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct Volumes(pub BTreeMap<Bus, f32>);

impl Default for Volumes {
    fn default() -> Volumes {
        Volumes(Bus::ALL.into_iter().map(|bus| (bus, 1.0)).collect())
    }
}

/// How loud the room's echo is (`Mixer::set_echo`), as the options set it
/// (`settings`); none where there are no options.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq)]
pub struct RoomEcho(pub f32);

/// The room whose echo is heard, as `LoadedScene::rooms`, and the kind of room
/// it is (`audio::room::KINDS`). As in both executables it is the controlled
/// character's room, and the camera's in a conversation. A minigame parks the
/// character in one room, and a viewer has none, so they go by the camera, too.
/// Over no floor, such as a gap between two rooms, it stays the last room, as in
/// the executables. `None` before the first one, and with no area.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeardRoom(pub Option<(usize, u8)>);

/// A room heard in place of that one (`HeardRoom`): Studio plays a sound
/// object as it sounds where it stands, wherever the camera is.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeldRoom(pub Option<u8>);

/// How the world's sounds are placed (`Mixer::set_headphones`), as the options
/// set it (`settings`).
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Headphones {
    /// For speakers.
    #[default]
    Off,
    /// For headphones.
    On,
    /// For headphones while the sound device says that it is some.
    Automatic,
}

/// A listener who hears in place of the camera: Studio's, who stands in the
/// level.
#[derive(Resource, Default)]
pub struct HeldListener(pub Option<Stands>);

/// Where a `HeldListener` stands: the eye with its left and its up, and what
/// is round them.
pub struct Stands {
    pub eye: crate::scene_camera::Eye,
    pub standing: Option<std::sync::Arc<Standing>>,
}

/// A level that stands still: its walls with the state of each door, and the
/// floor that ways round them are looked for on, with the doors that are shut.
pub struct Standing {
    pub walls: std::sync::Arc<collision::Level>,
    pub doors: Vec<u8>,
    pub floor: Option<std::sync::Arc<collision::nav::NavMesh>>,
    pub shut: BTreeSet<u32>,
}

impl Standing {
    /// The floor for `round::Rounds`.
    pub fn floor(&self) -> Option<round::Floor<'_>> {
        let mesh = self.floor.as_deref()?;
        let shut = &self.shut;
        Some(round::Floor { mesh, shut })
    }
}

/// The doors that are shut in `current`, by their number in the level.
fn shut_doors(current: Option<&Snapshot>) -> BTreeSet<u32> {
    let entities = current.iter().flat_map(|current| &current.entities);
    entities
        .filter_map(|entity| match (entity.kind, entity.object) {
            (sim::Kind::Object(sim::module::ObjectKind::Door, index), Some(door)) => {
                (door.state == 0).then_some(index)
            }
            _ => None,
        })
        .collect()
}

/// How far the character or the camera moves before the room is looked for
/// again (metres).
const ROOM_STEP: f32 = 0.1;

/// Where the heard room is looked for: at the `character`, or at the `camera`
/// where the camera `films` (a conversation, a minigame) or there is no
/// character.
fn room_spot(films: bool, character: Option<Vec3>, camera: Option<Vec3>) -> Option<Vec3> {
    character.filter(|_| !films).or(camera)
}

/// Who the world is heard by: the controlled character, or the camera where it
/// films a conversation or a minigame, and in a viewer. The room's echo
/// (`HeardRoom`) and the walls before a sound (`walls`) go by it. How far off a
/// sound is and from which side it comes always goes by the camera.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq)]
pub struct HeardBy {
    /// The camera films a conversation or a minigame.
    films: bool,
    /// The character's ear (metres), where it is the one who hears.
    pub ear: Option<Vec3>,
}

/// Finds who hears (`HeardBy`).
fn find_ear(
    character: Option<Res<crate::scene::ControlledAt>>,
    minigame: Option<Res<crate::minigame_view::MinigameView>>,
    presented: Option<Res<PresentedSnapshot>>,
    seat: Option<Res<OwnSeat>>,
    watching: Option<Res<crate::dialogue_view::Watching>>,
    mut heard: ResMut<HeardBy>,
) {
    let seat = seat.map_or(Seat(0), |seat| seat.0);
    let current = presented.as_ref().map(|presented| presented.0.current());
    let followed = watching.and_then(|watching| watching.0);
    let talks = current
        .is_some_and(|current| crate::dialogue_view::shown(current, seat, followed).is_some());
    let films = talks || minigame.is_some_and(|view| view.is_drawn());
    // With no body to stand in, `ControlledAt` is the floor under the camera.
    let stands = !crate::walk::on() && current.is_some_and(|current| current.body(seat).is_some());
    let ear = (character.filter(|_| stands && !films))
        .and_then(|at| at.0)
        .map(|feet| feet + Vec3::Z * walls::EAR_M);
    heard.set_if_neq(HeardBy { films, ear });
}

/// Finds the room whose echo is heard (`HeardRoom`).
fn find_room(
    primary: crate::scene::PrimaryScene,
    cameras: Query<&GlobalTransform, SceneCamera>,
    origin: Option<Res<crate::scene::RenderOrigin>>,
    character: Option<Res<crate::scene::ControlledAt>>,
    by: Res<HeardBy>,
    mut heard: ResMut<HeardRoom>,
    mut last: Local<Option<(u64, Vec3)>>,
) {
    let Some(scene) = primary.get() else {
        *last = None;
        heard.set_if_neq(HeardRoom(None));
        return;
    };
    let camera = (cameras.iter().next()).map(|camera| {
        crate::scene_camera::eye_of_with_origin(camera, origin.as_deref()).eye * UNIT
    });
    let Some(at) = room_spot(by.films, character.and_then(|at| at.0), camera) else {
        return;
    };
    let rev = primary.rev();
    let new = last.is_none_or(|(last, _)| last != rev);
    if !new && last.is_some_and(|(_, last)| last.distance(at) < ROOM_STEP) {
        return;
    }
    *last = Some((rev, at));
    if let Some(room) = crate::scene::room_at_z(&scene.rooms, at) {
        let kind = scene.acoustics.get(room).copied();
        heard.set_if_neq(HeardRoom(kind.map(|kind| (room, kind))));
    } else if new {
        heard.set_if_neq(HeardRoom(None));
    }
}

/// The environment variable that silences every part of the mix (`kjk
/// --mute` sets it), the settings' volumes untouched.
pub const MUTE: &str = "KJK_MUTE";

fn muted() -> bool {
    static MUTED: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os(MUTE).is_some_and(|value| value != "0"));
    *MUTED
}

/// Its systems; a session comes in with `install`.
pub struct SoundPlugin;

/// The mix goes by the scene's clock where no game runs (a viewer: the
/// weather's thunder), so a headless viewer's `audio.wav` keeps step with
/// its `record`.
#[derive(Resource)]
pub struct SceneClock;

/// The menu's mixer (`SoundPlugin::dormant`), on a window's device; none
/// headless (what the views ask for is let go each frame). A run that put
/// its own in first keeps it.
fn install_menu(app: &mut World) {
    if app.contains_resource::<Mixing>() {
        return;
    }
    let opening = (!app.resource::<Headless>().0).then(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(open_mixer(Output::Device));
        });
        std::sync::Mutex::new(rx)
    });
    app.insert_resource(Mixing {
        mixer: None,
        opening,
        bank: Bank::default(),
        capture: None,
        asked: BTreeMap::new(),
        unknown: BTreeSet::new(),
        cued: Default::default(),
        started: Started::default(),
        one_shot: OneShotSlot::default(),
        walls: Walls::default(),
        generation: 0,
    });
}

/// A mixer on `output`, or `None` with a warning when it cannot open. The
/// sound device it opened is logged, so a player's report says which one
/// it was and how it was fed. A mixer that found no device still opens and
/// logs why, and plays once a device appears.
fn open_mixer(output: Output) -> Option<Mixer> {
    Mixer::new(output)
        .inspect(|mixer| {
            if let Some(device) = mixer.device() {
                info!(target: "sound", "{device}");
            }
        })
        .inspect_err(|error| warn!(target: "sound", "no sound: {error}"))
        .ok()
}

/// Resets the sound mixer and clears all session clips/queues when returning
/// to the main menu, keeping the audio output device stream alive on windowed
/// runs so switching sessions never blocks re-opening the audio backend.
pub(crate) fn uninstall(world: &mut World) {
    let headless = world
        .get_resource::<Headless>()
        .is_some_and(|headless| headless.0);
    if let Some(mut existing) = world.get_resource_mut::<Mixing>() {
        if let Some(mixer) = &mut existing.mixer {
            mixer.reset();
        }
        existing.bank = Bank::default();
        existing.asked.clear();
        existing.unknown.clear();
        existing.cued.clear();
        existing.started = Started::default();
        existing.walls.clear();
        if headless {
            existing.capture = None;
        }
    }
    if headless && let Some(mut marks) = world.get_resource_mut::<AudioMarks>() {
        marks.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<Cues>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<Loops>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<Beds>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<Forget>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<Added>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<Hush>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<HushAll>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<Now>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<Sounding>() {
        r.0.clear();
    }
    crate::ui_sounds::reset_bank(world);
}

/// A session's sounds, put into `app`: the mixer opens on the window's
/// device (headless: captured to the run's `audio.wav`). Reuses an open or
/// in-flight menu device stream on windowed runs so switching sessions does
/// not block on re-opening CoreAudio.
pub fn install(app: &mut World, bank: Bank) {
    let headless = app.resource::<Headless>().0;
    if !headless
        && let Some(mut existing) = app.get_resource_mut::<Mixing>()
        && existing.capture.is_none()
        && (existing.mixer.is_some() || existing.opening.is_some())
    {
        if let Some(mixer) = &mut existing.mixer {
            mixer.reset();
        }
        existing.bank = bank;
        existing.asked.clear();
        existing.unknown.clear();
        existing.cued.clear();
        existing.started = Started::default();
        existing.walls.clear();
        for res in [
            |w: &mut World| {
                if let Some(mut r) = w.get_resource_mut::<Cues>() {
                    r.0.clear();
                }
            },
            |w: &mut World| {
                if let Some(mut r) = w.get_resource_mut::<Loops>() {
                    r.0.clear();
                }
            },
            |w: &mut World| {
                if let Some(mut r) = w.get_resource_mut::<Beds>() {
                    r.0.clear();
                }
            },
            |w: &mut World| {
                if let Some(mut r) = w.get_resource_mut::<Forget>() {
                    r.0.clear();
                }
            },
            |w: &mut World| {
                if let Some(mut r) = w.get_resource_mut::<Added>() {
                    r.0.clear();
                }
            },
            |w: &mut World| {
                if let Some(mut r) = w.get_resource_mut::<Hush>() {
                    r.0.clear();
                }
            },
            |w: &mut World| {
                if let Some(mut r) = w.get_resource_mut::<HushAll>() {
                    r.0.clear();
                }
            },
            |w: &mut World| {
                if let Some(mut r) = w.get_resource_mut::<Now>() {
                    r.0.clear();
                }
            },
            |w: &mut World| {
                if let Some(mut r) = w.get_resource_mut::<Sounding>() {
                    r.0.clear();
                }
            },
        ] {
            res(app);
        }
        crate::ui_sounds::reset_bank(app);
        return;
    }
    let folder = app.resource::<RunFolder>().0.clone();
    let output = if headless {
        Output::Capture
    } else {
        Output::Device
    };
    // The menu's mixer lets the device go first: an ALSA device without a
    // sound server plays for one program stream at a time.
    app.remove_resource::<Mixing>();
    let mixer = open_mixer(output);
    let capture = (mixer.is_some() && headless)
        .then(|| WavFile::create(&folder.join(console::AUDIO), CAPTURE_RATE))
        .and_then(|made| {
            made.inspect_err(|error| warn!(target: "sound", "no {}: {error}", console::AUDIO))
                .ok()
        });
    // A new session's capture starts a new file, so the marks of the last
    // file no longer say anything about it.
    if capture.is_some()
        && let Some(mut marks) = app.get_resource_mut::<AudioMarks>()
    {
        marks.0.clear();
    }
    app.insert_resource(Mixing {
        mixer,
        opening: None,
        bank,
        capture,
        asked: BTreeMap::new(),
        unknown: BTreeSet::new(),
        cued: Default::default(),
        started: Started::default(),
        one_shot: OneShotSlot::default(),
        walls: Walls::default(),
        generation: 0,
    });
    crate::ui_sounds::reset_bank(app);
}

#[derive(Resource)]
pub(crate) struct Mixing {
    /// `None` when no sound can be made (no device).
    mixer: Option<Mixer>,
    opening: Option<std::sync::Mutex<std::sync::mpsc::Receiver<Option<Mixer>>>>,
    bank: Bank,
    capture: Option<WavFile>,
    /// Sounds the views asked for, by name without its number.
    asked: BTreeMap<String, usize>,
    /// Names asked for that the bank has not.
    unknown: BTreeSet<String>,
    /// The last `CUED_KEPT` sounds started: when (the view's ms) and which,
    /// for dumps.
    cued: std::collections::VecDeque<(f32, String)>,
    started: Started,
    one_shot: OneShotSlot,
    walls: Walls,
    /// The `SceneSwap::generation` of the scene that was heard last.
    generation: u32,
}

impl Mixing {
    /// Whether clip `name` is loaded in the active session's sound bank.
    pub(crate) fn has_clip(&self, name: &str) -> bool {
        self.bank.has_clip(name)
    }
}

/// How many of the sounds last started a dump lists (`Mixing::cued`).
const CUED_KEPT: usize = 256;

/// A sound's name without its extension and its number (`metal_step` for
/// `metal_step3.mp3`).
fn stem(name: &str) -> &str {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    stem.trim_end_matches(char::is_numeric)
}

/// When each character or object last started each sound (the view's ms),
/// by the sound's name without its number (`stem`). One does not start the
/// same sound again within `rules::engine::sounds::SAME_GAP_MS`, as in
/// Quake 3, whose sound code JA's is built on. A sound asked for on every
/// frame (issue 415) is heard once in each gap.
#[derive(Default)]
pub struct Started(BTreeMap<(u32, String), f32>);

impl Started {
    /// The most it remembers before it forgets those past the gap.
    const KEPT: usize = 4096;

    /// Whether `entity` may start the sound `stem` at `ms`. A sound that
    /// starts is remembered.
    pub fn first(&mut self, entity: u32, stem: &str, ms: f32) -> bool {
        let gap = rules::engine::sounds::SAME_GAP_MS as f32;
        let key = (entity, stem.to_string());
        if self
            .0
            .get(&key)
            .is_some_and(|&last| (ms - last).abs() < gap)
        {
            return false;
        }
        self.0.insert(key, ms);
        if self.0.len() > Self::KEPT {
            self.0.retain(|_, last| (ms - *last).abs() < gap);
        }
        true
    }
}

/// Tracks the shared global `Channel::OneShot` slot (`m_pOneShotStream` in
/// K1/TSL for `c_`/`p_`/`n_` 3D scripted `PlaySound` cues). A different sound
/// cuts off the active one as the executables do; a duplicate of the same
/// sound while it is still playing is dropped rather than stutter-restarted.
#[derive(Default)]
pub struct OneShotSlot {
    playing: Option<(String, f64, f64)>,
}

impl OneShotSlot {
    pub fn clear(&mut self) {
        self.playing = None;
    }

    pub fn forget(&mut self, name: &str) {
        if self
            .playing
            .as_ref()
            .is_some_and(|(active, ..)| active == name)
        {
            self.playing = None;
        }
    }

    /// Whether an audible `Channel::OneShot` cue `name` starting at `at_ms`
    /// (lasting `duration_ms`) should play.
    pub fn allow(&mut self, name: &str, at_ms: f64, duration_ms: f64) -> bool {
        if let Some((ref active, start_ms, end_ms)) = self.playing
            && active == name
            && at_ms >= start_ms
            && at_ms < end_ms
        {
            return false;
        }
        self.playing = Some((name.to_string(), at_ms, at_ms + duration_ms.max(0.0)));
        true
    }
}

/// The most the heard clock moves in one frame without a jump (ms). A frame
/// makes up only a few game steps, which is well under a second. A bigger
/// move, forward or back, means the game's clock jumped, such as when a save
/// was loaded. The mix then starts over at the new time instead of mixing
/// the hours in between.
const MOST_STEP_MS: f64 = 5_000.0;

impl Plugin for SoundPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Cues>()
            .init_resource::<Loops>()
            .init_resource::<Beds>()
            .init_resource::<Forget>()
            .init_resource::<Sounding>()
            .init_resource::<MixClock>()
            .init_resource::<Added>()
            .init_resource::<Hush>()
            .init_resource::<HushAll>()
            .init_resource::<Now>()
            .init_resource::<Volumes>()
            .init_session_resource::<ShipSounds>()
            .init_session_resource::<ShipMix>()
            .init_resource::<SpaceSound>()
            .init_resource::<RoomEcho>()
            .init_resource::<HeardBy>()
            .init_resource::<HeardRoom>()
            .init_resource::<HeldRoom>()
            .init_resource::<Headphones>()
            .init_resource::<HeldListener>()
            // After the views have asked, in `PostUpdate`.
            .add_systems(
                Last,
                (
                    clock,
                    find_ear,
                    find_room,
                    ship_sounds::play.in_set(crate::crafts_around::CraftViews),
                    mix,
                )
                    .chain()
                    .run_if(resource_exists::<Mixing>),
            );
        install_menu(app.world_mut());
    }
}

/// Keeps the sound that started for a dump, and forgets the oldest one.
fn note(cued: &mut std::collections::VecDeque<(f32, String)>, started: (f32, String)) {
    if cued.len() == CUED_KEPT {
        cued.pop_front();
    }
    cued.push_back(started);
}

/// The game's time the view shows, for `film`.
fn clock(
    presented: Option<Res<PresentedSnapshot>>,
    waited: Option<Res<Waited>>,
    mut clock: ResMut<GameClock>,
) {
    clock.0 = presented.map(|presented| shown_ms(&presented.0, waited.as_deref()));
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn mix(
    (presented, swap): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<crate::sim_host::SceneSwap>>,
    ),
    time: Res<Time<Real>>,
    seat: Option<Res<OwnSeat>>,
    mut mixing: ResMut<Mixing>,
    (behind, walls_behind, shut_doorways): (
        Option<Res<crate::behind::People>>,
        Option<Res<crate::doorway_walls::WallsBehind>>,
        Option<Res<crate::doorways::ShutDoorways>>,
    ),
    (mut cues, mut loops, mut beds, mut hush_all): (
        ResMut<Cues>,
        ResMut<Loops>,
        ResMut<Beds>,
        ResMut<HushAll>,
    ),
    (mut added, mut hush, mut forget, mut sounding, mut mixed): (
        ResMut<Added>,
        ResMut<Hush>,
        ResMut<Forget>,
        ResMut<Sounding>,
        ResMut<MixClock>,
    ),
    (mut heard_now, mut ships, space): (ResMut<Now>, ResMut<ShipMix>, Res<SpaceSound>),
    cameras: Query<&GlobalTransform, SceneCamera>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
    (waited, showing): (Option<Res<Waited>>, Option<Res<crate::movie_view::Showing>>),
    frozen: Option<Res<crate::sim_host::Frozen>>,
    (volumes, echo, headphones, by, room, held_room, stands, mut marks): (
        Res<Volumes>,
        Res<RoomEcho>,
        Res<Headphones>,
        Res<HeardBy>,
        Res<HeardRoom>,
        Res<HeldRoom>,
        Res<HeldListener>,
        ResMut<AudioMarks>,
    ),
    (scene_clock, scene_time, held, origin): (
        Option<Res<SceneClock>>,
        Res<Time>,
        Option<Res<console::AnimationTime>>,
        Option<Res<crate::scene::RenderOrigin>>,
    ),
) {
    let mixing = &mut *mixing;
    if mixing.mixer.is_none()
        && let Some(opening) = mixing.opening.as_ref()
    {
        let polled = opening.lock().ok().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(opened)) => {
                mixing.mixer = opened;
                mixing.opening = None;
            }
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => return,
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) | None => {
                mixing.opening = None;
            }
        }
    }
    if !forget.0.is_empty() {
        let mut gone = Vec::new();
        for name in forget.0.drain(..) {
            gone.extend(mixing.bank.clips.remove(&name));
            mixing.one_shot.forget(&name);
        }
        // The sounds of a whole area are many megabytes.
        crate::stream_loader::drop_off_thread(gone);
    }
    let Some(mixer) = &mut mixing.mixer else {
        added.0.clear();
        cues.0.clear();
        loops.0.clear();
        beds.0.clear();
        hush.0.clear();
        hush_all.0.clear();
        heard_now.0.clear();
        *ships = ShipMix::default();
        return;
    };
    // The mix moves to a new default device by itself. Each move is logged,
    // so a player's report says which device the sound went to and when.
    if let Some(device) = mixer.device_changed() {
        info!(target: "sound", "{device}");
    }
    mixing.bank.clips.extend(added.0.drain(..));
    let muted = muted();
    for (bus, volume) in &volumes.0 {
        mixer.set_volume(*bus, if muted { 0.0 } else { *volume });
    }
    mixer.set_echo(echo.0);
    mixer.set_headphones(match *headphones {
        Headphones::Off => false,
        Headphones::On => true,
        Headphones::Automatic => mixer.on_headphones(),
    });
    let kind = (held_room.0)
        .or(ships.room)
        .or(room.0.map(|(_, kind)| kind));
    mixer.set_room(kind.unwrap_or(room::DRY));
    for (who, channel) in hush.0.drain(..) {
        mixer.stop(who.0, channel);
    }
    for channel in hush_all.0.drain(..) {
        mixer.stop_channel(channel);
    }
    // The game's time and what the world waited for movies and breaks; a
    // viewer's, its scene's; the menu's, real time. A movie up, or a break,
    // pauses every sound but the movie's (and the beds).
    mixer.hush(showing.is_some_and(|showing| showing.0) || frozen.is_some_and(|frozen| frozen.0));
    let waited_ms = waited.as_deref().map_or(0.0, |waited| waited.ms);
    let now = match (&presented, scene_clock.and(held)) {
        (Some(presented), _) => shown_ms(&presented.0, waited.as_deref()),
        (None, Some(held)) => {
            f64::from(crate::scene::animation_seconds(&scene_time, &held)) * 1000.0
        }
        (None, None) => time.elapsed_secs_f64() * 1000.0,
    };
    let jumped = mixer
        .clock()
        .is_none_or(|clock| (now - clock).abs() > MOST_STEP_MS);
    if jumped {
        // Before this frame's cues are queued, which are on the new time.
        mixer.jump_to(now);
        if let Some(capture) = &mixing.capture {
            marks.0.push((now, capture.seconds()));
        }
    }
    if let Some(swap) = &swap {
        if let Some(step) = swap.step_since(mixing.generation) {
            mixer.move_along(&|at| step.place_units(at), &|along| step.turn(along));
            mixing.walls.move_along(&step);
        }
        mixing.generation = swap.generation;
    }
    let behind = |who: u32| (behind.as_ref()?.behind).get(&SimId(who)).copied();
    let current = presented.as_ref().map(|presented| presented.0.current());
    let stands = stands.0.as_ref();
    let camera = cameras.iter().next();
    let own_eye =
        camera.map(|camera| crate::scene_camera::eye_of_with_origin(camera, origin.as_deref()));
    let eye = stands.map(|stands| &stands.eye).or(own_eye.as_ref());
    if let Some(eye) = eye {
        let seat = seat.map_or(Seat(0), |seat| seat.0);
        let entity = current
            .and_then(|current| crate::cast::me(current, seat))
            .map(|id| id.0);
        mixer.listen(Listener {
            origin: eye.eye,
            right: -eye.left,
            up: eye.up,
            entity,
        });
    }
    let doors = swap
        .as_ref()
        .zip(current)
        .and_then(|(swap, current)| swap.level.states_in(current));
    let shut = shut_doors(current);
    let before = match (stands, &swap) {
        (Some(stands), _) => (stands.standing.as_deref()).map(|standing| {
            let doors = Some(standing.doors.as_slice());
            (Before::Standing(&standing.walls), doors, standing.floor())
        }),
        (None, Some(swap)) => {
            let mesh = swap.level.nav().map(|mesh| &**mesh);
            let floor = mesh.map(|mesh| round::Floor { mesh, shut: &shut });
            Some((Before::Playing(&swap.level), doors.as_deref(), floor))
        }
        (None, None) => None,
    };
    let hearing = (before.zip(eye)).map(|((level, doors, floor), eye)| {
        let eye = (eye.eye * UNIT).to_array();
        let ear = by.ear.filter(|_| stands.is_none());
        let ear = ear.map_or(eye, |ear| ear.to_array());
        Hearing {
            level,
            doors,
            rounds: floor.map(|floor| round::Rounds::new(floor, ear)),
            ear,
            eye,
            behind: walls::Doorways {
                open: walls_behind.as_deref(),
                shut: shut_doorways.as_ref().map_or(&[], |shut| &shut.0),
            },
        }
    });
    mixing.walls.enter(match (stands, &swap) {
        (Some(stands), _) => (stands.standing.as_ref())
            .map(|standing| walls::Within::Standing(std::sync::Arc::downgrade(standing))),
        (None, Some(swap)) => {
            let counts = [u64::from(swap.generation), swap.cell_rev];
            Some(walls::Within::Playing(counts))
        }
        (None, None) => None,
    });
    for entity in current.iter().flat_map(|current| &current.entities) {
        mixer.place(entity.id.0, Vec3::from_array(entity.position) / UNIT);
    }
    if jumped {
        mixing.started.0.clear();
        mixing.one_shot.clear();
    }
    // The sounds of ships go the same way as all others, through the hull first.
    let ship_fact = dump_due.0.then(|| ships.fact(*space));
    for (way, passage) in [HullWay::Own, HullWay::Outside]
        .into_iter()
        .zip(ships.passages)
    {
        mixer.set_passage(way, passage);
    }
    cues.0.append(&mut ships.cues);
    loops.0.append(&mut ships.loops);
    for cue in cues.0.drain(..) {
        let Some(clip) = mixing.bank.clips.get(&cue.name) else {
            mixing.unknown.insert(cue.name);
            continue;
        };
        let stem = stem(&cue.name);
        if let Some(entity) = cue.entity
            && !mixing.started.first(entity.0, stem, cue.ms)
        {
            continue;
        }
        let emitter = Emitter {
            at: cue.at,
            entity: cue.entity.map(|id| id.0),
            falloff: cue.falloff,
        };
        let at_ms = f64::from(cue.ms) + waited_ms;
        if cue.channel == Channel::OneShot {
            let (left, right) = audio::spatial::gains(mixer.listener(), &emitter);
            if left == 0.0 && right == 0.0 {
                continue;
            }
            let duration_ms = clip.seconds() * 1000.0 / cue.rate.max(0.1);
            if !mixing.one_shot.allow(&cue.name, at_ms, duration_ms) {
                continue;
            }
        }
        let at = (cue.at * UNIT).to_array();
        let heard = (hearing.as_ref()).filter(|_| {
            mixer.meets_walls(cue.hull)
                && audio::spatial::placed(mixer.listener(), &emitter)
                && audio::spatial::volume(mixer.listener(), &emitter) > 0.0
        });
        // Looked for out of earshot too: the listener may come nearer while it
        // plays.
        let core = match (&hearing, cue.entity.and_then(|who| chest(current, who))) {
            (_, Some(chest)) => chest,
            (Some(hearing), None) if cue.object => mixing.walls.side(hearing, at, cue.falloff),
            _ => at,
        };
        let falloff = cue.falloff;
        let place = Place {
            at,
            core,
            falloff,
            behind: cue.entity.and_then(|who| behind(who.0)),
        };
        let reach = heard.map_or(Reach::default(), |hearing| hearing.begins(place));
        let sound = Sound {
            clip: clip.clone(),
            emitter,
            channel: cue.channel,
            follows: cue.follows,
            gain: cue.gain,
            rate: cue.rate,
            wall: reach.wall,
            heard_at: reach.heard_at.map(|at| at / UNIT),
            core: Vec3::from_array(core) / UNIT,
            hull: cue.hull,
        };
        mixer.play_at(at_ms, sound);
        match mixing.asked.get_mut(stem) {
            Some(count) => *count += 1,
            None => {
                mixing.asked.insert(stem.to_string(), 1);
            }
        }
        note(&mut mixing.cued, (cue.ms, cue.name));
    }
    for entry in heard_now.0.drain(..) {
        let Some(clip) = mixing.bank.clips.get(&entry.name) else {
            mixing.unknown.insert(entry.name);
            continue;
        };
        // Alike in both ears: heard everywhere from the world's origin,
        // an interface sound came from wherever that origin lay from the
        // camera, often in one ear alone.
        mixer.play_now(Sound {
            clip: clip.clone(),
            emitter: Emitter {
                at: Vec3::ZERO,
                entity: None,
                falloff: Falloff::Unplaced,
            },
            channel: Channel::Auto,
            follows: false,
            gain: entry.gain,
            rate: entry.rate,
            wall: 0.0,
            heard_at: None,
            core: Vec3::ZERO,
            hull: HullWay::Direct,
        });
        note(&mut mixing.cued, (now as f32, entry.name));
    }
    // The walls before each loop held and each sound playing.
    let mut holds = std::mem::take(&mut loops.0);
    holds.retain(|hold| {
        let known = mixing.bank.clips.contains_key(&hold.name);
        if !known {
            mixing.unknown.insert(hold.name.clone());
        }
        known
    });
    let held: Vec<walls::Held> = (holds.iter())
        .map(|hold| {
            let emitter = Emitter {
                at: hold.at,
                entity: None,
                falloff: hold.falloff,
            };
            let heard = audio::spatial::placed(mixer.listener(), &emitter)
                && audio::spatial::volume(mixer.listener(), &emitter) > 0.0;
            let at = (hold.at * UNIT).to_array();
            let core = match &hearing {
                Some(hearing) if hold.object && heard => {
                    mixing.walls.side(hearing, at, hold.falloff)
                }
                _ => (hold.core.unwrap_or(hold.at) * UNIT).to_array(),
            };
            walls::Held {
                name: &hold.name,
                who: hold.who,
                own: hold.own || !mixer.meets_walls(hold.hull),
                place: Place {
                    at,
                    core,
                    falloff: hold.falloff,
                    behind: (hold.who)
                        .and_then(|who| u32::try_from(who).ok())
                        .and_then(&behind),
                },
                heard,
            }
        })
        .collect();
    let playing: Vec<walls::Playing> = (mixer.hideable())
        .map(|sound| {
            let who = sound.emitter.entity.filter(|_| sound.follows);
            walls::Playing {
                id: sound.id,
                place: Place {
                    at: (sound.emitter.at * UNIT).to_array(),
                    core: (who.and_then(|who| chest(current, SimId(who))))
                        .unwrap_or_else(|| (sound.core * UNIT).to_array()),
                    falloff: sound.emitter.falloff,
                    behind: sound.emitter.entity.and_then(&behind),
                },
                reach: Reach {
                    wall: sound.wall,
                    heard_at: sound.heard_at.map(|at| at * UNIT),
                },
            }
        })
        .collect();
    let (reach, held_reach) = (mixing.walls).step(hearing.as_ref(), (now, jumped), &playing, &held);
    for (sound, reach) in playing.iter().zip(&reach) {
        mixer.set_wall(sound.id, reach.wall);
        mixer.set_heard_at(sound.id, reach.heard_at.map(|at| at / UNIT));
    }
    // For a dump, which is written once the sounds have gone.
    let walls_shown = (dump_due.0).then(|| shown_walls(mixer, &holds, &held_reach, &reach));
    for (hold, (id, reach)) in holds.iter().zip(held_reach) {
        let holder = Holder {
            id,
            at: hold.at,
            falloff: hold.falloff,
            gain: hold.gain,
            rate: hold.rate,
            wall: reach.wall,
            heard_at: reach.heard_at.map(|at| at / UNIT),
            hull: hold.hull,
        };
        mixer.hold(&hold.name, &mixing.bank.clips[&hold.name], holder);
    }
    for (name, stream, bed) in beds.0.drain(..) {
        mixer.bed(name, stream, bed);
    }
    if let Some(capture) = &mut mixing.capture {
        write(capture, &mixer.advance(now));
    } else {
        mixer.advance(now);
    }
    sounding.0 = mixer.beds().map(String::from).collect();
    mixed.0 = mixer.clock();
    // Published for a dump only: the last sounds started are many strings.
    if !dump_due.0 {
        return;
    }
    facts.0.insert(
        "sound".into(),
        serde_json::json!({
            "output": format!("{:?}", mixer.output()),
            "clock_ms": mixer.clock(),
            "voices": mixer.voices().0,
            "loops": mixer.voices().1,
            "beds": mixer.beds().collect::<Vec<_>>(),
            "asked": mixing.asked,
            "cued": mixing.cued,
            "not_read": mixing.bank.not_read,
            "started": mixer.counts().0,
            "unheard": mixer.counts().1,
            "listener": mixer.listener().origin.to_array(),
            "ships": ship_fact,
            "ear": by.ear.map(|ear| ear.to_array()),
            "room": room.0.map(|(at, kind)| {
                serde_json::json!({
                    "index": at,
                    "kind": kind,
                    "name": room::name(kind),
                })
            }),
            "echo": mixer.echo(),
            "headphones": {
                "setting": format!("{:?}", *headphones),
                "device": mixer.on_headphones(),
                "on": mixer.headphones(),
            },
            "walls": walls_shown,
            "walls_drawn_most": mixing.walls.most,
            "walls_waited_most": mixing.walls.waited,
            "captured_s": mixing.capture.as_ref().map(WavFile::seconds),
            "capture_marks": marks.0,
            "unknown": mixing.unknown,
        }),
    );
}

/// The sounds with a place in the world and how each comes to the listener:
/// the loops held, by name, and how much is hidden of each sound that plays
/// once. One that comes round a wall is heard from `heard_at`.
fn shown_walls(
    mixer: &Mixer,
    holds: &[Hold],
    held: &[(u64, Reach)],
    once: &[Reach],
) -> serde_json::Value {
    let loops: Vec<_> = (holds.iter().zip(held))
        .map(|(hold, (id, reach))| {
            let emitter = Emitter {
                at: reach.heard_at.map_or(hold.at, |at| at / UNIT),
                entity: None,
                falloff: hold.falloff,
            };
            let way = Way {
                volume: audio::spatial::volume(mixer.listener(), &emitter),
                wall: reach.wall,
            };
            serde_json::json!({
                "name": hold.name,
                "id": id,
                "at": (hold.at * UNIT).to_array(),
                "heard_at": reach.heard_at.map(|at| at.to_array()),
                "volume": way.volume,
                "wall": way.wall,
                "high": way.high(),
            })
        })
        .collect();
    let once: Vec<_> = (once.iter())
        .map(|reach| {
            serde_json::json!({
                "wall": reach.wall,
                "heard_at": reach.heard_at.map(|at| at.to_array()),
            })
        })
        .collect();
    serde_json::json!({ "loops": loops, "once": once })
}

fn write(capture: &mut WavFile, samples: &[f32]) {
    if !samples.is_empty()
        && let Err(error) = capture.append(samples)
    {
        warn!(target: "sound", "{}: {error}", console::AUDIO);
    }
}

#[cfg(feature = "probes")]
mod echo_probes;
#[cfg(feature = "probes")]
mod place_probes;
#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
mod round_probes;
#[cfg(feature = "probes")]
mod wall_probes;
#[cfg(feature = "probes")]
pub use echo_probes::probes as echo_probes;
#[cfg(feature = "probes")]
pub use place_probes::{headphone_probes, own_loop_probes};
#[cfg(feature = "probes")]
pub use probes::pause_probes;
#[cfg(feature = "probes")]
pub use round_probes::probes as doorway_probes;
#[cfg(feature = "probes")]
pub use wall_probes::probes as wall_probes;
