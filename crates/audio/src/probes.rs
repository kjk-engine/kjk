//! The probes of the sound device's stream (kjk issue 402).
//!
//! A Mac cannot present the 6- and 8-channel devices that Windows spatial
//! sound presents, so these probes feed a known stereo signal through the
//! same code that fills a device's stream, for made-up devices. Each device
//! has 1, 2, 4, 6 or 8 channels, a sample rate of 44.1 kHz or 48 kHz, and
//! takes 32-bit floats or 16-, 24- or 32-bit integers.

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use glam::Vec3;
use kira::backend::cpal::cpal::{
    BufferSize, FromSample, I24, SampleFormat, SizedSample, SupportedBufferSize,
    SupportedStreamConfig,
};

use crate::device;
use crate::output::{Host, Lease, Meaning, Opening, Refused, Reports, Timing};
use crate::{Channel, Clip, Emitter, Falloff, Holder, HullWay, Mixer, Output, Sound};

/// The rate of the test signal's clip.
const CLIP_RATE: u32 = 22_050;
/// The test signal's left side: a square wave of 220.5 Hz, which turns
/// over every 50 of the clip's samples. Its right side turns over every
/// 100 samples, at 110.25 Hz, so swapped sides are told apart.
const LEFT_TURN: u32 = 50;
const RIGHT_TURN: u32 = 100;
/// How much of the mix each probe reads, in seconds.
const SECONDS: f64 = 0.25;

/// The probes, each a name and its outcome (`Ok` with what was measured,
/// `Err` with what went wrong).
pub fn device_layouts() -> Vec<(String, Result<String, String>)> {
    let mut probes = Vec::new();
    for channels in [1u16, 2, 4, 6, 8] {
        for rate in [44_100u32, 48_000] {
            for format in [
                SampleFormat::F32,
                SampleFormat::I16,
                SampleFormat::I24,
                SampleFormat::I32,
            ] {
                let name = format!("a {channels}-channel {rate} Hz {format} device");
                probes.push((name, layout(channels, rate, format)));
            }
        }
    }
    for channels in [1u16, 2, 4, 6, 8] {
        let written = device::windows_format(channels);
        let wanted = if channels > 2 {
            SampleFormat::I32
        } else {
            SampleFormat::F32
        };
        let outcome = if written == wanted {
            Ok(format!("written in {written}"))
        } else {
            Err(format!("written in {written}, not {wanted}"))
        };
        probes.push((
            format!("a {channels}-channel Windows device's sample type"),
            outcome,
        ));
    }
    probes
}

/// Checks one device: its first channel carries the left side and its
/// second the right, at the device's rate, and its other channels are
/// silent. A one-channel device carries the average of the two sides.
fn layout(channels: u16, rate: u32, format: SampleFormat) -> Result<String, String> {
    let device = match format {
        SampleFormat::I16 => heard::<i16>(channels, rate)?,
        SampleFormat::I24 => heard::<I24>(channels, rate)?,
        SampleFormat::I32 => heard::<i32>(channels, rate)?,
        _ => heard::<f32>(channels, rate)?,
    };
    let stereo = heard::<f32>(2, rate)?;
    let (left, right): (Vec<f32>, Vec<f32>) = stereo
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[left, right]| (left, right))
        .unzip();
    // Each side of the reference turns over as often as its square wave
    // does at the device's rate; a mix made at another rate turns over more
    // or less often.
    let expect = |turn: u32| SECONDS * f64::from(CLIP_RATE) / f64::from(turn);
    for (side, samples, turn) in [("left", &left, LEFT_TURN), ("right", &right, RIGHT_TURN)] {
        let turns = turns(samples) as f64;
        if (turns - expect(turn)).abs() > 3.0 {
            return Err(format!(
                "the {side} side turns over {turns} times in {SECONDS} s, not {}",
                expect(turn)
            ));
        }
    }
    // The steps of the device's sample type, as floats.
    let step = match format {
        SampleFormat::I16 => 2.0 / 32_768.0,
        SampleFormat::I24 => 2.0 / 8_388_608.0,
        _ => 1e-6,
    };
    let frames = left.len();
    let got = device.len() / usize::from(channels);
    if got != frames {
        return Err(format!("{got} frames, not {frames}"));
    }
    for (at, frame) in device.chunks_exact(usize::from(channels)).enumerate() {
        let wanted = |channel: usize| match (channels, channel) {
            (1, _) => (left[at] + right[at]) / 2.0,
            (_, 0) => left[at],
            (_, 1) => right[at],
            _ => 0.0,
        };
        for (channel, &sample) in frame.iter().enumerate() {
            if (sample - wanted(channel)).abs() > step {
                return Err(format!(
                    "frame {at}, channel {channel} is {sample}, not {}",
                    wanted(channel)
                ));
            }
        }
    }
    Ok(format!("{frames} frames in the right channels"))
}

