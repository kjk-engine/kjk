use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use glam::Vec3;
use std::time::Duration;

#[cfg(feature = "probes")]
use kira::backend::cpal::cpal;
use kira::backend::{Backend, Renderer};
use kira::effect::compressor::CompressorBuilder;
use kira::effect::volume_control::VolumeControlBuilder;
use kira::sound::PlaybackState;
use kira::sound::static_sound::StaticSoundHandle;
use kira::track::{MainTrackBuilder, SendTrackBuilder, SendTrackHandle, TrackBuilder, TrackHandle};
use kira::{
    AudioManager, AudioManagerSettings, Capacities, Decibels, Panning, PlaybackRate, Tween,
};

use crate::clip::Clip;
use crate::hull::{HullWay, Passage};
use crate::output::{DeviceStream, Devices, Host, Shared, Timing};
use crate::room::{self, Echo};
use crate::spatial::{self, Emitter, Falloff, Listener};
use crate::stream::{BedData, BedHandle, Stream};
use crate::through::{Feed, Sent, Told, Way};

/// The capture's sample rate.
pub const CAPTURE_RATE: u32 = 44_100;
/// Sounds playing at once, past which the oldest gives way (the game's
/// mixer channels).
const MOST_VOICES: usize = 32;
/// The whole mix's volume (the game's default `s_volume`).
const MASTER: f32 = 0.5;
/// Past this (dB, after `MASTER`) the mix is held down, fast, rather than
/// clipped: a fight's sounds over its music add up past full.
const LIMIT: f64 = -3.0;
/// How much of the world's sounds in a part of the mix the listener's room
/// echoes. A conversation's voice is heard close by, wherever its speaker
/// stands, so it echoes less.
fn echoing(bus: Bus) -> f32 {
    match bus {
        Bus::Effects => 1.0,
        Bus::Voice => 0.5,
        Bus::Music | Bus::Movie => 0.0,
    }
}

/// Where the mix goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// The default sound device, as it plays.
    Device,
    /// Samples handed back by `Mixer::advance`, on the game's clock.
    Capture,
}

/// The mix's parts the options' sliders turn up and down (KOTOR's music,
/// voice-over, sound effects and movie volumes), each a track of its own
/// into the whole mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Bus {
    Music,
    Voice,
    Effects,
    Movie,
}

impl Bus {
    pub const ALL: [Bus; 4] = [Bus::Music, Bus::Voice, Bus::Effects, Bus::Movie];
}

/// A character's sound slots: a new sound in a slot cuts off the one
/// there (any voice slot cuts off another), except `Auto` and `Mod(_, 0)`,
/// which only add. `Mod(tag, slot)` isolates each view mod's channels from
/// base-game channels and from other view mods. `OneShot` is shared
/// globally across all entities (matching K1/TSL's `m_pOneShotStream` for
/// `c_`/`p_`/`n_` 3D scripted sounds). `Bark` is shared globally too: a
/// bark's voice (a line over someone's head, outside a conversation) cuts
/// off the bark voice playing, whoever said it, as both games do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Auto,
    Weapon,
    Voice,
    Item,
    Body,
    Mod(u32, u8),
    OneShot,
    Bark,
}

impl Channel {
    /// Whether a new sound on `self` cuts off an active sound on `other` for the
    /// same entity.
    pub fn cuts_off(self, other: Channel) -> bool {
        match self {
            Channel::Auto | Channel::Mod(_, 0) => false,
            _ => self == other,
        }
    }

    fn is_global(self) -> bool {
        matches!(self, Channel::OneShot | Channel::Bark)
    }

    /// Whether it is a voice: heard on the voice bus, and kept while out of
    /// earshot, so that it is heard again when its speaker comes back.
    fn is_voice(self) -> bool {
        matches!(self, Channel::Voice | Channel::Bark)
    }
}

/// One sound to play: the clip, from where, in which slot, whether it
/// follows its character (`Mixer::place`) or stays where it began, at what
/// gain (1 as made) and speed (1 as made; faster is higher), and how much of
/// it a wall hides as it begins (`Way::wall`; `Mixer::set_wall` later). One
/// that comes round a corner is heard from another place than its own
/// (`heard_at`, units; `Mixer::set_heard_at` later), as far off as its way is
/// long. One of a ship can go through the hull that the listener is in (`hull`).
#[derive(Clone)]
pub struct Sound {
    pub clip: Clip,
    pub emitter: Emitter,
    pub channel: Channel,
    pub follows: bool,
    pub gain: f32,
    pub rate: f64,
    pub wall: f32,
    pub heard_at: Option<Vec3>,
    /// Where walls are looked for: what of the sound can be behind one, such
    /// as its character's chest (units).
    pub core: Vec3,
    pub hull: HullWay,
}

/// How a bed (`Mixer::bed`) plays: its part of the mix, its gain, whether
/// it loops, how long it takes to fade in, out, or to a new gain (ms), and
/// how it comes to the listener, if it is a sound of the world: the room
/// echoes it then (`Mixer::set_echo`). Music, for one, comes from nowhere.
/// A bed that is heard from a place has it in `at` (units); its distance is
/// `way`'s. Any other is heard alike in both ears.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bed {
    pub bus: Bus,
    pub gain: f32,
    pub looping: bool,
    pub fade: f64,
    pub way: Option<Way>,
    pub at: Option<Vec3>,
}

/// A loop's holder: who it is (the same number from frame to frame, and no
/// other holder's of that loop), where it has it, how it falls off there, at
/// what gain and speed, how much of it a wall hides, and where it is heard
/// from if not from there (`Sound::heard_at`), and how it comes through the hull
/// that the listener is in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Holder {
    pub id: u64,
    pub at: Vec3,
    pub falloff: Falloff,
    pub gain: f32,
    pub rate: f64,
    pub wall: f32,
    pub heard_at: Option<Vec3>,
    pub hull: HullWay,
}

