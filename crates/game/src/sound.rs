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

pub use audio::room;
use audio::wav::WavFile;
use audio::{
    Bed, Bus, CAPTURE_RATE, Channel, Clip, Emitter, Falloff, Listener, Mixer, Output, Sound, Stream,
};
use bevy::prelude::*;
use console::{AudioMarks, DumpDue, DumpFacts, GameClock, RunFolder};
use sim::{Seat, SimId, Snapshot};
use store::{Key, Store};
use vfs::resolver::Resolver;

use crate::lifecycle_view::SceneCamera;
use crate::scene::Headless;
use crate::sim_host::{OwnSeat, PresentedSnapshot, Waited, shown_ms};
use crate::viewer_ja::Files;

const UNIT: f32 = asset_ja::UNIT;
/// Gain multiplier for sounds occluded behind solid geometry.
const MUFFLED: f32 = 0.25;
/// Time (ms) to ramp looping sounds smoothly between clear and occluded gains.
const OCCLUSION_RAMP_MS: f32 = 300.0;
/// Surfaces within this distance (metres) of a sound's origin do not occlude it.
const OCCLUSION_SKIN_M: f32 = 0.20;

/// The size (metres) of the cells that listeners and loops are put in for
/// keeping traced lines (`HoldOcclusion::ray_cache`).
const RAY_CELL_M: f32 = 0.15;
/// The most traced lines kept. Past it they are all traced again.
const MOST_RAYS: usize = 256;

/// Each loop's gain between clear and muffled, eased over
/// `OCCLUSION_RAMP_MS`, by the loop's name and place to the decimetre. The
/// lines traced from the listener to the loops are kept by each loop's cell
/// (`RAY_CELL_M`) while the listener stays in its cell and the doors stay
/// as they were, so a loop that stands still is not traced every frame.
#[derive(Default)]
struct HoldOcclusion {
    gains: BTreeMap<(String, [i32; 3]), f32>,
    last_ms: Option<f64>,
    /// The doors' states and the listener's cell the kept lines were traced
    /// with.
    last_doors: Option<Vec<u8>>,
    last_listener: Option<[i32; 3]>,
    /// Whether the line to each loop's cell is blocked.
    ray_cache: BTreeMap<[i32; 3], bool>,
}

impl HoldOcclusion {
    fn key(name: &str, at: Vec3) -> (String, [i32; 3]) {
        (
            name.to_string(),
            [
                (at.x * 10.0).round() as i32,
                (at.y * 10.0).round() as i32,
                (at.z * 10.0).round() as i32,
            ],
        )
    }

    /// The cell (`RAY_CELL_M`) a place (metres) is in.
    fn cell(at: [f32; 3]) -> [i32; 3] {
        at.map(|x| (x / RAY_CELL_M).round() as i32)
    }

    /// Forgets the traced lines when the listener (metres) has left its
    /// cell, when a door has opened or shut, or when more than `MOST_RAYS`
    /// are kept, so loops that keep moving cannot pile them up.
    fn begin_frame(&mut self, listener_m: Option<[f32; 3]>, doors: Option<&[u8]>) {
        let q = listener_m.map(Self::cell);
        let doors_same = match (&self.last_doors, doors) {
            (None, None) => true,
            (Some(a), Some(b)) => a.as_slice() == b,
            _ => false,
        };
        if self.last_listener != q || !doors_same || self.ray_cache.len() > MOST_RAYS {
            self.ray_cache.clear();
            self.last_listener = q;
            self.last_doors = doors.map(<[u8]>::to_vec);
        }
    }

    fn clear(&mut self) {
        self.gains.clear();
        self.last_ms = None;
        self.last_doors = None;
        self.last_listener = None;
        self.ray_cache.clear();
    }

    fn dt_ms(&mut self, now_ms: f64, jumped: bool) -> f32 {
        let dt = match self.last_ms {
            Some(prev) if !jumped && now_ms >= prev => (now_ms - prev) as f32,
            _ => 0.0,
        };
        self.last_ms = Some(now_ms);
        dt
    }

