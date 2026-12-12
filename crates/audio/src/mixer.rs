use std::collections::BTreeMap;
use std::sync::Mutex;

use glam::Vec3;
use std::time::Duration;

use kira::backend::cpal::cpal::traits::{DeviceTrait, HostTrait};
use kira::backend::cpal::cpal::{self, ErrorKind, SampleFormat};
use kira::backend::cpal::{CpalBackend, Error as CpalError};
use kira::backend::{Backend, Renderer};
use kira::effect::compressor::CompressorBuilder;
use kira::effect::volume_control::VolumeControlBuilder;
use kira::sound::PlaybackState;
use kira::sound::static_sound::StaticSoundHandle;
use kira::track::{MainTrackBuilder, TrackBuilder, TrackHandle};
use kira::{
    AudioManager, AudioManagerSettings, Capacities, Decibels, Panning, PlaybackRate, Tween,
};

use crate::clip::Clip;
use crate::device::{self, Choice};
use crate::output::{DeviceStream, Opening};
use crate::spatial::{self, Emitter, Falloff, Listener};
use crate::stream::{BedData, BedHandle, Stream};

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
/// gain (1 as made) and speed (1 as made; faster is higher).
#[derive(Clone)]
pub struct Sound {
    pub clip: Clip,
    pub emitter: Emitter,
    pub channel: Channel,
    pub follows: bool,
    pub gain: f32,
    pub rate: f64,
}

/// How a bed (`Mixer::bed`) plays: its part of the mix, its gain, whether
/// it loops, and how long it takes to fade in, out, or to a new gain (ms).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bed {
    pub bus: Bus,
    pub gain: f32,
    pub looping: bool,
    pub fade: f64,
}

/// A loop's holder: where it has it, how it falls off there and at what
/// gain.
pub type Holder = (Vec3, Falloff, f32, f64);

/// A bed playing (or played to its end, while still held).
struct Playing {
    handle: BedHandle,
    bed: Bed,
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
}

impl Voice {
    /// Its handle, unless it is an interface sound, which a pause leaves.
    fn world(&mut self) -> Option<&mut StaticSoundHandle> {
        (!self.interface).then_some(&mut self.handle)
    }
}

/// kira's output: kira's own stream on the device (32-bit floats), kjk's
/// stream on the device (`output`, any sample type), or the renderer the
/// capture drives itself. The locks are there only so the mixer can be
/// shared.
enum Backing {
    Device(CpalBackend),
    Own {
        opening: Option<Mutex<Opening>>,
        stream: Option<DeviceStream>,
    },
    Capture(Option<Box<Mutex<Renderer>>>),
}

/// What `Backing` opens: the device in this way, or the capture.
enum Setup {
    Device(Choice),
    Capture,
}

/// Why the device did not open, and whether another program (or the mix
/// before this one, still letting go) holds it.
struct Refusal {
    busy: bool,
    message: String,
}

impl Refusal {
    /// A refusal from anything but a busy device.
    fn other(message: String) -> Refusal {
        Refusal {
            busy: false,
            message,
        }
    }
}

impl From<CpalError> for Refusal {
    fn from(error: CpalError) -> Refusal {
        let busy = matches!(&error, CpalError::CpalError(error)
            if error.kind() == ErrorKind::DeviceBusy);
        Refusal {
            busy,
            message: error.to_string(),
        }
    }
}

/// How many times a busy device is asked again, and how long apart (ms):
/// the mix before this one lets its device go within half a second.
const BUSY_TRIES: u32 = 10;
const BUSY_WAIT: u64 = 100;

impl Backend for Backing {
    type Settings = Setup;
    type Error = Refusal;

    fn setup(setup: Setup, buffer: usize) -> Result<(Backing, u32), Refusal> {
        match setup {
            Setup::Device(choice) if choice.format == SampleFormat::F32 => {
                CpalBackend::setup(choice.settings, buffer)
                    .map(|(backend, rate)| (Backing::Device(backend), rate))
                    .map_err(Refusal::from)
            }
            Setup::Device(choice) => {
                let opening = own_opening(choice).map_err(Refusal::other)?;
                let rate = opening.config.sample_rate;
                let backing = Backing::Own {
                    opening: Some(Mutex::new(opening)),
                    stream: None,
                };
                Ok((backing, rate))
            }
            Setup::Capture => Ok((Backing::Capture(None), CAPTURE_RATE)),
        }
    }