/// A sound playing that a wall can come before (`Mixer::hideable`).
#[derive(Debug, Clone, Copy)]
pub struct Hideable {
    /// Its number, for `Mixer::set_wall`.
    pub id: u64,
    pub emitter: Emitter,
    pub follows: bool,
    pub core: Vec3,
    pub wall: f32,
    pub heard_at: Option<Vec3>,
}

/// A bed playing (or played to its end, while still held).
struct Playing {
    handle: BedHandle,
    bed: Bed,
    /// How loud it was last told to be, and from which side.
    volume: f32,
    panning: Panning,
    /// What it is told on its way (`Bed::way`).
    told: Option<Arc<Told>>,
}

/// A loop playing.
struct Loop {
    handle: StaticSoundHandle,
    told: Arc<Told>,
    /// Where in its clip it began (`APART`).
    turn: u32,
}

/// The sounds that play one loop: each holder's own, by its number, and one
/// for all those that have none of their own (`Mixer::own_loops`).
type Loops = BTreeMap<Option<u64>, Loop>;

/// Which loop it is: its name, and how it comes through the hull that the
/// listener is in. The sounds of one loop that are added up so have one hull
/// before them.
type LoopKey = (String, HullWay);

/// The most holders that have a sound of their own, of the loops that several
/// hold. The others are added up in one sound for each loop. A loop with one
/// holder always is that one's own.
const MOST_OWN: usize = 16;
/// How much louder than a holder with a sound of its own another has to be to
/// take its place, so that two alike do not take turns.
const KEEPS: f32 = 1.25;
/// How long that takes (ms), and how long the sounds of a loop past the first
/// take to come in.
const CHANGE: f64 = 100.0;
/// Each of a loop's sounds begins this share of its clip after the last. In
/// step they are one sound with a ring to it. No two of a few come near each
/// other at this one, the golden ratio.
const APART: f64 = 0.618_033_988_749_895;

/// How one holder's loop is heard: its own sound's number (`None` for the
/// sound of those without one), each ear's volume, the same for speakers, its
/// way with how loud it is, for two ears where from (`spatial::from`), and its
/// speed.
struct Heard {
    id: Option<u64>,
    ears: (f32, f32),
    speakers: (f32, f32),
    ways: Vec<(Way, f32)>,
    from: Option<Vec3>,
    rate: f64,
}

impl Heard {
    fn loud(&self) -> f32 {
        self.ears.0 + self.ears.1
    }
}

struct Voice {
    handle: StaticSoundHandle,
    emitter: Emitter,
    channel: Channel,
    follows: bool,
    gain: f32,
    /// The order it began in.
    started: u64,
    /// An interface sound (`play_now`), which a pause never stops.
    interface: bool,
    wall: f32,
    heard_at: Option<Vec3>,
    core: Vec3,
    hull: HullWay,
    /// What it is told on its way; nothing for an interface sound, which
    /// comes from nowhere.
    told: Option<Arc<Told>>,
}

impl Voice {
    /// Its handle, unless it is an interface sound, which a pause leaves.
    fn world(&mut self) -> Option<&mut StaticSoundHandle> {
        (!self.interface).then_some(&mut self.handle)
    }
}

/// kira's output: kjk's stream on the sound device and the thread that
/// keeps it playing (`output`), or the renderer the capture drives itself.
/// The locks are there only so the mixer can be shared.
enum Backing {
    Device {
        /// The sound system and the timing, until kira hands over the
        /// renderer.
        waiting: Option<Mutex<(Box<dyn Host>, Timing)>>,
        stream: Option<DeviceStream>,
    },
    Capture(Option<Box<Mutex<Renderer>>>),
}

/// What `Backing` opens: the default device of a sound system, or the
/// capture.
enum Setup {
    Device(Box<dyn Host>, Timing),
    Capture,
}

/// The rate the mix on the sound device starts at. The stream's thread
/// moves it to the device's own rate before the first stream opens.
const FIRST_RATE: u32 = 48_000;

impl Backend for Backing {
    type Settings = Setup;
    type Error = String;

    fn setup(setup: Setup, _buffer: usize) -> Result<(Backing, u32), String> {
        match setup {
            Setup::Device(host, timing) => {
                let backing = Backing::Device {
                    waiting: Some(Mutex::new((host, timing))),
                    stream: None,
                };
                Ok((backing, FIRST_RATE))
            }
            Setup::Capture => Ok((Backing::Capture(None), CAPTURE_RATE)),
        }
    }

    fn start(&mut self, renderer: Renderer) -> Result<(), String> {
        match self {
            Backing::Device { waiting, stream } => {
                let (host, timing) = waiting
                    .take()
                    .ok_or("the stream was started twice")?
                    .into_inner()
                    .map_err(|error| error.to_string())?;
                *stream = Some(DeviceStream::start(host, renderer, FIRST_RATE, timing)?);
                Ok(())
            }
            Backing::Capture(slot) => {
                *slot = Some(Box::new(Mutex::new(renderer)));
                Ok(())
            }
        }
    }
}

/// kira's manager on `setup`, with the whole mix's volume and limiter.
fn open(setup: Setup) -> Result<AudioManager<Backing>, String> {
    let main_track_builder = MainTrackBuilder::default()
        .with_effect(VolumeControlBuilder::new(decibels(MASTER)))
        .with_effect(
            CompressorBuilder::new()
                .threshold(LIMIT)
                .ratio(20.0)
                .attack_duration(Duration::from_micros(100))
                .release_duration(Duration::from_millis(150)),
        );
    AudioManager::new(AudioManagerSettings {
        capacities: Capacities::default(),
        main_track_builder,
        internal_buffer_size: 128,
        backend_settings: setup,
    })
}