    fn step(&mut self, key: (String, [i32; 3]), occluded: bool, dt_ms: f32) -> f32 {
        let target = if occluded { MUFFLED } else { 1.0 };
        let current = self.gains.entry(key).or_insert(target);
        let max_delta = (dt_ms / OCCLUSION_RAMP_MS).clamp(0.0, 1.0) * (1.0 - MUFFLED);
        let delta = target - *current;
        if delta.abs() <= max_delta {
            *current = target;
        } else {
            *current += delta.signum() * max_delta;
        }
        *current
    }

    fn retain(&mut self, active: &BTreeSet<(String, [i32; 3])>) {
        self.gains.retain(|key, _| active.contains(key));
    }
}

/// Whether solid level/door geometry blocks a line between `from_m` and `to_m`
/// (metres), ignoring hits within `OCCLUSION_SKIN_M` of the sound itself.
fn occluded(level: &sim::Level, doors: Option<&[u8]>, from_m: [f32; 3], to_m: [f32; 3]) -> bool {
    let dist = Vec3::from_array(to_m).distance(Vec3::from_array(from_m));
    if dist <= OCCLUSION_SKIN_M {
        return false;
    }
    level.with_unremembered(doors, |world| {
        let trace = world.trace(
            from_m,
            to_m,
            &collision::Extents::POINT,
            collision::Contents::SOLID,
        );
        trace.fraction < 1.0 && (1.0 - trace.fraction) * dist > OCCLUSION_SKIN_M
    })
}

/// Occlusion trace target in metres for `cue`: entity-attached cues trace to
/// the entity's chest height (above soles) so stairs and low curbs do not muffle
/// companion footsteps, while distance and panning still use `cue.at`.
fn occlusion_target_m(current: Option<&Snapshot>, cue: &Cue) -> [f32; 3] {
    if let Some(entity) = cue.entity.and_then(|id| current.and_then(|s| s.get(id))) {
        let p = entity.position;
        return [p[0], p[1], p[2] + 0.35];
    }
    (cue.at * UNIT).to_array()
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
    pub falloff: Falloff,
    pub gain: f32,
    /// How fast it plays (1 as recorded).
    pub rate: f64,
}