/// `SECONDS` of the test signal as a device with `channels` channels at
/// `rate` gets it, in samples of type `T`, read back as floats.
fn heard<T>(channels: u16, rate: u32) -> Result<Vec<f32>, String>
where
    T: SizedSample + FromSample<f32>,
    f32: FromSample<T>,
{
    let mut mixer = Mixer::new(Output::Capture)?;
    mixer.advance(0.0);
    mixer.play_now(signal()?);
    let frames = (f64::from(rate) * SECONDS) as usize;
    let samples: Vec<T> = mixer.device_frames(rate, channels, frames);
    Ok(samples.into_iter().map(FromSample::from_sample_).collect())
}

/// How many times `samples` changes sign.
fn turns(samples: &[f32]) -> usize {
    samples
        .iter()
        .filter(|sample| sample.abs() > 0.01)
        .collect::<Vec<_>>()
        .windows(2)
        .filter(|pair| pair[0].signum() != pair[1].signum())
        .count()
}

/// A second of the test signal: a stereo 16-bit WAV, heard alike in both
/// ears wherever the listener is.
fn signal() -> Result<Sound, String> {
    let square = |at: u32, turn: u32| -> i16 {
        if (at / turn).is_multiple_of(2) {
            20_000
        } else {
            -20_000
        }
    };
    let samples: Vec<u8> = (0..CLIP_RATE)
        .flat_map(|at| {
            let left = square(at, LEFT_TURN).to_le_bytes();
            let right = square(at, RIGHT_TURN).to_le_bytes();
            [left, right].concat()
        })
        .collect();
    let size = u32::try_from(samples.len()).map_err(|error| error.to_string())?;
    let wav = [
        b"RIFF".as_slice(),
        &(36 + size).to_le_bytes(),
        b"WAVEfmt ",
        &16u32.to_le_bytes(),
        // PCM, two channels.
        &1u16.to_le_bytes(),
        &2u16.to_le_bytes(),
        &CLIP_RATE.to_le_bytes(),
        &(CLIP_RATE * 4).to_le_bytes(),
        &4u16.to_le_bytes(),
        &16u16.to_le_bytes(),
        b"data",
        &size.to_le_bytes(),
        &samples,
    ]
    .concat();
    Ok(Sound {
        clip: Clip::decode(&wav)?,
        emitter: Emitter {
            at: Vec3::ZERO,
            entity: None,
            falloff: Falloff::Unplaced,
        },
        channel: Channel::Auto,
        follows: false,
        gain: 1.0,
        rate: 1.0,
        wall: 0.0,
        heard_at: None,
        core: Vec3::ZERO,
        hull: HullWay::Direct,
    })
}

/// Checks normalized inverse-distance `Falloff::Range` attenuation at
/// `[50, 100, 200, 300, 400, 500, 700]` units (`near = 100`, `far = 500`).
pub fn range_falloff_probes() -> Vec<(&'static str, Result<String, String>)> {
    use crate::Listener;
    use crate::spatial::{EAR_SHARE, gains};

    let listener = Listener {
        origin: Vec3::ZERO,
        right: Vec3::Y,
        ..Listener::default()
    };
    let at_distance = |d: f32| {
        let emitter = Emitter {
            at: Vec3::new(d, 0.0, 0.0),
            entity: None,
            falloff: Falloff::Range {
                near: 100.0,
                far: 500.0,
                placed: true,
            },
        };
        gains(&listener, &emitter).0 / EAR_SHARE
    };
    let vals = [50.0, 100.0, 200.0, 300.0, 400.0, 500.0, 700.0].map(at_distance);
    let expected = [1.0, 1.0, 0.375, 1.0 / 6.0, 0.0625, 0.0, 0.0];
    let ok = vals
        .iter()
        .zip(expected)
        .all(|(got, want)| (*got - want).abs() < 1e-6);
    vec![(
        "range_falloff_inverse_distance",
        if ok {
            Ok(format!("gains={vals:?}"))
        } else {
            Err(format!("got {vals:?}, expected {expected:?}"))
        },
    )]
}

/// How long a probe waits for the mix to reach what it expects.
const WAIT: Duration = Duration::from_secs(3);
/// How much of a stream the probes listen to before they judge it.
const LISTEN: Duration = Duration::from_millis(500);
/// The left side of the test signal turns over this many times a second,
/// at any device rate, when the mix is made at the device's rate.
const LEFT_TURNS: f64 = CLIP_RATE as f64 / LEFT_TURN as f64;