    fn start(&mut self, renderer: Renderer) -> Result<(), Refusal> {
        match self {
            Backing::Device(backend) => backend.start(renderer).map_err(Refusal::from),
            Backing::Own { opening, stream } => {
                let opening = opening
                    .take()
                    .ok_or_else(|| Refusal::other("the stream was started twice".into()))?
                    .into_inner()
                    .map_err(|error| Refusal::other(error.to_string()))?;
                *stream = Some(DeviceStream::open(opening, renderer).map_err(Refusal::other)?);
                Ok(())
            }
            Backing::Capture(slot) => {
                *slot = Some(Box::new(Mutex::new(renderer)));
                Ok(())
            }
        }
    }
}

/// The stream kjk opens itself for `choice`: its device's own stream when
/// `choice` names none.
fn own_opening(choice: Choice) -> Result<Opening, String> {
    let config = match choice.settings.config {
        Some(config) => config,
        None => {
            let device = match &choice.settings.device {
                Some(device) => device.clone(),
                None => cpal::default_host()
                    .default_output_device()
                    .ok_or("no default sound device")?,
            };
            device
                .default_output_config()
                .map_err(|error| error.to_string())?
                .config()
        }
    };
    Ok(Opening {
        device: choice.settings.device,
        config,
        format: choice.format,
    })
}