impl Hold {
    pub fn at(name: String, at: Vec3) -> Hold {
        Hold {
            name,
            at,
            falloff: Falloff::Normal,
            gain: 1.0,
            rate: 1.0,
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

/// The room the camera is in, as `LoadedScene::rooms`, and the kind of room
/// it is (`audio::room::KINDS`). Over no floor (a gap between two rooms, a
/// camera that a wall pushed out) it stays the last room. `None` before the
/// first one, and with no area. `[verify]` whether the executables go by the
/// camera or by the controlled character.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeardRoom(pub Option<(usize, u8)>);

/// A room heard in place of the camera's (`HeardRoom`): Studio plays a sound
/// object as it sounds where it stands, wherever the camera is.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeldRoom(pub Option<u8>);

/// How far the camera moves before its room is looked for again (metres).
const ROOM_STEP: f32 = 0.1;

/// Finds the room the camera is in (`HeardRoom`).
fn find_room(
    primary: crate::scene::PrimaryScene,
    cameras: Query<&GlobalTransform, SceneCamera>,
    origin: Option<Res<crate::scene::RenderOrigin>>,
    mut heard: ResMut<HeardRoom>,
    mut last: Local<Option<(u64, Vec3)>>,
) {
    let Some(scene) = primary.get() else {
        *last = None;
        heard.set_if_neq(HeardRoom(None));
        return;
    };
    let Some(camera) = cameras.iter().next() else {
        return;
    };
    let rev = primary.rev();
    let eye = crate::scene_camera::eye_of_with_origin(camera, origin.as_deref()).eye * UNIT;
    let new = last.is_none_or(|(last, _)| last != rev);
    if !new && last.is_some_and(|(_, at)| at.distance(eye) < ROOM_STEP) {
        return;
    }
    *last = Some((rev, eye));
    if let Some(room) = crate::scene::room_at_z(&scene.rooms, eye) {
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
        occlusion: HoldOcclusion::default(),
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
        existing.occlusion.clear();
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
        existing.occlusion.clear();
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
        occlusion: HoldOcclusion::default(),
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
    occlusion: HoldOcclusion,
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
            .init_resource::<Added>()
            .init_resource::<Hush>()
            .init_resource::<HushAll>()
            .init_resource::<Now>()
            .init_resource::<Volumes>()
            .init_resource::<RoomEcho>()
            .init_resource::<HeardRoom>()
            .init_resource::<HeldRoom>()
            // After the views have asked, in `PostUpdate`.
            .add_systems(Last, (clock, find_room, mix).chain().run_if(resource_exists::<Mixing>));
        install_menu(app.world_mut());
    }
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
    (mut cues, mut loops, mut beds, mut hush_all): (
        ResMut<Cues>,
        ResMut<Loops>,
        ResMut<Beds>,
        ResMut<HushAll>,
    ),
    (mut added, mut hush, mut forget, mut sounding): (
        ResMut<Added>,
        ResMut<Hush>,
        ResMut<Forget>,
        ResMut<Sounding>,
    ),
    mut heard_now: ResMut<Now>,
    cameras: Query<&GlobalTransform, SceneCamera>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
    (waited, showing): (Option<Res<Waited>>, Option<Res<crate::movie_view::Showing>>),
    frozen: Option<Res<crate::sim_host::Frozen>>,
    (volumes, echo, room, held_room, mut marks): (
        Res<Volumes>,
        Res<RoomEcho>,
        Res<HeardRoom>,
        Res<HeldRoom>,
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
    let kind = (held_room.0).or(room.0.map(|(_, kind)| kind));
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
    let current = presented.as_ref().map(|presented| presented.0.current());
    let mut listener_eye_m = None;
    let mut listener_entity = None;
    if let Some(camera) = cameras.iter().next() {
        let eye = crate::scene_camera::eye_of_with_origin(camera, origin.as_deref());
        let seat = seat.map_or(Seat(0), |seat| seat.0);
        let entity = current
            .and_then(|current| crate::cast::me(current, seat))
            .map(|id| id.0);
        listener_eye_m = Some((eye.eye * UNIT).to_array());
        listener_entity = entity;
        mixer.listen(Listener {
            origin: eye.eye,
            right: -eye.left,
            entity,
        });
    }
    let doors = swap
        .as_ref()
        .zip(current)
        .and_then(|(swap, current)| swap.level.states_in(current));
    let dt_ms = mixing.occlusion.dt_ms(now, jumped);
    for entity in current.iter().flat_map(|current| &current.entities) {
        mixer.place(entity.id.0, Vec3::from_array(entity.position) / UNIT);
    }
    if jumped {
        mixing.started.0.clear();
        mixing.one_shot.clear();
    }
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
        let muffle = matches!(
            (&swap, listener_eye_m),
            (Some(_), Some(_))
                if !matches!(cue.falloff, Falloff::Everywhere | Falloff::Unplaced)
                    && cue.entity.map(|id| id.0) != listener_entity
        ) && occluded(
            &swap.as_ref().expect("checked").level,
            doors.as_deref(),
            listener_eye_m.expect("checked"),
            occlusion_target_m(current, &cue),
        );
        let sound = Sound {
            clip: clip.clone(),
            emitter,
            channel: cue.channel,
            follows: cue.follows,
            gain: cue.gain * if muffle { MUFFLED } else { 1.0 },
            rate: cue.rate,
        };
        mixer.play_at(at_ms, sound);
        match mixing.asked.get_mut(stem) {
            Some(count) => *count += 1,
            None => {
                mixing.asked.insert(stem.to_string(), 1);
            }
        }
        if mixing.cued.len() == CUED_KEPT {
            mixing.cued.pop_front();
        }
        mixing.cued.push_back((cue.ms, cue.name));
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
        });
        if mixing.cued.len() == CUED_KEPT {
            mixing.cued.pop_front();
        }
        mixing.cued.push_back((now as f32, entry.name));
    }
    let mut active_holds = BTreeSet::new();
    mixing
        .occlusion
        .begin_frame(listener_eye_m, doors.as_deref());
    for hold in loops.0.drain(..) {
        match mixing.bank.clips.get(&hold.name) {
            Some(clip) => {
                let muffle = match (&swap, listener_eye_m) {
                    (Some(swap), Some(listener))
                        if !matches!(hold.falloff, Falloff::Everywhere | Falloff::Unplaced) =>
                    {
                        let at = (hold.at * UNIT).to_array();
                        *(mixing.occlusion.ray_cache)
                            .entry(HoldOcclusion::cell(at))
                            .or_insert_with(|| {
                                occluded(&swap.level, doors.as_deref(), listener, at)
                            })
                    }
                    _ => false,
                };
                let key = HoldOcclusion::key(&hold.name, hold.at);
                active_holds.insert(key.clone());
                let factor = mixing.occlusion.step(key, muffle, dt_ms);
                mixer.hold(
                    &hold.name,
                    clip,
                    (hold.at, hold.falloff, hold.gain * factor, hold.rate),
                );
            }
            None => {
                mixing.unknown.insert(hold.name);
            }
        }
    }
    mixing.occlusion.retain(&active_holds);
    for (name, stream, bed) in beds.0.drain(..) {
        mixer.bed(name, stream, bed);
    }
    if let Some(capture) = &mut mixing.capture {
        write(capture, &mixer.advance(now));
    } else {
        mixer.advance(now);
    }
    sounding.0 = mixer.beds().map(String::from).collect();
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
            "room": room.0.map(|(at, kind)| {
                serde_json::json!({
                    "index": at,
                    "kind": kind,
                    "name": room::name(kind),
                })
            }),
            "echo": mixer.echo(),
            "captured_s": mixing.capture.as_ref().map(WavFile::seconds),
            "capture_marks": marks.0,
            "unknown": mixing.unknown,
        }),
    );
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
mod probes;
#[cfg(feature = "probes")]
pub use echo_probes::probes as echo_probes;
#[cfg(feature = "probes")]
pub use probes::pause_probes;

