//! The stream kjk opens on the sound device, and the thread that keeps it
//! playing.
//!
//! kjk writes the device's stream itself, in the sample type the stream was
//! opened with: 32-bit floats, or 16-, 24- or 32-bit integers. kira's own
//! stream always writes 32-bit floats. Razer's 7.1 device, which THX Spatial
//! Audio presents, garbles a float stream and plays a 32-bit integer stream
//! cleanly (cpal issue 892, kjk issue 402).
//!
//! kira's renderer lays the stereo mix out for the device. A device with one
//! channel gets the average of the two sides. A device with two or more
//! channels gets the left side in its first channel (front left) and the
//! right side in its second (front right), and silence in the others
//! (centre, the low frequency channel and the surrounds). The mix is made
//! at the device's own sample rate.
//!
//! A thread of its own (`Supervisor`) opens the stream and keeps it playing.
//! It checks the stream when one of these happens:
//!
//! - The stream reports that it must be opened again (`Meaning::Changed`).
//!   Windows reports this when the player picks another default device or
//!   plugs in headphones that become the default.
//! - The stream reports that its device or the sound system is gone
//!   (`Meaning::Gone`). Every system reports this when the device is
//!   unplugged, and Windows when no device is left.
//! - On Windows, the default device is no longer the one the stream was
//!   opened on. This catches a change that the stream did not report.
//!
//! The check comes `Timing::settle` later, so that several reports in a
//! row lead to one check. A stream whose device is gone, or that asked for
//! no sound since the change, is closed, and a new one opens on the default
//! device. So is a stream on a named device (`Opening::follows`), such as
//! every Linux stream. A stream on the default device that still plays is
//! kept, unless the default device now takes another rate, channel count or
//! sample type. Windows and macOS move such a stream to a new default
//! device by themselves, so the sound goes on with no gap. While the
//! default device cannot be read, a stream that still plays is kept, and
//! the check is made again later.
//!
//! Windows can refuse to read its default device for several seconds after
//! a change, while the same endpoint, found by its id, still opens. The
//! choices then fall back to that endpoint (`device::choices`).
//!
//! The supervisor also closes a stream that asks for no sound for
//! `Timing::stalled`. A stream whose thread ended, or whose device keeps
//! failing, stops asking.
//!
//! While no stream opens, the thread tries again, at first every
//! `Timing::retry_first` and at most every `Timing::retry_most`. The mix
//! keeps its sounds through all of this, because the renderer moves from
//! each closed stream to the next one (`Lease`).

use std::any::Any;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kira::backend::Renderer;
use kira::backend::cpal::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use kira::backend::cpal::cpal::{
    self, ErrorKind, FromSample, I24, SampleFormat, SizedSample, StreamConfig,
};

use crate::device;

/// How much mix the stream can be asked for at once before its buffer
/// grows, in seconds. A device asks for a few tens of milliseconds at a
/// time, so the buffer never grows while the game plays.
const MOST_ASKED: f64 = 0.5;

/// How many times a busy device is asked again, and how long apart: the mix
/// before this one lets its device go within half a second.
const BUSY_TRIES: u32 = 10;
const BUSY_WAIT: Duration = Duration::from_millis(100);

/// How many of the streams' reports can wait for the supervisor at once.
/// Reports past this are dropped, and the stream is still checked.
const REPORTS: usize = 64;

/// How long the supervisor waits before and between its checks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// How long after a change the stream is checked, and how long after a
    /// stalled stream closes the next one opens. Several reports in a row
    /// then lead to one check.
    pub settle: Duration,
    /// How often a playing stream is checked.
    pub check: Duration,
    /// How long a stream may ask for no sound before it is opened again.
    pub stalled: Duration,
    /// The first and the longest wait between tries while no stream opens.
    pub retry_first: Duration,
    pub retry_most: Duration,
    /// How long a closed stream has to hand the renderer back.
    pub return_wait: Duration,
}

impl Timing {
    /// The game's timing.
    pub(crate) const DEVICE: Timing = Timing {
        settle: Duration::from_millis(200),
        check: Duration::from_millis(500),
        stalled: Duration::from_secs(3),
        retry_first: Duration::from_millis(250),
        retry_most: Duration::from_secs(2),
        return_wait: Duration::from_secs(2),
    };
}