/// The view's sounds on the game's clock (ms): each plays when the clock
/// reaches its time, and every voice is placed again for the listener as
/// the clock moves.
pub struct Mixer {
    manager: AudioManager<Backing>,
    output: Output,
    /// The sound device it plays on and the stream it writes there (`None`
    /// for the capture), and how many of its changes were read
    /// (`device_changed`).
    device: Option<Arc<Shared>>,
    device_read: u64,
    listener: Listener,
    /// Sounds are placed for headphones (`ears`).
    headphones: bool,
    voices: Vec<Voice>,
    /// Sounds waiting for their time, in the order they were asked for.
    queue: Vec<(f64, Sound)>,
    /// The clock: how far the mix has come (`None` before the first
    /// `advance`).
    clock: Option<f64>,
    started: u64,
    /// Sounds that began out of earshot, never heard.
    unheard: u64,
    /// The loops held since the last `advance`: the clip, and each holder's.
    held: BTreeMap<LoopKey, (Clip, Vec<Holder>)>,
    /// The loops playing.
    loops: BTreeMap<LoopKey, Loops>,
    /// The beds held since the last `advance`, and those playing, by name.
    held_beds: BTreeMap<String, (Stream, Bed)>,
    beds: BTreeMap<String, Playing>,
    /// Since when (the clock, ms) every sound but the beds is paused
    /// (`hush`).
    hushed: Option<f64>,
    /// Each part's track and its volume (1 as mixed).
    buses: BTreeMap<Bus, (TrackHandle, f32)>,
    /// The track of the echo of the listener's room, how loud it is (none at
    /// 0), what tells it the room, and what the world's sounds give to it.
    echoes: SendTrackHandle,
    echo: f32,
    room: Arc<room::Told>,
    feed: Arc<Feed>,
    /// What the hull that the listener is in leaves of the sounds of their own
    /// ship and of those from outside of it.
    passages: [Passage; 2],
}

impl Mixer {
    /// A mixer on `output`. A mixer on the sound device plays on the
    /// system's default device, and moves to a new default device when the
    /// player picks one or the device goes away. It starts even when no
    /// device opens, and keeps trying until one does (`device`).
    pub fn new(output: Output) -> Result<Mixer, String> {
        match output {
            Output::Device => {
                Mixer::on_setup(Setup::Device(Box::new(Devices), Timing::DEVICE), output)
            }
            Output::Capture => Mixer::on_setup(Setup::Capture, output),
        }
    }

    /// A mixer on the default device of `host`, a made-up sound system.
    #[cfg(feature = "probes")]
    pub(crate) fn on_host(host: Box<dyn Host>, timing: Timing) -> Result<Mixer, String> {
        Mixer::on_setup(Setup::Device(host, timing), Output::Device)
    }

    fn on_setup(setup: Setup, output: Output) -> Result<Mixer, String> {
        let mut manager = open(setup)?;
        let device = match manager.backend_mut() {
            Backing::Device {
                stream: Some(stream),
                ..
            } => Some(stream.shared()),
            _ => None,
        };
        let device_read = device.as_ref().map_or(0, |device| device.changes());
        let room = room::Told::new();
        let feed = Arc::new(Feed::default());
        let echoes = manager
            .add_send_track(
                SendTrackBuilder::new()
                    .volume(Decibels::SILENCE)
                    .with_built_effect(Box::new(Echo::new(room.clone(), feed.clone()))),
            )
            .map_err(|error| error.to_string())?;
        let buses = Bus::ALL
            .into_iter()
            .map(|bus| {
                let track = manager
                    .add_sub_track(TrackBuilder::new())
                    .map_err(|error| error.to_string())?;
                Ok((bus, (track, 1.0)))
            })
            .collect::<Result<_, String>>()?;
        Ok(Mixer {
            manager,
            output,
            device,
            device_read,
            listener: Listener::default(),
            headphones: false,
            voices: Vec::new(),
            queue: Vec::new(),
            clock: None,
            started: 0,
            unheard: 0,
            held: BTreeMap::new(),
            loops: BTreeMap::new(),
            held_beds: BTreeMap::new(),
            beds: BTreeMap::new(),
            hushed: None,
            buses,
            echoes,
            echo: 0.0,
            room,
            feed,
            passages: [Passage::OPEN; 2],
        })
    }

    /// `bus` at `volume` (0 silent, 1 as mixed), glided to over 50 ms.
    pub fn set_volume(&mut self, bus: Bus, volume: f32) {
        let (track, was) = self.buses.get_mut(&bus).expect("every bus has a track");
        if *was != volume {
            *was = volume;
            track.set_volume(decibels(volume), fade(50.0));
        }
    }

    /// How loud the echo of the listener's room is, 1 as its kind says
    /// (`KINDS`), glided to over 50 ms. At 0 there is none, and nothing in
    /// the mix is made differently for it.
    pub fn set_echo(&mut self, echo: f32) {
        if self.echo == echo {
            return;
        }
        self.echo = echo;
        self.echoes.set_volume(decibels(echo), fade(50.0));
    }

    /// The kind of room the listener is in (`KINDS`, `DRY` for none that
    /// echoes). What was made in the last room rings out there.
    pub fn set_room(&mut self, kind: u8) {
        self.room.room(kind);
    }

    /// The kind of room the listener is in.
    pub fn room(&self) -> u8 {
        self.room.kind()
    }

    /// How loud the room's echo is (`set_echo`).
    pub fn echo(&self) -> f32 {
        self.echo
    }

    /// Whether the world's sounds are placed for headphones from now on
    /// (`ears`), or for speakers.
    pub fn set_headphones(&mut self, headphones: bool) {
        self.headphones = headphones;
    }

    pub fn headphones(&self) -> bool {
        self.headphones
    }

    /// Whether the sound device says that it is headphones. Many do not say
    /// so, such as any in the socket of a sound card.
    pub fn on_headphones(&self) -> bool {
        (self.device.as_ref()).is_some_and(|device| device.headphones())
    }