#[cfg(feature = "probes")]
pub(crate) fn occlusion_probe() -> Result<String, String> {
    let level = sim::determinism::proving_ground();
    let left = sim::determinism::ground_point(-2.0, 0.0, 1.0);
    let right = sim::determinism::ground_point(2.0, 0.0, 1.0);
    let beside_wall = sim::determinism::ground_point(0.05, 3.0, 1.0);

    let mut world =
        sim::SimWorld::new(sim::WorldConfig::one_seat(), level).map_err(|e| e.to_string())?;
    let shut = world.snapshot();
    let shut_states = world.level().states_in(&shut);
    let open_states = world.level().states_open_in(&shut);

    let shut_blocked = occluded(world.level(), shut_states.as_deref(), left, right);
    let open_clear = !occluded(world.level(), open_states.as_deref(), left, right);
    let side_clear = !occluded(world.level(), shut_states.as_deref(), left, beside_wall);

    let mut tracker = HoldOcclusion::default();
    let key = HoldOcclusion::key("loop", Vec3::new(1.0, 2.0, 3.0));
    let start_ok = (tracker.step(key.clone(), false, 0.0) - 1.0).abs() < 1e-6;
    let half = tracker.step(key.clone(), true, OCCLUSION_RAMP_MS / 2.0);
    let half_ok = (half - 0.625).abs() < 1e-4;
    let full = tracker.step(key, true, OCCLUSION_RAMP_MS / 2.0);
    let full_ok = (full - MUFFLED).abs() < 1e-6;

    // Verify ray_cache retains entries while listener/doors stay fixed and
    // clears on listener movement (>15 cm) or door state change.
    tracker.begin_frame(Some(left), shut_states.as_deref());
    let q_right = HoldOcclusion::cell(right);
    tracker.ray_cache.insert(q_right, true);
    tracker.begin_frame(Some(left), shut_states.as_deref());
    let cache_kept = tracker.ray_cache.get(&q_right) == Some(&true);
    tracker.begin_frame(Some(left), open_states.as_deref());
    let cache_cleared_doors = tracker.ray_cache.is_empty();
    tracker.ray_cache.insert(q_right, false);
    tracker.begin_frame(
        Some([left[0] + 1.0, left[1], left[2]]),
        open_states.as_deref(),
    );
    let cache_cleared_move = tracker.ray_cache.is_empty();
    let cache_ok = cache_kept && cache_cleared_doors && cache_cleared_move;

    sim::probe::check(
        shut_blocked && open_clear && side_clear && start_ok && half_ok && full_ok && cache_ok,
        format!(
            "shut={shut_blocked}, open={open_clear}, side={side_clear}, ramp=({start_ok},{half:.3},{full:.3}), cache={cache_ok}"
        ),
    )
}