/// One stream to try: the device (the system's default when `None`), the
/// stream's rate, channels and buffer, the sample type, and both described
/// for the log. `follows` says whether the system moves the stream to a new
/// default device by itself, as Windows and macOS do for a stream on the
/// default device. A stream on a named device stays there. `headphones` says
/// whether the device says that it is worn on the ears.
pub(crate) struct Opening {
    pub device: Option<cpal::Device>,
    pub config: StreamConfig,
    pub format: SampleFormat,
    pub described: String,
    pub follows: bool,
    pub headphones: bool,
}

/// Why a stream did not open, and whether another program (or the mix
/// before this one, still letting go) holds the device.
pub(crate) struct Refused {
    pub busy: bool,
    pub message: String,
}

impl Refused {
    /// A refusal from anything but a busy device.
    pub(crate) fn other(message: impl Into<String>) -> Refused {
        Refused {
            busy: false,
            message: message.into(),
        }
    }
}

impl From<cpal::Error> for Refused {
    fn from(error: cpal::Error) -> Refused {
        Refused {
            busy: error.kind() == ErrorKind::DeviceBusy,
            message: error.to_string(),
        }
    }
}

/// The sound system the supervisor opens streams on: the real one
/// (`Devices`), or a made-up one in the probes.
pub(crate) trait Host: Send + 'static {
    /// The streams to try, best first, as the devices are now, and why the
    /// ones left out cannot open.
    fn openings(&mut self) -> (Vec<Opening>, Vec<String>);
    /// Starts a stream for `opening` that plays `lease`'s mix and sends its
    /// errors to `reports`. The stream plays until the value returned is
    /// dropped. It lets `lease` go when it closes or fails to open.
    fn open(
        &mut self,
        opening: &Opening,
        lease: Lease,
        reports: Reports,
    ) -> Result<Box<dyn Any>, Refused>;
    /// The default device now, on a system where a stream can miss a change
    /// of the default device (Windows). `None` elsewhere.
    fn default_device(&mut self) -> Option<String>;
    /// Whether the system has a default device at all now.
    fn has_device(&mut self) -> bool;
}

/// The renderer, lent to one stream. It goes back to the supervisor when
/// the stream lets it go, whether the stream closed or never opened.
pub(crate) struct Lease {
    renderer: Option<Box<Renderer>>,
    back: SyncSender<Box<Renderer>>,
    frames: Arc<AtomicU64>,
    /// The float mix, before it is converted to the device's sample type.
    mixed: Vec<f32>,
}

impl Lease {
    /// Room in the float mix for what a stream of `channels` channels at
    /// `rate` asks for at once, so that filling it never allocates.
    fn reserve(&mut self, rate: u32, channels: u16) {
        let room = f64::from(rate) * MOST_ASKED * f64::from(channels);
        self.mixed.reserve(room as usize);
    }

    /// Fills `out` with the mix's next frames, `channels` samples to a
    /// frame, as floats.
    pub(crate) fn render(&mut self, out: &mut [f32], channels: u16) {
        if let Some(renderer) = &mut self.renderer {
            renderer.on_start_processing();
            renderer.process(out, channels);
            self.count(out.len(), channels);
        }
    }

    /// Fills `out` with the mix's next frames, `channels` samples to a
    /// frame, each sample converted to the device's type.
    pub(crate) fn fill<T>(&mut self, out: &mut [T], channels: u16)
    where
        T: SizedSample + FromSample<f32>,
    {
        if let Some(renderer) = &mut self.renderer {
            fill(renderer, &mut self.mixed, out, channels);
            self.count(out.len(), channels);
        }
    }

    fn count(&self, samples: usize, channels: u16) {
        let frames = samples / usize::from(channels.max(1));
        self.frames.fetch_add(frames as u64, Ordering::Relaxed);
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(renderer) = self.renderer.take() {
            let _ = self.back.try_send(renderer);
        }
    }
}

/// Fills `out` with the mix's next frames, `channels` samples to a frame,
/// each sample converted to the device's type. `mixed` is the float buffer
/// the renderer mixes into first.
pub(crate) fn fill<T>(renderer: &mut Renderer, mixed: &mut Vec<f32>, out: &mut [T], channels: u16)
where
    T: SizedSample + FromSample<f32>,
{
    mixed.clear();
    mixed.resize(out.len(), 0.0);
    renderer.on_start_processing();
    renderer.process(mixed, channels);
    for (sample, &value) in out.iter_mut().zip(mixed.iter()) {
        *sample = T::from_sample(value);
    }
}