/// kira's manager on `setup`, with the whole mix's volume and limiter.
fn open(setup: Setup) -> Result<AudioManager<Backing>, Refusal> {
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

/// kira's manager on the sound device: each of the device's settings in
/// turn (`device::candidates`), a busy device asked again a few times
/// first, with the device it plays on (`device::describe`). The error names
/// every refusal.
fn open_device() -> Result<(AudioManager<Backing>, String), String> {
    let mut refusals = Vec::new();
    for choice in device::candidates() {
        for _ in 0..BUSY_TRIES {
            match open(Setup::Device(choice.clone())) {
                Ok(manager) => return Ok((manager, device::describe(&choice))),
                Err(refusal) if refusal.busy => {
                    std::thread::sleep(Duration::from_millis(BUSY_WAIT));
                    refusals.push(refusal.message);
                }
                Err(refusal) => {
                    refusals.push(refusal.message);
                    break;
                }
            }
        }
    }
    refusals.dedup();
    Err(refusals.join("; "))
}

/// The view's sounds on the game's clock (ms): each plays when the clock
/// reaches its time, and every voice is placed again for the listener as
/// the clock moves.
pub struct Mixer {
    manager: AudioManager<Backing>,
    output: Output,
    /// The sound device it plays on and the stream it writes there
    /// (`None` for the capture).
    device: Option<String>,
    listener: Listener,
    voices: Vec<Voice>,
    /// Sounds waiting for their time, in the order they were asked for.
    queue: Vec<(f64, Sound)>,
    /// The clock: how far the mix has come (`None` before the first
    /// `advance`).
    clock: Option<f64>,
    started: u64,
    /// Sounds that began out of earshot, never heard.
    unheard: u64,
    /// The loops held since the last `advance`, by name: the clip, and
    /// each holder's.
    held: BTreeMap<String, (Clip, Vec<Holder>)>,
    /// The loops playing, by name.
    loops: BTreeMap<String, StaticSoundHandle>,
    /// The beds held since the last `advance`, and those playing, by name.
    held_beds: BTreeMap<String, (Stream, Bed)>,
    beds: BTreeMap<String, Playing>,
    /// Since when (the clock, ms) every sound but the beds is paused
    /// (`hush`).
    hushed: Option<f64>,
    /// Each part's track and its volume (1 as mixed).
    buses: BTreeMap<Bus, (TrackHandle, f32)>,
}

impl Mixer {
    pub fn new(output: Output) -> Result<Mixer, String> {
        let (mut manager, device) = match output {
            Output::Device => {
                let (manager, device) = open_device()?;
                (manager, Some(device))
            }
            Output::Capture => (
                open(Setup::Capture).map_err(|refusal| refusal.message)?,
                None,
            ),
        };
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
            listener: Listener::default(),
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

    fn track(&mut self, bus: Bus) -> &mut TrackHandle {
        &mut self.buses.get_mut(&bus).expect("every bus has a track").0
    }

    pub fn output(&self) -> Output {
        self.output
    }

    /// The sound device it plays on and the stream it writes there, for
    /// the log (`None` for the capture).
    pub fn device(&self) -> Option<&str> {
        self.device.as_deref()
    }

    /// The clock (ms), once it runs.
    pub fn clock(&self) -> Option<f64> {
        self.clock
    }

    /// Sounds playing, and loops.
    pub fn voices(&self) -> (usize, usize) {
        (self.voices.len(), self.loops.len())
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
    /// them every frame; the holders of one name play as one sound, each
    /// ear's gains summed (at most full), at the first holder's speed, in
    /// step with the clock wherever it starts. A loop is never its holder's
    /// own, so never unplaced.
    pub fn hold(&mut self, name: &str, clip: &Clip, at: Holder) {
        self.held
            .entry(name.to_string())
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
                for handle in handles.chain(self.loops.values_mut()) {
                    handle.pause(Tween::default());
                }
            }
            (false, Some(since)) => {
                self.hushed = None;
                for (at, _) in &mut self.queue {
                    *at += clock - since;
                }
                let handles = self.voices.iter_mut().filter_map(Voice::world);
                for handle in handles.chain(self.loops.values_mut()) {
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
    /// clock so the live device stream can be reused across session switches.
    pub fn reset(&mut self) {
        self.queue.clear();
        self.held.clear();
        self.held_beds.clear();
        for mut voice in self.voices.drain(..) {
            voice.handle.stop(Tween::default());
        }
        for (_, mut handle) in std::mem::take(&mut self.loops) {
            handle.stop(Tween::default());
        }
        for (_, playing) in std::mem::take(&mut self.beds) {
            playing.handle.stop(Tween::default());
        }
        self.clock = None;
        self.hushed = None;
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

    /// The loops held since the last advance play, placed; the others stop.
    fn keep_loops(&mut self) {
        let held = std::mem::take(&mut self.held);
        let clock = self.clock.expect("set by advance") / 1000.0;
        self.loops.retain(|name, handle| {
            let kept = held.contains_key(name);
            if !kept {
                handle.stop(Tween::default());
            }
            kept
        });
        for (name, (clip, places)) in held {
            let (left, right) = places
                .iter()
                .map(|&(at, falloff, gain, _)| {
                    let emitter = Emitter {
                        at,
                        entity: None,
                        falloff,
                    };
                    let (left, right) = spatial::gains(&self.listener, &emitter);
                    (left * gain, right * gain)
                })
                .fold((0.0f32, 0.0f32), |(l, r), (left, right)| {
                    (l + left, r + right)
                });
            let (volume, panning) = stereo(left.min(1.0), right.min(1.0));
            let rate = places.first().map_or(1.0, |&(.., rate)| rate);
            if let Some(handle) = self.loops.get_mut(&name) {
                handle.set_volume(volume, Tween::default());
                handle.set_panning(panning, Tween::default());
                handle.set_playback_rate(PlaybackRate(rate), Tween::default());
                continue;
            }
            let data = clip
                .0
                .loop_region(..)
                .start_position(clock % clip.seconds().max(f64::EPSILON))
                .volume(volume)
                .panning(panning)
                .playback_rate(PlaybackRate(rate));
            if let Ok(handle) = self.track(Bus::Effects).play(data) {
                self.loops.insert(name, handle);
            }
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
            if let Some(playing) = self.beds.get_mut(&name) {
                if playing.bed.gain != bed.gain {
                    playing
                        .handle
                        .set_volume(decibels(bed.gain), fade(bed.fade));
                }
                playing.bed = bed;
                continue;
            }
            let data = BedData {
                stream,
                volume: decibels(bed.gain),
                fade_in: fade(bed.fade),
                looping: bed.looping,
                inline: self.output == Output::Capture,
            };
            if let Ok(handle) = self.track(bed.bus).play(data) {
                self.beds.insert(name, Playing { handle, bed });
            }
        }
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
        let (left, right) = spatial::gains(&self.listener, &sound.emitter);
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
        let (volume, panning) = stereo(left * sound.gain, right * sound.gain);
        let data = sound
            .clip
            .0
            .clone()
            .volume(volume)
            .panning(panning)
            .playback_rate(PlaybackRate(sound.rate));
        let bus = if sound.channel.is_voice() {
            Bus::Voice
        } else {
            Bus::Effects
        };
        let Ok(handle) = self.track(bus).play(data) else {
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
        self.voices.retain_mut(|voice| {
            if voice.handle.state() == PlaybackState::Stopped {
                return false;
            }
            let (left, right) = spatial::gains(&listener, &voice.emitter);
            if left == 0.0 && right == 0.0 && !voice.channel.is_voice() {
                voice.handle.stop(Tween::default());
                return false;
            }
            let (volume, panning) = stereo(left * voice.gain, right * voice.gain);
            voice.handle.set_volume(volume, Tween::default());
            voice.handle.set_panning(panning, Tween::default());
            true
        });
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