    /// What is left of the sounds that come `way` from now on. The sounds that play already change
    /// with it. Nothing changes the sounds that come directly.
    pub fn set_passage(&mut self, way: HullWay, passage: Passage) {
        match way {
            HullWay::Direct => {}
            HullWay::Own => self.passages[0] = passage,
            HullWay::Outside => self.passages[1] = passage,
        }
    }

    fn passage(&self, way: HullWay) -> Passage {
        match way {
            HullWay::Direct => Passage::OPEN,
            HullWay::Own => self.passages[0],
            HullWay::Outside => self.passages[1],
        }
    }

    /// Whether the walls of the area can come before a sound that comes `way`. The hull alone says
    /// what is left of a sound that goes through it, and no wall is between the listener and their
    /// own ship.
    pub fn meets_walls(&self, way: HullWay) -> bool {
        way != HullWay::Own && self.passage(way).is_open()
    }

    fn track(&mut self, bus: Bus) -> &mut TrackHandle {
        &mut self.buses.get_mut(&bus).expect("every bus has a track").0
    }

    /// How much of a sound of the world in `bus` goes into the room's echo:
    /// as loud as its part of the mix, and nothing while there is no echo.
    fn echoed(&self, bus: Bus) -> f32 {
        if self.echo == 0.0 {
            return 0.0;
        }
        echoing(bus) * self.buses.get(&bus).map_or(1.0, |(_, volume)| *volume)
    }

    /// The sounds playing that a wall can come before: those with a place in
    /// the world (`spatial::placed`), within earshot.
    pub fn hideable(&self) -> impl Iterator<Item = Hideable> {
        self.voices
            .iter()
            .filter(|voice| {
                !voice.interface
                    && self.meets_walls(voice.hull)
                    && spatial::placed(&self.listener, &voice.emitter)
                    && spatial::volume(&self.listener, &voice.emitter) > 0.0
            })
            .map(|voice| Hideable {
                id: voice.started,
                emitter: voice.emitter,
                follows: voice.follows,
                core: voice.core,
                wall: voice.wall,
                heard_at: voice.heard_at,
            })
    }

    /// How much of the sound `id` (`hideable`) a wall hides from now on.
    pub fn set_wall(&mut self, id: u64, wall: f32) {
        if let Some(voice) = self.voices.iter_mut().find(|voice| voice.started == id) {
            voice.wall = wall;
        }
    }

    /// Where the sound `id` is heard from now on (units), if not where it is.
    pub fn set_heard_at(&mut self, id: u64, at: Option<Vec3>) {
        if let Some(voice) = self.voices.iter_mut().find(|voice| voice.started == id) {
            voice.heard_at = at;
        }
    }

    pub fn output(&self) -> Output {
        self.output
    }

    /// The sound device it plays on and the stream it writes there, or why
    /// no device is open, for the log (`None` for the capture).
    pub fn device(&self) -> Option<String> {
        self.device.as_ref().map(|device| device.described())
    }

    /// The sound device it plays on now, once each time that changed since
    /// the mixer opened or since the last call: a new default device, the
    /// same device opened again, or no device. `None` when nothing changed.
    pub fn device_changed(&mut self) -> Option<String> {
        let device = self.device.as_ref()?;
        let changes = device.changes();
        (changes != self.device_read).then(|| {
            self.device_read = changes;
            device.described()
        })
    }

    /// The clock (ms), once it runs.
    pub fn clock(&self) -> Option<f64> {
        self.clock
    }

    /// Sounds playing, and loops.
    pub fn voices(&self) -> (usize, usize) {
        let loops = self.loops.values().map(BTreeMap::len).sum();
        (self.voices.len(), loops)
    }

    /// The beds playing (not those played to their end), by name.
    pub fn beds(&self) -> impl Iterator<Item = &str> {
        self.beds
            .iter()
            .filter(|(_, playing)| !playing.handle.stopped())
            .map(|(name, _)| name.as_str())
    }

    /// Sounds begun, and of the others those out of earshot.
    pub fn counts(&self) -> (u64, u64) {
        (self.started, self.unheard)
    }

    pub fn listener(&self) -> &Listener {
        &self.listener
    }

    /// Plays `sound` when the clock reaches `ms` (at once if it is past).
    /// Asked for while hushed, it is placed as if asked before the pause,
    /// which then moves it on with the rest.
    pub fn play_at(&mut self, ms: f64, sound: Sound) {
        let paused = self
            .hushed
            .map_or(0.0, |since| self.clock.unwrap_or(since) - since);
        self.queue.push((ms - paused, sound));
    }

    /// Starts `sound` now, whatever waits (a movie up, a break): the
    /// interface's sounds, which KOTOR's menus make over a paused world.
    /// A pause that begins after it lets it play on to its end.
    pub fn play_now(&mut self, sound: Sound) {
        self.start(sound, true);
    }

    /// Where `entity` is now: its sounds that follow it go with it.
    pub fn place(&mut self, entity: u32, at: Vec3) {
        for voice in &mut self.voices {
            if voice.follows && voice.emitter.entity == Some(entity) {
                voice.emitter.at = at;
            }
        }
    }

    /// Keeps the loop `name` (`clip`) playing at `at` until the next
    /// `advance`. Loops are held afresh for every advance, as the game makes
    /// them every frame. Each holder has a sound of its own, up to `MOST_OWN`
    /// of them. Those past that play as one sound for each name, each ear's
    /// gains summed (at most full), at the first holder's speed. All of one
    /// name are together no louder in an ear than one at full volume. A sound
    /// is in step with the clock wherever it starts. A loop is never its
    /// holder's own, so never unplaced.
    pub fn hold(&mut self, name: &str, clip: &Clip, at: Holder) {
        self.held
            .entry((name.to_string(), at.hull))
            .or_insert_with(|| (clip.clone(), Vec::new()))
            .1
            .push(at);
    }