/// What reaches the supervisor: a stream's error, or the word to stop.
enum Report {
    Failed {
        stream: u64,
        meaning: Meaning,
        message: String,
    },
    Stop,
}

/// What a stream's error means for the stream.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Meaning {
    /// The stream plays on: it ran dry for a moment, real-time priority
    /// was refused, or its route changed and it followed.
    Harmless,
    /// The default device or the stream's settings changed. The stream may
    /// still play, as it does on Windows, which moves it to the new default
    /// device. The supervisor checks it.
    Changed,
    /// The device or the sound system is gone. The supervisor closes the
    /// stream and opens a new one once a device takes it.
    Gone,
}

impl Meaning {
    fn of(kind: ErrorKind) -> Meaning {
        match kind {
            ErrorKind::StreamInvalidated => Meaning::Changed,
            ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable => Meaning::Gone,
            _ => Meaning::Harmless,
        }
    }
}

/// Where one stream sends its errors, marked with the stream's number so
/// that a late error from a closed stream is told apart.
pub(crate) struct Reports {
    stream: u64,
    to: SyncSender<Report>,
}

impl Reports {
    /// Reports an error that means `meaning` for the stream.
    pub(crate) fn failed(&self, meaning: Meaning, message: String) {
        let _ = self.to.try_send(Report::Failed {
            stream: self.stream,
            meaning,
            message,
        });
    }
}

/// What the stream's thread and the mixer both see.
pub(crate) struct Shared {
    /// The device the mix plays on and the stream kjk writes there, or why
    /// no stream is open, for the log.
    described: Mutex<String>,
    /// How many times `described` changed.
    changes: AtomicU64,
    /// Whether that device is worn on the ears (`Opening::headphones`).
    headphones: AtomicBool,
    stop: AtomicBool,
}