/// The supervisor's timing in the probes: short waits, so that each probe
/// takes a fraction of a second. A stream is opened again after 2 s without
/// sound, longer than any probe waits, except where a probe shortens it.
const QUICK: Timing = Timing {
    settle: Duration::from_millis(20),
    check: Duration::from_millis(10),
    stalled: Duration::from_secs(2),
    retry_first: Duration::from_millis(10),
    retry_most: Duration::from_millis(50),
    return_wait: Duration::from_secs(1),
};

/// A probe's name, and the probe.
type Probe = (&'static str, fn() -> Result<String, String>);

/// The probes of the stream that keeps the mix on the default device: a
/// made-up sound system whose default device the probes change, take away,
/// and make refuse, fail or stall, while the mix plays the test signal in a
/// loop.
pub fn device_switches() -> Vec<(String, Result<String, String>)> {
    let probes: [Probe; 18] = [
        ("the mix plays on the default device", plays),
        (
            "the mix moves to a new default device that the stream reports",
            moves_on_report,
        ),
        (
            "the mix moves to a new default device that the stream misses",
            moves_unreported,
        ),
        (
            "a stream that plays on through a reported change to a device that takes it is kept",
            kept_on_report,
        ),
        (
            "a stream that plays on through an unreported change to a device that takes it is kept",
            kept_unreported,
        ),
        (
            "a stream that plays on is kept while the new default device cannot be read",
            kept_while_unreadable,
        ),
        (
            "a stream that plays on is kept while the new default device is offered only by name",
            kept_while_named,
        ),
        (
            "a stream on a named device is opened again on the new default device",
            named_reopened,
        ),
        (
            "a device that refuses a stream written ahead gets its own buffer in the same type",
            own_buffer,
        ),
        ("a busy device opens once it is let go", busy_at_first),
        (
            "refused opens are tried again until one opens",
            refused_then_open,
        ),
        (
            "the mix starts with no device and plays once one appears",
            no_device_at_first,
        ),
        (
            "the mix waits while the device is gone and plays when it is back",
            gone_and_back,
        ),
        (
            "several reports in a row from a stream that stopped open one new stream",
            burst,
        ),
        ("a late report from a closed stream is let go", late_report),
        (
            "a stream that stops asking for sound is opened again",
            stalled,
        ),
        (
            "errors that leave the stream playing open no new stream",
            harmless,
        ),
        (
            "dropping the mixer closes its stream and ends its thread",
            dropped,
        ),
    ];
    probes
        .into_iter()
        .map(|(name, probe)| (name.to_string(), probe()))
        .collect()
}

/// A made-up sound system with one default device, shared by the probe
/// and the mixer's thread.
#[derive(Clone)]
struct Fake(Arc<Mutex<System>>);

#[derive(Default)]
struct System {
    /// The default device, `None` when there is none.
    device: Option<FakeDevice>,
    /// Whether a stream follows a new default device by itself, so that
    /// the system does not say which device is the default (macOS, Linux).
    follows: bool,
    /// How many opens are refused before one is let through, and whether
    /// as a busy device.
    refuse: u32,
    busy: bool,
    /// How many more times the default device cannot be read, as Windows
    /// sometimes cannot for a moment after a change.
    unreadable: u32,
    /// Whether streams open on a named device, which the system does not
    /// move to a new default device (Linux, and Windows' fallback).
    named: bool,
    /// Every stream opened, oldest first.
    streams: Vec<Arc<FakeStream>>,
}

#[derive(Clone)]
struct FakeDevice {
    name: &'static str,
    rate: u32,
    channels: u16,
    /// Whether it takes a stream written ahead (a fixed buffer).
    ahead: bool,
    /// Whether it says that it is worn on the ears.
    headphones: bool,
}

impl FakeDevice {
    fn new(name: &'static str, rate: u32, channels: u16) -> FakeDevice {
        FakeDevice {
            name,
            rate,
            channels,
            ahead: true,
            headphones: false,
        }
    }
}

/// One opened stream: what it was opened with, and what it played.
struct FakeStream {
    device: &'static str,
    rate: u32,
    channels: u16,
    format: SampleFormat,
    buffer: BufferSize,
    /// The first channel of each frame played.
    played: Mutex<Vec<f32>>,
    reports: Reports,
    stalled: AtomicBool,
    closed: AtomicBool,
}

impl FakeStream {
    fn fail(&self, meaning: Meaning) {
        self.reports.failed(meaning, "a made-up error".into());
    }

    fn played(&self) -> Vec<f32> {
        self.played
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// How long it played, in seconds.
    fn seconds(&self) -> f64 {
        self.played().len() as f64 / f64::from(self.rate)
    }

    /// The share of what it played that was not silent.
    fn heard(&self) -> f64 {
        let played = self.played();
        let loud = played.iter().filter(|sample| sample.abs() > 0.01).count();
        loud as f64 / played.len().max(1) as f64
    }

    /// How many times a second the signal turned over in what it played,
    /// from the first sound to the last. The silence before the probe
    /// started the signal is left out.
    fn turns_per_second(&self) -> f64 {
        let played = self.played();
        let loud = |sample: &f32| sample.abs() > 0.01;
        let first = played.iter().position(loud).unwrap_or(0);
        let last = played.iter().rposition(loud).unwrap_or(0);
        let span = played.get(first..=last.max(first)).unwrap_or(&[]);
        let seconds = span.len() as f64 / f64::from(self.rate);
        turns(span) as f64 / seconds.max(f64::EPSILON)
    }

    fn describe(&self) -> String {
        let buffer = match self.buffer {
            BufferSize::Fixed(frames) => format!("{frames} frames"),
            BufferSize::Default => "its own buffer".to_string(),
        };
        format!(
            "{} {} {} Hz {} channels, {buffer}",
            self.device, self.format, self.rate, self.channels
        )
    }
}

/// An open stream's thread, closed when this is dropped, as a real
/// stream's is.
struct FakePlaying {
    stream: Arc<FakeStream>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for FakePlaying {
    fn drop(&mut self) {
        self.stream.closed.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Fake {
    fn lock(&self) -> MutexGuard<'_, System> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Host for Fake {
    /// The Windows choices for the default device, then its own stream in
    /// floats, as the real system offers them.
    fn openings(&mut self) -> (Vec<Opening>, Vec<String>) {
        let mut system = self.lock();
        if system.unreadable > 0 {
            system.unreadable -= 1;
            return (Vec::new(), vec!["the device cannot be read".into()]);
        }
        let Some(device) = &system.device else {
            return (Vec::new(), vec!["no default sound device".into()]);
        };
        // Windows offers the device by name while it cannot read its
        // default device.
        let refusals = if system.named {
            vec!["the default device cannot be read".into()]
        } else {
            Vec::new()
        };
        let own = SupportedStreamConfig::new(
            device.channels,
            device.rate,
            SupportedBufferSize::Unknown,
            SampleFormat::F32,
        );
        let mut configs: Vec<_> = device::windows(&own)
            .into_iter()
            .filter_map(|choice| Some((choice.config?, choice.format)))
            .collect();
        configs.push((own.config(), SampleFormat::F32));
        let openings = configs
            .into_iter()
            .map(|(config, format)| Opening {
                device: None,
                config,
                format,
                described: format!("device {} with {format}", device.name),
                follows: !system.named,
                headphones: device.headphones,
            })
            .collect();
        (openings, refusals)
    }

    fn open(
        &mut self,
        opening: &Opening,
        lease: Lease,
        reports: Reports,
    ) -> Result<Box<dyn Any>, Refused> {
        let mut system = self.lock();
        let Some(device) = system.device.clone() else {
            return Err(Refused::other("the device is gone"));
        };
        if system.refuse > 0 {
            system.refuse -= 1;
            return Err(Refused {
                busy: system.busy,
                message: "refused".into(),
            });
        }
        if matches!(opening.config.buffer_size, BufferSize::Fixed(_)) && !device.ahead {
            return Err(Refused::other("no stream written ahead"));
        }
        let stream = Arc::new(FakeStream {
            device: device.name,
            rate: opening.config.sample_rate,
            channels: opening.config.channels,
            format: opening.format,
            buffer: opening.config.buffer_size,
            played: Mutex::new(Vec::new()),
            reports,
            stalled: AtomicBool::new(false),
            closed: AtomicBool::new(false),
        });
        system.streams.push(stream.clone());
        let playing = stream.clone();
        let thread = std::thread::spawn(move || play(&playing, lease));
        Ok(Box::new(FakePlaying {
            stream,
            thread: Some(thread),
        }))
    }

    fn default_device(&mut self) -> Option<String> {
        let system = self.lock();
        let device = system.device.as_ref().filter(|_| !system.follows)?;
        Some(device.name.to_string())
    }

    fn has_device(&mut self) -> bool {
        self.lock().device.is_some()
    }
}

/// Asks `lease` for 5 ms of the mix every 5 ms, as a device does, until
/// the stream closes. A stalled stream asks for nothing.
fn play(stream: &FakeStream, mut lease: Lease) {
    let channels = usize::from(stream.channels);
    let frames = stream.rate as usize / 200;
    let mut floats = vec![0.0f32; frames * channels];
    let mut integers = vec![0i32; frames * channels];
    while !stream.closed.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
        if stream.stalled.load(Ordering::SeqCst) {
            continue;
        }
        if stream.format == SampleFormat::I32 {
            lease.fill(&mut integers, stream.channels);
            for (float, &integer) in floats.iter_mut().zip(&integers) {
                *float = f32::from_sample_(integer);
            }
        } else {
            lease.render(&mut floats, stream.channels);
        }
        stream
            .played
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(floats.iter().step_by(channels));
    }
}

/// A mixer on a made-up system, playing the test signal in a loop.
struct Rig {
    fake: Fake,
    mixer: Mixer,
    clip: Clip,
    begun: Instant,
}

impl Rig {
    fn new(system: System, timing: Timing) -> Result<Rig, String> {
        let fake = Fake(Arc::new(Mutex::new(system)));
        let mixer = Mixer::on_host(Box::new(fake.clone()), timing)?;
        Ok(Rig {
            fake,
            mixer,
            clip: signal()?.clip,
            begun: Instant::now(),
        })
    }

    /// A rig on one 2-channel 48 kHz device named A.
    fn on_a(follows: bool) -> Result<Rig, String> {
        Rig::new(
            System {
                device: Some(FakeDevice::new("A", 48_000, 2)),
                follows,
                ..System::default()
            },
            QUICK,
        )
    }

    fn tick(&mut self) {
        self.mixer.hold(
            "signal",
            &self.clip,
            Holder {
                id: 0,
                at: Vec3::ZERO,
                falloff: Falloff::Unplaced,
                gain: 1.0,
                rate: 1.0,
                wall: 0.0,
                heard_at: None,
                hull: HullWay::Direct,
            },
        );
        self.mixer
            .advance(self.begun.elapsed().as_secs_f64() * 1000.0);
    }

    /// Plays the signal until `done` holds, for at most `WAIT`.
    fn until(&mut self, what: &str, done: impl Fn(&System) -> bool) -> Result<(), String> {
        let deadline = Instant::now() + WAIT;
        loop {
            self.tick();
            if done(&self.fake.lock()) {
                return Ok(());
            }
            if Instant::now() > deadline {
                return Err(format!(
                    "{what} did not happen in {WAIT:?}: {}",
                    self.state()
                ));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Plays the signal for `time`.
    fn play_for(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Makes `stream` stop asking for sound, as a stream whose device
    /// failed does, and plays on until it has stopped.
    fn stop_asking(&mut self, stream: &FakeStream) {
        stream.stalled.store(true, Ordering::SeqCst);
        self.play_for(Duration::from_millis(30));
    }

    /// Plays on until the mixer's device says `what`, and gives back what
    /// it says then.
    fn until_said(&mut self, what: &str) -> Result<String, String> {
        let deadline = Instant::now() + WAIT;
        loop {
            self.tick();
            let said = self.mixer.device().unwrap_or_else(String::new);
            if said.contains(what) {
                return Ok(said);
            }
            if Instant::now() > deadline {
                return Err(format!("the mixer never said {what:?}: {}", self.state()));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Plays until the stream numbered `count` (from 1) has played for
    /// `LISTEN`, and gives it back.
    fn listen_to(&mut self, count: usize) -> Result<Arc<FakeStream>, String> {
        let listen = LISTEN.as_secs_f64();
        self.until(&format!("stream {count} playing"), |system| {
            system
                .streams
                .get(count - 1)
                .is_some_and(|stream| stream.seconds() >= listen)
        })?;
        Ok(self.streams()[count - 1].clone())
    }

    fn streams(&self) -> Vec<Arc<FakeStream>> {
        self.fake.lock().streams.clone()
    }

    /// The streams opened and the mixer's device, for a failure.
    fn state(&self) -> String {
        let streams: Vec<String> = self.streams().iter().map(|s| s.describe()).collect();
        format!(
            "streams [{}], device {:?}",
            streams.join("; "),
            self.mixer.device()
        )
    }

    /// Fails unless exactly `count` streams opened.
    fn opened(&self, count: usize) -> Result<(), String> {
        let opened = self.streams().len();
        if opened == count {
            Ok(())
        } else {
            Err(format!(
                "{opened} streams opened, not {count}: {}",
                self.state()
            ))
        }
    }
}

/// Fails unless `stream` played the signal for most of its time.
fn played_signal(stream: &FakeStream) -> Result<(), String> {
    let heard = stream.heard();
    if heard > 0.8 {
        Ok(())
    } else {
        Err(format!(
            "{} played the signal {:.0}% of the time",
            stream.describe(),
            heard * 100.0
        ))
    }
}

/// How many times a second the signal's left side turned over in what
/// `stream` played. Fails unless that is within 4% of `LEFT_TURNS`. A mix
/// made at another rate than the stream's turns over as much more or less
/// often as the rates differ: 8.8% between 48 kHz and 44.1 kHz.
fn in_tune(stream: &FakeStream) -> Result<f64, String> {
    let turns = stream.turns_per_second();
    if (turns / LEFT_TURNS - 1.0).abs() > 0.04 {
        return Err(format!(
            "on {}, the signal turns over {turns:.1} times a second, not {LEFT_TURNS:.1}",
            stream.describe()
        ));
    }
    Ok(turns)
}

fn plays() -> Result<String, String> {
    let mut rig = Rig::on_a(true)?;
    let stream = rig.listen_to(1)?;
    played_signal(&stream)?;
    let device = rig.mixer.device().unwrap_or_else(String::new);
    if !device.contains("device A") {
        return Err(format!("the mixer says it plays on {device:?}"));
    }
    Ok(format!("{} plays the signal", stream.describe()))
}

/// A to B, where B has another rate, channel count and sample type: the
/// mix carries on at B's rate, the same pitch, and the mixer says so.
fn moves_on_report() -> Result<String, String> {
    let mut rig = Rig::on_a(true)?;
    let first = rig.listen_to(1)?;
    rig.fake.lock().device = Some(FakeDevice::new("B", 44_100, 8));
    first.fail(Meaning::Changed);
    let second = rig.listen_to(2)?;
    rig.opened(2)?;
    played_signal(&second)?;
    if (second.device, second.format, second.rate, second.channels)
        != ("B", SampleFormat::I32, 44_100, 8)
    {
        return Err(format!("the new stream is {}", second.describe()));
    }
    let (before, after) = (in_tune(&first)?, in_tune(&second)?);
    let changed = rig.mixer.device_changed().unwrap_or_else(String::new);
    if !changed.contains("device B") || !changed.contains("a made-up error") {
        return Err(format!("the mixer reports the change as {changed:?}"));
    }
    Ok(format!(
        "{} after {}, the signal turning over {before:.1} and {after:.1} times a second",
        second.describe(),
        first.describe()
    ))
}

/// A to B with no report, where B has another rate and channel count: the
/// supervisor sees the default device change.
fn moves_unreported() -> Result<String, String> {
    let mut rig = Rig::on_a(false)?;
    rig.listen_to(1)?;
    rig.fake.lock().device = Some(FakeDevice::new("B", 44_100, 8));
    let second = rig.listen_to(2)?;
    rig.opened(2)?;
    played_signal(&second)?;
    if second.device != "B" {
        return Err(format!("the new stream is {}", second.describe()));
    }
    Ok(format!(
        "{} after the default device changed",
        second.describe()
    ))
}

/// A to B with the same rate, channel count and sample type, on a stream
/// opened on A by name, as Windows' fallback opens it. The system leaves
/// such a stream on A, so the supervisor closes it and opens one on B.
fn named_reopened() -> Result<String, String> {
    let mut rig = Rig::new(
        System {
            device: Some(FakeDevice::new("A", 48_000, 2)),
            named: true,
            ..System::default()
        },
        QUICK,
    )?;
    let first = rig.listen_to(1)?;
    rig.fake.lock().device = Some(FakeDevice::new("B", 48_000, 2));
    let second = rig.listen_to(2)?;
    rig.opened(2)?;
    played_signal(&second)?;
    if second.device != "B" || !first.closed.load(Ordering::SeqCst) {
        return Err(format!(
            "{} after {}, the first closed: {}",
            second.describe(),
            first.describe(),
            first.closed.load(Ordering::SeqCst)
        ));
    }
    Ok(format!("{} after {}", second.describe(), first.describe()))
}

/// A to B with the same rate, channel count and sample type, while the
/// stream plays on, as Windows moves it: the stream is kept, and the
/// mixer names B. With `follows`, the stream reports the change, and
/// without, the supervisor sees the default device change.
fn kept(follows: bool) -> Result<String, String> {
    let mut rig = Rig::on_a(follows)?;
    let first = rig.listen_to(1)?;
    rig.fake.lock().device = Some(FakeDevice::new("B", 48_000, 2));
    if follows {
        first.fail(Meaning::Changed);
    }
    let before = first.seconds();
    let said = rig.until_said("device B")?;
    rig.play_for(Duration::from_millis(300));
    rig.opened(1)?;
    let after = first.seconds();
    if after < before + 0.2 {
        return Err(format!(
            "the stream played {before:.2} s, then {after:.2} s"
        ));
    }
    Ok(format!(
        "one stream playing on, and the mixer says {said:?}"
    ))
}

fn kept_on_report() -> Result<String, String> {
    kept(true)
}

fn kept_unreported() -> Result<String, String> {
    kept(false)
}

/// A to B (another rate and channel count) while B cannot be read for four
/// checks: the stream plays on meanwhile, then moves to B.
fn kept_while_unreadable() -> Result<String, String> {
    let mut rig = Rig::on_a(true)?;
    let first = rig.listen_to(1)?;
    {
        let mut system = rig.fake.lock();
        system.device = Some(FakeDevice::new("B", 44_100, 8));
        system.unreadable = 4;
    }
    first.fail(Meaning::Changed);
    let before = first.seconds();
    let said = rig.until_said("plays on")?;
    let second = rig.listen_to(2)?;
    rig.opened(2)?;
    played_signal(&second)?;
    if (second.device, second.format, second.rate, second.channels)
        != ("B", SampleFormat::I32, 44_100, 8)
    {
        return Err(format!("the new stream is {}", second.describe()));
    }
    let after = first.seconds();
    if after < before + 0.05 {
        return Err(format!(
            "the first stream played {before:.2} s, then {after:.2} s"
        ));
    }
    Ok(format!(
        "the mixer said {said:?}, then {} played",
        second.describe()
    ))
}

/// A to B with the same rate, channel count and sample type, while the
/// system offers B only by name, as Windows does while it cannot read its
/// default device. The stream plays on, and once B can be read as the
/// default device, the mixer names it.
fn kept_while_named() -> Result<String, String> {
    let mut rig = Rig::on_a(true)?;
    let first = rig.listen_to(1)?;
    {
        let mut system = rig.fake.lock();
        system.device = Some(FakeDevice::new("B", 48_000, 2));
        system.named = true;
    }
    first.fail(Meaning::Changed);
    let waiting = rig.until_said("plays on")?;
    rig.fake.lock().named = false;
    let said = rig.until_said("device B")?;
    rig.opened(1)?;
    if !said.contains("played on through") {
        return Err(format!("the mixer said {waiting:?}, then {said:?}"));
    }
    Ok(format!(
        "one stream playing on, and the mixer said {waiting:?}, then {said:?}"
    ))
}

fn own_buffer() -> Result<String, String> {
    let mut rig = Rig::new(
        System {
            device: Some(FakeDevice {
                ahead: false,
                ..FakeDevice::new("A", 48_000, 8)
            }),
            follows: true,
            ..System::default()
        },
        QUICK,
    )?;
    let stream = rig.listen_to(1)?;
    played_signal(&stream)?;
    if stream.format != SampleFormat::I32 || stream.buffer != BufferSize::Default {
        return Err(format!("the stream is {}", stream.describe()));
    }
    Ok(stream.describe())
}

/// The first open meets a busy device three times: the mixer still opens
/// on it before `Mixer::new` returns.
fn busy_at_first() -> Result<String, String> {
    let mut rig = Rig::new(
        System {
            device: Some(FakeDevice::new("A", 48_000, 2)),
            follows: true,
            refuse: 3,
            busy: true,
            ..System::default()
        },
        QUICK,
    )?;
    let device = rig.mixer.device().unwrap_or_else(String::new);
    if !device.contains("device A") {
        return Err(format!("the mixer opened on {device:?}"));
    }
    let stream = rig.listen_to(1)?;
    played_signal(&stream)?;
    rig.opened(1)?;
    Ok(format!("{} after three busy refusals", stream.describe()))
}

fn refused_then_open() -> Result<String, String> {
    let mut rig = Rig::new(
        System {
            device: Some(FakeDevice::new("A", 48_000, 2)),
            follows: true,
            refuse: 8,
            ..System::default()
        },
        QUICK,
    )?;
    let first = rig.mixer.device().unwrap_or_else(String::new);
    if !first.starts_with("no sound") {
        return Err(format!("the mixer first says {first:?}"));
    }
    let stream = rig.listen_to(1)?;
    played_signal(&stream)?;
    let changed = rig.mixer.device_changed().unwrap_or_else(String::new);
    if !changed.contains("device A") {
        return Err(format!("the mixer reports the change as {changed:?}"));
    }
    Ok(format!("{} after eight refusals", stream.describe()))
}

/// No device at first: the mix starts at its first rate and moves to the
/// device's 44.1 kHz when it appears.
fn no_device_at_first() -> Result<String, String> {
    let mut rig = Rig::new(
        System {
            follows: true,
            ..System::default()
        },
        QUICK,
    )?;
    let first = rig.mixer.device().unwrap_or_else(String::new);
    if !first.starts_with("no sound") {
        return Err(format!("the mixer first says {first:?}"));
    }
    rig.play_for(Duration::from_millis(100));
    rig.fake.lock().device = Some(FakeDevice::new("A", 44_100, 2));
    let stream = rig.listen_to(1)?;
    played_signal(&stream)?;
    let turns = in_tune(&stream)?;
    Ok(format!(
        "{} once it appeared, the signal turning over {turns:.1} times a second",
        stream.describe()
    ))
}

fn gone_and_back() -> Result<String, String> {
    let mut rig = Rig::on_a(true)?;
    let first = rig.listen_to(1)?;
    rig.fake.lock().device = None;
    first.fail(Meaning::Gone);
    let silent = rig.until_said("no sound")?;
    rig.play_for(Duration::from_millis(200));
    rig.fake.lock().device = Some(FakeDevice::new("A", 48_000, 2));
    let second = rig.listen_to(2)?;
    rig.opened(2)?;
    played_signal(&second)?;
    Ok(format!("{silent:?}, then {}", second.describe()))
}

fn burst() -> Result<String, String> {
    let mut rig = Rig::on_a(true)?;
    let first = rig.listen_to(1)?;
    rig.stop_asking(&first);
    for _ in 0..5 {
        first.fail(Meaning::Changed);
    }
    rig.listen_to(2)?;
    rig.play_for(Duration::from_millis(300));
    rig.opened(2)?;
    Ok("five reports opened one new stream".into())
}

fn late_report() -> Result<String, String> {
    let mut rig = Rig::on_a(true)?;
    let first = rig.listen_to(1)?;
    rig.stop_asking(&first);
    first.fail(Meaning::Changed);
    rig.listen_to(2)?;
    first.fail(Meaning::Changed);
    rig.play_for(Duration::from_millis(300));
    rig.opened(2)?;
    Ok("the closed stream's report changed nothing".into())
}

fn stalled() -> Result<String, String> {
    let timing = Timing {
        stalled: Duration::from_millis(200),
        ..QUICK
    };
    let mut rig = Rig::new(
        System {
            device: Some(FakeDevice::new("A", 48_000, 2)),
            follows: true,
            ..System::default()
        },
        timing,
    )?;
    let first = rig.listen_to(1)?;
    first.stalled.store(true, Ordering::SeqCst);
    let second = rig.listen_to(2)?;
    played_signal(&second)?;
    Ok(format!(
        "{} after the first stream stalled",
        second.describe()
    ))
}

fn harmless() -> Result<String, String> {
    let mut rig = Rig::on_a(true)?;
    let first = rig.listen_to(1)?;
    let before = first.seconds();
    for _ in 0..3 {
        first.fail(Meaning::Harmless);
    }
    rig.play_for(Duration::from_millis(300));
    rig.opened(1)?;
    let after = first.seconds();
    if after < before + 0.1 {
        return Err(format!(
            "the stream played {before:.2} s, then {after:.2} s"
        ));
    }
    Ok("three harmless errors, one stream playing on".into())
}

/// The mixer dropped while a stream plays and while none can open: each
/// time the stream closes and the thread lets the made-up system go.
fn dropped() -> Result<String, String> {
    let ended = |fake: &Fake| {
        let deadline = Instant::now() + WAIT;
        while Arc::strong_count(&fake.0) > 1 {
            if Instant::now() > deadline {
                return Err("the mixer's thread did not end".to_string());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    };
    let mut rig = Rig::on_a(true)?;
    let stream = rig.listen_to(1)?;
    let Rig { fake, mixer, .. } = rig;
    drop(mixer);
    ended(&fake)?;
    if !stream.closed.load(Ordering::SeqCst) {
        return Err("the stream stayed open".into());
    }
    let idle = Rig::new(System::default(), QUICK)?;
    let Rig { fake, mixer, .. } = idle;
    drop(mixer);
    ended(&fake)?;
    Ok("both threads ended".into())
}

/// The mix on devices of which some say that they are headphones, and what
/// `Mixer::on_headphones` says of each. The stream plays on through the change
/// to a device like the last, and is opened again for another.
pub fn worn_device() -> Result<String, String> {
    let mut rig = Rig::on_a(false)?;
    rig.listen_to(1)?;
    let mut said = vec![rig.mixer.on_headphones()];
    for (name, rate, headphones) in [
        ("B", 48_000, true),
        ("C", 44_100, false),
        ("D", 48_000, true),
        ("E", 48_000, false),
    ] {
        rig.fake.lock().device = Some(FakeDevice {
            headphones,
            ..FakeDevice::new(name, rate, 2)
        });
        rig.until_said(&format!("device {name}"))?;
        said.push(rig.mixer.on_headphones());
    }
    let streams = rig.streams().len();
    if said == [false, true, false, true, false] && streams == 3 {
        Ok("only while the device says so".to_string())
    } else {
        Err(format!("{said:?} with {streams} streams"))
    }
}