    /// Keeps the bed `name` (`stream`) playing until the next `advance`,
    /// heard alike in both ears wherever the listener is (music, ambience,
    /// a movie's sound). A bed begun fades in from silence, one no longer
    /// held fades out, a new gain is glided to, each over the bed's fade.
    /// One played to its end that is not looping stays silent while it is
    /// held: held again after a break, it begins anew.
    pub fn bed(&mut self, name: String, stream: Stream, bed: Bed) {
        self.held_beds.insert(name, (stream, bed));
    }

    /// Pauses every sound but the beds (a movie is up: the world waits
    /// for it), or lets them go on where they were. Sounds waiting for
    /// their time wait the pause out too: they keep their place after what
    /// was playing. The interface's sounds play on: a menu that pauses
    /// the world as it opens is still heard.
    pub fn hush(&mut self, hush: bool) {
        let clock = self.clock.unwrap_or(0.0);
        match (hush, self.hushed) {
            (true, None) => {
                self.hushed = Some(clock);
                let handles = self.voices.iter_mut().filter_map(Voice::world);
                let loops = self.loops.values_mut().flat_map(BTreeMap::values_mut);
                for handle in handles.chain(loops.map(|held| &mut held.handle)) {
                    handle.pause(Tween::default());
                }
            }
            (false, Some(since)) => {
                self.hushed = None;
                for (at, _) in &mut self.queue {
                    *at += clock - since;
                }
                let handles = self.voices.iter_mut().filter_map(Voice::world);
                let loops = self.loops.values_mut().flat_map(BTreeMap::values_mut);
                for handle in handles.chain(loops.map(|held| &mut held.handle)) {
                    handle.resume(Tween::default());
                }
            }
            _ => {}
        }
    }

    /// Stops `entity`'s sound in `channel` now, and any waiting to start
    /// there (a line cut short).
    pub fn stop(&mut self, entity: u32, channel: Channel) {
        let theirs =
            |emitter: &Emitter, slot: Channel| emitter.entity == Some(entity) && slot == channel;
        self.queue
            .retain(|(_, sound)| !theirs(&sound.emitter, sound.channel));
        self.voices.retain_mut(|voice| {
            let stop = theirs(&voice.emitter, voice.channel);
            if stop {
                voice.handle.stop(Tween::default());
            }
            !stop
        });
    }

    /// Stops every sound in `channel` now, whoever's it is, and any waiting
    /// to start there: the barks' voices when a conversation's line
    /// begins.
    pub fn stop_channel(&mut self, channel: Channel) {
        self.queue.retain(|(_, sound)| sound.channel != channel);
        self.voices.retain_mut(|voice| {
            let stop = voice.channel == channel;
            if stop {
                voice.handle.stop(Tween::default());
            }
            !stop
        });
    }

    /// Measures everything from another origin from now on, the listener too. `place` moves a point
    /// (units) there, and `turn` turns a direction. Nothing is heard differently, because
    /// everything keeps its place around the listener.
    pub fn move_along(&mut self, place: &dyn Fn(Vec3) -> Vec3, turn: &dyn Fn(Vec3) -> Vec3) {
        let voices = (self.voices.iter_mut())
            .map(|voice| (&mut voice.emitter, &mut voice.core, &mut voice.heard_at));
        let queue = (self.queue.iter_mut())
            .map(|(_, sound)| (&mut sound.emitter, &mut sound.core, &mut sound.heard_at));
        for (emitter, core, heard_at) in voices.chain(queue) {
            emitter.at = place(emitter.at);
            *core = place(*core);
            *heard_at = heard_at.map(place);
        }
        let listener = &mut self.listener;
        listener.origin = place(listener.origin);
        listener.right = turn(listener.right);
        listener.up = turn(listener.up);
    }

    /// Who hears from now on.
    pub fn listen(&mut self, listener: Listener) {
        self.listener = listener;
    }

    /// Puts the clock at `ms` without mixing the time in between. This is
    /// for a jump of the game's clock, such as a save being loaded. The
    /// sounds still waiting belong to the world before the jump, so they
    /// are dropped.
    pub fn jump_to(&mut self, ms: f64) {
        self.queue.clear();
        if self.hushed.is_some() {
            self.hushed = Some(ms);
        }
        self.clock = Some(ms);
    }

    /// Stops every active voice, loop and bed and clears queued audio and the
    /// clock, and puts the room's echo out, so the live device stream can be
    /// reused across session switches.
    pub fn reset(&mut self) {
        self.queue.clear();
        self.held.clear();
        self.held_beds.clear();
        for mut voice in self.voices.drain(..) {
            voice.handle.stop(Tween::default());
        }
        for held in std::mem::take(&mut self.loops).values_mut() {
            silence(held, Tween::default());
        }
        for (_, playing) in std::mem::take(&mut self.beds) {
            playing.handle.stop(Tween::default());
        }
        self.clock = None;
        self.hushed = None;
        self.room.put_out();
    }

    /// Moves the clock to `ms`: the sounds due start at their times, and
    /// every voice is placed for the listener. A capture gives back the
    /// mix made on the way (interleaved left and right, `CAPTURE_RATE`).
    pub fn advance(&mut self, ms: f64) -> Vec<f32> {
        let mut mixed = Vec::new();
        let clock = *self.clock.get_or_insert(ms);
        let mut due = Vec::new();
        let hushed = self.hushed.is_some();
        self.queue.retain(|(at, sound)| {
            let now = *at <= ms && !hushed;
            if now {
                due.push((at.max(clock), sound.clone()));
            }
            !now
        });
        due.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (at, sound) in due {
            self.render_to(at, &mut mixed);
            self.start(sound, false);
        }
        if hushed {
            self.held.clear();
        } else {
            self.respatialize();
            self.keep_loops();
        }
        self.keep_beds();
        self.render_to(ms.max(clock), &mut mixed);
        mixed
    }