impl Shared {
    pub(crate) fn described(&self) -> String {
        self.described
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn changes(&self) -> u64 {
        self.changes.load(Ordering::SeqCst)
    }

    pub(crate) fn headphones(&self) -> bool {
        self.headphones.load(Ordering::SeqCst)
    }

    fn announce(&self, text: String) {
        let mut described = self
            .described
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if *described != text {
            *described = text;
            self.changes.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// The stream on the sound device and the thread that keeps it playing.
/// Dropping this tells the thread to close the stream and end, without
/// waiting for it.
pub(crate) struct DeviceStream {
    shared: Arc<Shared>,
    wake: SyncSender<Report>,
}

impl DeviceStream {
    /// Starts the thread that plays `renderer`'s mix (made at `rate`) on
    /// `host`'s default device. Returns once the first stream opened, or
    /// once every way to open one was refused.
    pub(crate) fn start(
        host: Box<dyn Host>,
        renderer: Renderer,
        rate: u32,
        timing: Timing,
    ) -> Result<DeviceStream, String> {
        let shared = Arc::new(Shared {
            described: Mutex::new("no sound device opened yet".into()),
            changes: AtomicU64::new(0),
            headphones: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        });
        let (to, reports) = mpsc::sync_channel(REPORTS);
        let (back, returned) = mpsc::sync_channel(1);
        let (first, tried) = mpsc::channel();
        let supervisor = Supervisor {
            host,
            timing,
            shared: shared.clone(),
            reports,
            to: to.clone(),
            back,
            returned,
            frames: Arc::new(AtomicU64::new(0)),
            rate,
            stream: 0,
        };
        std::thread::Builder::new()
            .name("sound device".into())
            .spawn(move || supervisor.run(Box::new(renderer), first))
            .map_err(|error| error.to_string())?;
        let _ = tried.recv();
        Ok(DeviceStream { shared, wake: to })
    }

    pub(crate) fn shared(&self) -> Arc<Shared> {
        self.shared.clone()
    }
}

impl Drop for DeviceStream {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        let _ = self.wake.try_send(Report::Stop);
    }
}

/// What the supervisor is doing.
enum State {
    /// No stream is open. The renderer waits here (`None` while a closed
    /// stream has yet to hand it back) until the next try at `next`.
    /// `wait` is how long the try after that waits, and `after` says why
    /// the last stream closed.
    Idle {
        renderer: Option<Box<Renderer>>,
        wait: Duration,
        next: Instant,
        after: Option<String>,
    },
    Playing(Playing),
}

/// The open stream.
struct Playing {
    stream: Box<dyn Any>,
    /// What it was opened with, its description for the log, and whether
    /// the system moves it to a new default device (`Opening::follows`).
    config: StreamConfig,
    format: SampleFormat,
    described: String,
    follows: bool,
    /// The default device when it opened or was last checked
    /// (`Host::default_device`).
    on: Option<String>,
    /// The frames played so far, and when that count last moved.
    frames: u64,
    moved: Instant,
    /// When the default device is next compared with `on`.
    next_look: Instant,
    /// How long to wait before the next try if this stream closes. It
    /// starts again at `Timing::retry_first` once the stream plays.
    wait: Duration,
    /// A change the stream is to be checked for.
    change: Option<Change>,
}

/// A change the open stream is to be checked for: why (`after`), when
/// (`at`), whether the stream's device is gone, the frames played when the
/// change came, and how long the check after this one waits if this one
/// cannot read the devices.
struct Change {
    after: String,
    at: Instant,
    gone: bool,
    frames: u64,
    wait: Duration,
}

/// A try that opened no stream: the renderer (`None` if a refused stream
/// kept it), and every refusal.
struct Unopened {
    renderer: Option<Box<Renderer>>,
    refusals: String,
}

struct Supervisor {
    host: Box<dyn Host>,
    timing: Timing,
    shared: Arc<Shared>,
    reports: Receiver<Report>,
    to: SyncSender<Report>,
    back: SyncSender<Box<Renderer>>,
    returned: Receiver<Box<Renderer>>,
    frames: Arc<AtomicU64>,
    /// The rate the renderer mixes at.
    rate: u32,
    /// The number of the last stream opened, counted from 1.
    stream: u64,
}

impl Supervisor {
    /// Opens the first stream, tells `first` it tried, then keeps a stream
    /// open until the `DeviceStream` is dropped.
    fn run(mut self, renderer: Box<Renderer>, first: mpsc::Sender<()>) {
        let wait = self.timing.retry_first;
        let mut state = self.idle(Some(renderer), wait, Instant::now(), None);
        let _ = first.send(());
        while !self.shared.stop.load(Ordering::SeqCst) {
            state = match state {
                State::Idle {
                    renderer,
                    wait,
                    next,
                    after,
                } => self.idle(renderer, wait, next, after),
                State::Playing(playing) => self.playing(playing),
            };
        }
    }

    /// Tries to open a stream once its time comes.
    fn idle(
        &mut self,
        renderer: Option<Box<Renderer>>,
        wait: Duration,
        next: Instant,
        after: Option<String>,
    ) -> State {
        let renderer = renderer.or_else(|| self.returned.try_recv().ok());
        let now = Instant::now();
        let renderer = match renderer {
            Some(renderer) if now >= next => renderer,
            renderer => {
                let until = if renderer.is_some() {
                    next
                } else {
                    now + self.timing.check
                };
                self.pause(until.saturating_duration_since(now));
                return State::Idle {
                    renderer,
                    wait,
                    next,
                    after,
                };
            }
        };
        let because = |what: &str| {
            after
                .as_ref()
                .map_or_else(String::new, |after| format!(" ({what} because: {after})"))
        };
        match self.open(renderer, wait) {
            Ok((playing, described)) => {
                let because = because("the stream was opened again");
                self.shared.announce(format!("{described}{because}"));
                State::Playing(playing)
            }
            Err(Unopened { renderer, refusals }) => {
                let because = because("the last stream closed");
                self.shared.announce(format!(
                    "no sound: {refusals}; kjk tries again until a device opens{because}"
                ));
                State::Idle {
                    renderer,
                    wait: (wait * 2).min(self.timing.retry_most),
                    next: Instant::now() + wait,
                    after,
                }
            }
        }
    }

    /// Waits for a report or for `time`. Reports while no stream is open
    /// come from closed streams and are let go.
    fn pause(&self, time: Duration) {
        let _ = self.reports.recv_timeout(time);
    }

    /// Waits for a report or the next check, notes a change, and checks the
    /// stream once the change's time comes.
    fn playing(&mut self, mut playing: Playing) -> State {
        let timeout = playing.change.as_ref().map_or(self.timing.check, |change| {
            let left = change.at.saturating_duration_since(Instant::now());
            left.min(self.timing.check)
        });
        let reported = match self.reports.recv_timeout(timeout) {
            Ok(Report::Failed {
                stream,
                meaning,
                message,
            }) if stream == self.stream && meaning != Meaning::Harmless => {
                Some((meaning == Meaning::Gone, message))
            }
            Ok(_) | Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => None,
        };
        let now = Instant::now();
        let frames = self.frames.load(Ordering::Relaxed);
        if frames != playing.frames {
            playing.frames = frames;
            playing.moved = now;
            playing.wait = self.timing.retry_first;
        } else if now - playing.moved >= self.timing.stalled {
            let after = format!(
                "the stream asked for no sound for {:.1} s",
                (now - playing.moved).as_secs_f64()
            );
            return self.close(playing, after, self.timing.settle);
        }
        if let Some(change) = &mut playing.change {
            // A report while a change waits joins it.
            if let Some((gone, _)) = reported {
                change.gone |= gone;
            }
        } else {
            let changed = reported.or_else(|| {
                let after = self.default_changed(&mut playing, now)?;
                Some((false, after))
            });
            playing.change = changed.map(|(gone, after)| Change {
                after,
                at: now + self.timing.settle,
                gone,
                frames,
                wait: self.timing.retry_first,
            });
        }
        match playing.change.take() {
            Some(change) if now >= change.at => self.check(playing, change),
            change => {
                playing.change = change;
                State::Playing(playing)
            }
        }
    }

    /// Whether the default device changed since the stream was opened or
    /// last checked, on a system that says which device is the default.
    fn default_changed(&mut self, playing: &mut Playing, now: Instant) -> Option<String> {
        if now < playing.next_look {
            return None;
        }
        playing.next_look = now + self.timing.check;
        (self.host.default_device() != playing.on).then(|| "the default device changed".into())
    }

    /// Acts on `change`. A stream whose device is gone, that asked for no
    /// sound since the change, or that the system does not move to a new
    /// default device, is closed. A stream that still plays is kept, unless
    /// the default device now takes another rate, channel count or sample
    /// type, or there is no default device. While the default device cannot
    /// be read, a stream that still plays is kept and checked again later.
    /// That includes the time Windows offers the default device only by
    /// name (`device::choices`), as such an opening describes another kind
    /// of stream than the one kept.
    fn check(&mut self, mut playing: Playing, change: Change) -> State {
        let stopped = self.frames.load(Ordering::Relaxed) == change.frames;
        if change.gone || stopped || !playing.follows {
            return self.close(playing, change.after, Duration::ZERO);
        }
        let (openings, refusals) = self.host.openings();
        let Some(best) = openings.iter().find(|opening| opening.follows) else {
            if !self.host.has_device() {
                return self.close(playing, change.after, Duration::ZERO);
            }
            let refusals = if refusals.is_empty() {
                "no sound device".to_string()
            } else {
                refusals.join("; ")
            };
            self.shared.announce(format!(
                "{} (this stream plays on, because kjk cannot read the default device yet: \
                 {refusals}. The stream reported: {})",
                playing.described, change.after
            ));
            let now = Instant::now();
            playing.change = Some(Change {
                at: now + change.wait,
                frames: self.frames.load(Ordering::Relaxed),
                wait: (change.wait * 2).min(self.timing.retry_most),
                ..change
            });
            return State::Playing(playing);
        };
        let same = best.config.sample_rate == playing.config.sample_rate
            && best.config.channels == playing.config.channels
            && best.format == playing.format;
        if !same {
            return self.close(playing, change.after, Duration::ZERO);
        }
        playing.on = self.host.default_device();
        playing.described = best.described.clone();
        (self.shared.headphones).store(best.headphones, Ordering::SeqCst);
        self.shared.announce(format!(
            "{} (the stream played on through: {})",
            best.described, change.after
        ));
        State::Playing(playing)
    }

    /// Closes the stream, takes the renderer back, and tries to open the
    /// next stream `settle` from now.
    fn close(&mut self, playing: Playing, after: String, settle: Duration) -> State {
        let wait = playing.wait;
        drop(playing.stream);
        let renderer = self.returned.recv_timeout(self.timing.return_wait).ok();
        State::Idle {
            renderer,
            wait,
            next: Instant::now() + settle,
            after: Some(after),
        }
    }

    /// Opens the first stream that the devices take, asking a busy device
    /// again a few times first. Returns the stream and its description.
    fn open(
        &mut self,
        mut renderer: Box<Renderer>,
        wait: Duration,
    ) -> Result<(Playing, String), Unopened> {
        let on = self.host.default_device();
        let (openings, mut refusals) = self.host.openings();
        for opening in openings {
            for _ in 0..BUSY_TRIES {
                let rate = opening.config.sample_rate;
                if rate != self.rate {
                    renderer.on_change_sample_rate(rate);
                    self.rate = rate;
                }
                self.stream += 1;
                let mut lease = Lease {
                    renderer: Some(renderer),
                    back: self.back.clone(),
                    frames: self.frames.clone(),
                    mixed: Vec::new(),
                };
                lease.reserve(rate, opening.config.channels);
                let reports = Reports {
                    stream: self.stream,
                    to: self.to.clone(),
                };
                let refused = match self.host.open(&opening, lease, reports) {
                    Ok(stream) => {
                        (self.shared.headphones).store(opening.headphones, Ordering::SeqCst);
                        let now = Instant::now();
                        let playing = Playing {
                            stream,
                            config: opening.config,
                            format: opening.format,
                            described: opening.described.clone(),
                            follows: opening.follows,
                            on,
                            frames: self.frames.load(Ordering::Relaxed),
                            moved: now,
                            next_look: now + self.timing.check,
                            wait: (wait * 2).min(self.timing.retry_most),
                            change: None,
                        };
                        return Ok((playing, opening.described));
                    }
                    Err(refused) => refused,
                };
                refusals.push(refused.message);
                renderer = match self.returned.recv_timeout(self.timing.return_wait) {
                    Ok(renderer) => renderer,
                    Err(_) => {
                        return Err(Unopened {
                            renderer: None,
                            refusals: refusals.join("; "),
                        });
                    }
                };
                if !refused.busy {
                    break;
                }
                std::thread::sleep(BUSY_WAIT);
            }
        }
        refusals.dedup();
        if refusals.is_empty() {
            refusals.push("no sound device".into());
        }
        Err(Unopened {
            renderer: Some(renderer),
            refusals: refusals.join("; "),
        })
    }
}

/// The real sound system, through cpal.
pub(crate) struct Devices;

impl Host for Devices {
    fn openings(&mut self) -> (Vec<Opening>, Vec<String>) {
        device::openings()
    }

    fn open(
        &mut self,
        opening: &Opening,
        lease: Lease,
        reports: Reports,
    ) -> Result<Box<dyn Any>, Refused> {
        let stream = match opening.format {
            SampleFormat::F32 => build::<f32>(opening, lease, reports, Lease::render),
            SampleFormat::I16 => build::<i16>(opening, lease, reports, Lease::fill),
            SampleFormat::I24 => build::<I24>(opening, lease, reports, Lease::fill),
            SampleFormat::I32 => build::<i32>(opening, lease, reports, Lease::fill),
            other => Err(Refused::other(format!(
                "kjk does not write {other} samples"
            ))),
        }?;
        Ok(Box::new(stream))
    }

    fn default_device(&mut self) -> Option<String> {
        if !cfg!(target_os = "windows") {
            return None;
        }
        let device = cpal::default_host().default_output_device()?;
        device.id().ok().map(|id| id.to_string())
    }

    fn has_device(&mut self) -> bool {
        cpal::default_host().default_output_device().is_some()
    }
}

/// The started stream for `opening`, which `write` fills from `lease`.
fn build<T>(
    opening: &Opening,
    mut lease: Lease,
    reports: Reports,
    write: fn(&mut Lease, &mut [T], u16),
) -> Result<cpal::Stream, Refused>
where
    T: SizedSample + FromSample<f32> + 'static,
{
    let device = match &opening.device {
        Some(device) => device.clone(),
        None => cpal::default_host()
            .default_output_device()
            .ok_or_else(|| Refused::other("no default sound device"))?,
    };
    let channels = opening.config.channels;
    let stream = device.build_output_stream(
        opening.config,
        move |out: &mut [T], _| write(&mut lease, out, channels),
        move |error| reports.failed(Meaning::of(error.kind()), error.to_string()),
        None,
    )?;
    stream.play()?;
    Ok(stream)
}