    /// How a sound of `emitter`'s reaches each ear, and where from for two
    /// ears. With headphones both get it alike, and `ears` does the rest.
    fn placed(&self, emitter: &Emitter) -> ((f32, f32), Option<Vec3>) {
        let ears = spatial::gains(&self.listener, emitter);
        let from = (self.headphones)
            .then(|| spatial::from(&self.listener, emitter))
            .flatten();
        if from.is_none() || ears == (0.0, 0.0) {
            return (ears, from);
        }
        let volume = spatial::EAR_SHARE * spatial::volume(&self.listener, emitter);
        ((volume, volume), from)
    }

    /// The loops held since the last advance play, placed; the others stop.
    fn keep_loops(&mut self) {
        let mut held: Vec<(LoopKey, Clip, Vec<Heard>)> = (std::mem::take(&mut self.held))
            .into_iter()
            .map(|(name, (clip, holders))| {
                let heard = holders.iter().map(|holder| self.heard(holder)).collect();
                (name, clip, heard)
            })
            .collect();
        let mut loops = std::mem::take(&mut self.loops);
        self.own_loops(&mut held, &loops);
        for (name, playing) in &mut loops {
            if !held.iter().any(|(held, ..)| held == name) {
                silence(playing, Tween::default());
            }
        }
        for (name, clip, mut heard) in held {
            let hull = self.passage(name.1);
            let playing = loops.entry(name).or_default();
            // A loop with one holder goes on, whoever that is now.
            if let [only] = &heard[..]
                && playing.len() == 1
                && let Some((_, sound)) = playing.pop_first()
            {
                playing.insert(only.id, sound);
            }
            // All of them are no louder in an ear than one at full volume.
            let ear = |of: fn(&Heard) -> f32| {
                let all = heard.iter().map(|heard| of(heard) * of(heard)).sum::<f32>();
                all.sqrt().max(1.0)
            };
            let most = (ear(|heard| heard.ears.0), ear(|heard| heard.ears.1));
            for heard in &mut heard {
                heard.ears = (heard.ears.0 / most.0, heard.ears.1 / most.1);
            }
            playing.retain(|id, sound| {
                let kept = heard.iter().any(|heard| heard.id == *id);
                if !kept {
                    // Its holder may only have lost its own sound.
                    let fades = !heard.is_empty();
                    (sound.handle).stop(if fades {
                        fade(CHANGE)
                    } else {
                        Tween::default()
                    });
                }
                kept
            });
            for heard in heard {
                self.keep_loop((&clip, hull), playing, heard);
            }
        }
        loops.retain(|_, playing| !playing.is_empty());
        self.loops = loops;
    }

    /// How `holder`'s loop is heard as a sound of its own.
    fn heard(&self, holder: &Holder) -> Heard {
        let emitter = Emitter {
            at: holder.heard_at.unwrap_or(holder.at),
            entity: None,
            falloff: holder.falloff,
        };
        let way = Way {
            volume: spatial::volume(&self.listener, &emitter),
            wall: holder.wall,
        };
        let (ears, from) = self.placed(&emitter);
        let speakers = spatial::gains(&self.listener, &emitter);
        let gain = holder.gain * way.through();
        Heard {
            id: Some(holder.id),
            ears: (ears.0 * gain, ears.1 * gain),
            speakers: (speakers.0 * gain, speakers.1 * gain),
            ways: vec![(way, (ears.0 + ears.1) * gain)],
            from,
            rate: holder.rate,
        }
    }

    /// Leaves a sound of their own to `MOST_OWN` of the holders of loops that
    /// several hold, the loudest, and adds the others of each loop up.
    fn own_loops(
        &self,
        held: &mut [(LoopKey, Clip, Vec<Heard>)],
        playing: &BTreeMap<LoopKey, Loops>,
    ) {
        let mut loudest: Vec<(f32, usize, Option<u64>)> = Vec::new();
        for (at, (name, _, heard)) in held.iter_mut().enumerate() {
            if heard.len() < 2 {
                continue;
            }
            heard.retain(|heard| heard.loud() > 0.0);
            let owns = |id| {
                playing
                    .get(name)
                    .is_some_and(|sounds| sounds.contains_key(&id))
            };
            loudest.extend(heard.iter().map(|heard| {
                let keeps = if owns(heard.id) { KEEPS } else { 1.0 };
                (heard.loud() * keeps, at, heard.id)
            }));
        }
        if loudest.len() <= MOST_OWN {
            return;
        }
        loudest.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, at, id) in loudest.split_off(MOST_OWN) {
            let heard = &mut held[at].2;
            let Some(place) = heard.iter().position(|heard| heard.id == id) else {
                continue;
            };
            let one = heard.remove(place);
            match heard.iter_mut().find(|heard| heard.id.is_none()) {
                Some(rest) => {
                    rest.ears.0 = (rest.ears.0 + one.speakers.0).min(1.0);
                    rest.ears.1 = (rest.ears.1 + one.speakers.1).min(1.0);
                    rest.ways.extend(one.ways);
                }
                // Several places are no one place for two ears. Such a sound
                // is placed as for speakers.
                None => heard.push(Heard {
                    id: None,
                    ears: one.speakers,
                    from: None,
                    ..one
                }),
            }
        }
    }

    /// Starts or places one of the sounds that play the loop `clip`, of which
    /// a hull leaves `hull`.
    fn keep_loop(&mut self, (clip, hull): (&Clip, Passage), playing: &mut Loops, heard: Heard) {
        let echoed = self.echoed(Bus::Effects);
        let (volume, panning) = stereo(heard.ears.0, heard.ears.1);
        let rate = PlaybackRate(heard.rate);
        if let Some(Loop { handle, told, .. }) = playing.get_mut(&heard.id) {
            told.pass(hull);
            told.set_mean(heard.ways.into_iter(), echoed);
            told.face(heard.from);
            handle.set_volume(volume, Tween::default());
            handle.set_panning(panning, Tween::default());
            handle.set_playback_rate(rate, Tween::default());
            return;
        }
        let turn = (0..)
            .find(|turn| playing.values().all(|other| other.turn != *turn))
            .unwrap_or(0);
        let clock = self.clock.expect("set by advance") / 1000.0;
        let seconds = clip.seconds();
        let along = clock + f64::from(turn) * APART * seconds;
        let mut data = (clip.0)
            .loop_region(..)
            .start_position(along % seconds.max(f64::EPSILON))
            .volume(volume)
            .panning(panning)
            .playback_rate(rate);
        if !playing.is_empty() {
            data = data.fade_in_tween(fade(CHANGE));
        }
        let told = Told::new(Way::OPEN, hull, echoed, heard.from);
        told.set_mean(heard.ways.into_iter(), echoed);
        let sent = Sent {
            data,
            told: told.clone(),
            feed: self.feed.clone(),
        };
        if let Ok(handle) = self.track(Bus::Effects).play(sent) {
            playing.insert(heard.id, Loop { handle, told, turn });
        }
    }

    /// The beds held since the last advance play; the others fade out.
    fn keep_beds(&mut self) {
        let held = std::mem::take(&mut self.held_beds);
        self.beds.retain(|name, playing| {
            let kept = held.contains_key(name);
            if !kept {
                playing.handle.stop(fade(playing.bed.fade));
            }
            kept
        });
        for (name, (stream, bed)) in held {
            let echoed = self.echoed(bed.bus);
            let (share, panning, from) = self.beside(&bed);
            let volume = bed.gain * bed.way.map_or(1.0, Way::loud) * share;
            if let Some(playing) = self.beds.get_mut(&name) {
                if playing.volume != volume {
                    playing.volume = volume;
                    // Only its way changed: the listener moved.
                    let glide = if playing.bed.gain == bed.gain {
                        10.0
                    } else {
                        bed.fade
                    };
                    (playing.handle).set_volume(decibels(volume), fade(glide));
                }
                if playing.panning != panning {
                    playing.panning = panning;
                    playing.handle.set_panning(panning, Tween::default());
                }
                if let (Some(told), Some(way)) = (&playing.told, bed.way) {
                    told.set(way, echoed);
                    told.face(from);
                }
                playing.bed = bed;
                continue;
            }
            let data = BedData {
                stream,
                volume: decibels(volume),
                panning,
                fade_in: fade(bed.fade),
                looping: bed.looping,
                inline: self.output == Output::Capture,
            };
            let told = (bed.way).map(|way| Told::new(way, Passage::OPEN, echoed, from));
            let played = match &told {
                Some(told) => {
                    let sent = Sent {
                        data,
                        told: told.clone(),
                        feed: self.feed.clone(),
                    };
                    self.track(bed.bus).play(sent)
                }
                None => self.track(bed.bus).play(data),
            };
            if let Ok(handle) = played {
                let playing = Playing {
                    handle,
                    bed,
                    volume,
                    panning,
                    told,
                };
                self.beds.insert(name, playing);
            }
        }
    }

    /// How loud a bed is for the side it is heard from, 1 as in both ears
    /// alike, which side that is, and where from for two ears.
    fn beside(&self, bed: &Bed) -> (f32, Panning, Option<Vec3>) {
        let Some(at) = bed.at else {
            return (1.0, Panning::CENTER, None);
        };
        let emitter = Emitter {
            at,
            entity: None,
            falloff: Falloff::Range {
                near: f32::INFINITY,
                far: f32::INFINITY,
                placed: true,
            },
        };
        let ((left, right), from) = self.placed(&emitter);
        let loud = ((left * left + right * right) / 2.0).sqrt();
        (loud / spatial::EAR_SHARE, stereo(left, right).1, from)
    }

    fn render_to(&mut self, ms: f64, mixed: &mut Vec<f32>) {
        let clock = self.clock.expect("set by advance");
        if ms <= clock {
            return;
        }
        if let Backing::Capture(Some(renderer)) = self.manager.backend_mut() {
            let renderer = renderer.get_mut().expect("the renderer is only used here");
            let rate = f64::from(CAPTURE_RATE);
            let frames = ((ms * rate / 1000.0).round() - (clock * rate / 1000.0).round()) as usize;
            let begin = mixed.len();
            mixed.resize(begin + frames * 2, 0.0);
            renderer.on_start_processing();
            renderer.process(&mut mixed[begin..], 2);
        }
        self.clock = Some(ms);
    }

    /// The next `frames` frames of the mix as a device with `channels`
    /// channels at `rate` gets them, in samples of type `T`, filled by the
    /// code that fills a device's stream (`output::fill`). The mix moves to
    /// `rate` for good. A capture only; others give nothing.
    #[cfg(feature = "probes")]
    pub(crate) fn device_frames<T>(&mut self, rate: u32, channels: u16, frames: usize) -> Vec<T>
    where
        T: cpal::SizedSample + cpal::FromSample<f32>,
    {
        let Backing::Capture(Some(renderer)) = self.manager.backend_mut() else {
            return Vec::new();
        };
        let renderer = renderer.get_mut().expect("the renderer is only used here");
        renderer.on_change_sample_rate(rate);
        let mut out = vec![T::EQUILIBRIUM; frames * usize::from(channels)];
        crate::output::fill(renderer, &mut Vec::new(), &mut out, channels);
        out
    }

    fn start(&mut self, sound: Sound, interface: bool) {
        let emitter = heard_from(sound.emitter, sound.heard_at);
        let ((left, right), from) = self.placed(&emitter);
        if left == 0.0 && right == 0.0 {
            self.unheard += 1;
            return;
        }
        // Sounds played to their end give their places back first. While a
        // pause lasts nothing else takes them out, so a menu's sounds
        // filled every place and took paused sounds' places.
        self.voices
            .retain(|voice| voice.handle.state() != PlaybackState::Stopped);
        let own = sound.emitter.entity.is_some() && sound.emitter.entity == self.listener.entity;
        let taken = self.voices.iter().position(|voice| {
            sound.channel.cuts_off(voice.channel)
                && (sound.channel.is_global() || voice.emitter.entity == sound.emitter.entity)
        });
        let freed = taken
            .or_else(|| (self.voices.len() >= MOST_VOICES).then(|| self.oldest(own, interface))?);
        if let Some(at) = freed {
            self.voices.swap_remove(at).handle.stop(Tween::default());
        } else if self.voices.len() >= MOST_VOICES {
            return;
        }
        let bus = if sound.channel.is_voice() {
            Bus::Voice
        } else {
            Bus::Effects
        };
        let way = Way {
            volume: spatial::volume(&self.listener, &emitter),
            wall: sound.wall,
        };
        let hull = self.passage(sound.hull);
        let told = (!interface).then(|| Told::new(way, hull, self.echoed(bus), from));
        let gain = sound.gain * if interface { 1.0 } else { way.through() };
        let (volume, panning) = stereo(left * gain, right * gain);
        let data = sound
            .clip
            .0
            .clone()
            .volume(volume)
            .panning(panning)
            .playback_rate(PlaybackRate(sound.rate));
        let played = match &told {
            Some(told) => {
                let sent = Sent {
                    data,
                    told: told.clone(),
                    feed: self.feed.clone(),
                };
                self.track(bus).play(sent)
            }
            None => self.track(bus).play(data),
        };
        let Ok(handle) = played else {
            return;
        };
        self.started += 1;
        self.voices.push(Voice {
            handle,
            emitter: sound.emitter,
            channel: sound.channel,
            follows: sound.follows,
            gain: sound.gain,
            started: self.started,
            interface,
            wall: sound.wall,
            heard_at: sound.heard_at,
            core: sound.core,
            hull: sound.hull,
            told,
        });
    }

    /// The voice that gives way to a new one: the oldest, but never the
    /// listener's own for another's, and never an interface sound for a
    /// sound of the world (`interface` is whether the new one is one), so
    /// a fight's sounds do not cut a menu's click short.
    fn oldest(&self, own: bool, interface: bool) -> Option<usize> {
        self.voices
            .iter()
            .enumerate()
            .filter(|(_, voice)| interface || !voice.interface)
            .filter(|(_, voice)| {
                own || voice.emitter.entity.is_none()
                    || voice.emitter.entity != self.listener.entity
            })
            .min_by_key(|(_, voice)| voice.started)
            .map(|(at, _)| at)
    }

    /// Every voice's ears for where it and the listener are now; a voice
    /// gone silent (out of earshot, but not a voice's) stops.
    fn respatialize(&mut self) {
        let listener = self.listener;
        let (voices, effects) = (self.echoed(Bus::Voice), self.echoed(Bus::Effects));
        let mut playing = std::mem::take(&mut self.voices);
        playing.retain_mut(|voice| {
            if voice.handle.state() == PlaybackState::Stopped {
                return false;
            }
            // Nobody says how these are heard any more (`hideable`), so what was
            // said last does not count.
            if !spatial::placed(&listener, &voice.emitter) || !self.meets_walls(voice.hull) {
                (voice.wall, voice.heard_at) = (0.0, None);
            } else if spatial::volume(&listener, &voice.emitter) == 0.0 {
                voice.heard_at = None;
            }
            let emitter = heard_from(voice.emitter, voice.heard_at);
            let ((left, right), from) = self.placed(&emitter);
            if left == 0.0 && right == 0.0 && !voice.channel.is_voice() {
                voice.handle.stop(Tween::default());
                return false;
            }
            let mut gain = voice.gain;
            if let Some(told) = &voice.told {
                let way = Way {
                    volume: spatial::volume(&listener, &emitter),
                    wall: voice.wall,
                };
                gain *= way.through();
                told.pass(self.passage(voice.hull));
                told.set(
                    way,
                    if voice.channel.is_voice() {
                        voices
                    } else {
                        effects
                    },
                );
                told.face(from);
            }
            let (volume, panning) = stereo(left * gain, right * gain);
            voice.handle.set_volume(volume, Tween::default());
            voice.handle.set_panning(panning, Tween::default());
            true
        });
        self.voices = playing;
    }
}

/// `emitter` where it is heard, if that is another place than its own.
fn heard_from(emitter: Emitter, at: Option<Vec3>) -> Emitter {
    Emitter {
        at: at.unwrap_or(emitter.at),
        ..emitter
    }
}

/// Stops each of a loop's sounds.
fn silence(playing: &mut Loops, tween: Tween) {
    for sound in std::mem::take(playing).values_mut() {
        sound.handle.stop(tween);
    }
}

/// kira's volume and panning for the ears' gains: its panning keeps the
/// power (both ears at 1 in the middle), so the volume carries the rest.
fn stereo(left: f32, right: f32) -> (Decibels, Panning) {
    let power = left * left + right * right;
    if power == 0.0 {
        return (Decibels::SILENCE, Panning::CENTER);
    }
    let towards_right = right * right / power;
    (
        decibels((power / 2.0).sqrt()),
        Panning(towards_right * 2.0 - 1.0),
    )
}

/// A straight glide over `ms`.
fn fade(ms: f64) -> Tween {
    Tween {
        duration: Duration::from_secs_f64(ms.max(0.0) / 1000.0),
        ..Tween::default()
    }
}

fn decibels(amplitude: f32) -> Decibels {
    if amplitude <= 0.0 {
        Decibels::SILENCE
    } else {
        Decibels((20.0 * amplitude.log10()).max(Decibels::SILENCE.0))
    }
}
