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
//! It closes the stream and opens a new one on the default device when one
//! of these happens:
//!
//! - The stream reports that its device is gone, that it must be opened
//!   again, or that the sound system stopped (`fatal`). Windows reports this
//!   when the player picks another default device or plugs in headphones
//!   that become the default. Every system reports it when the device is
//!   unplugged.
//! - The stream asks for no sound for `Timing::stalled`. A stream whose
//!   thread ended, or whose device keeps failing, stops asking.
//! - On Windows, the default device is no longer the one the stream was
//!   opened on. This catches a change that the stream did not report.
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
    /// How long after a stream closes the next one opens. Several reports
    /// in a row then open one new stream.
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
/// for the log.
pub(crate) struct Opening {
    pub device: Option<cpal::Device>,
    pub config: StreamConfig,
    pub format: SampleFormat,
    pub described: String,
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
        fatal: bool,
        message: String,
    },
    Stop,
}

/// Where one stream sends its errors, marked with the stream's number so
/// that a late error from a closed stream is told apart.
pub(crate) struct Reports {
    stream: u64,
    to: SyncSender<Report>,
}

impl Reports {
    /// Reports an error. A `fatal` one makes the supervisor open a new
    /// stream.
    pub(crate) fn failed(&self, fatal: bool, message: String) {
        let _ = self.to.try_send(Report::Failed {
            stream: self.stream,
            fatal,
            message,
        });
    }
}

/// Whether a stream with this error has to be opened again: its device is
/// gone, its settings no longer hold, or the sound system stopped. Other
/// errors (a stream run dry, real-time priority refused, a route change
/// the stream followed) leave it playing.
fn fatal(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated | ErrorKind::HostUnavailable
    )
}

/// What the stream's thread and the mixer both see.
pub(crate) struct Shared {
    /// The device the mix plays on and the stream kjk writes there, or why
    /// no stream is open, for the log.
    described: Mutex<String>,
    /// How many times `described` changed.
    changes: AtomicU64,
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
    /// The default device when it opened (`Host::default_device`).
    on: Option<String>,
    /// The frames played so far, and when that count last moved.
    frames: u64,
    moved: Instant,
    /// When the default device is next compared with `on`.
    next_look: Instant,
    /// How long to wait before the next try if this stream closes. It
    /// starts again at `Timing::retry_first` once the stream plays.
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

    /// Checks the open stream, and closes it when it has to be opened
    /// again.
    fn playing(&mut self, mut playing: Playing) -> State {
        let reported = match self.reports.recv_timeout(self.timing.check) {
            Ok(Report::Failed {
                stream,
                fatal: true,
                message,
            }) if stream == self.stream => Some(message),
            Ok(_) | Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => None,
        };
        match reported.or_else(|| self.look(&mut playing)) {
            None => State::Playing(playing),
            Some(after) => {
                let wait = playing.wait;
                drop(playing.stream);
                let renderer = self.returned.recv_timeout(self.timing.return_wait).ok();
                State::Idle {
                    renderer,
                    wait,
                    next: Instant::now() + self.timing.settle,
                    after: Some(after),
                }
            }
        }
    }

    /// Why the open stream has to be opened again, if it does: it stopped
    /// asking for sound, or the default device changed.
    fn look(&mut self, playing: &mut Playing) -> Option<String> {
        let now = Instant::now();
        let frames = self.frames.load(Ordering::Relaxed);
        if frames != playing.frames {
            playing.frames = frames;
            playing.moved = now;
            playing.wait = self.timing.retry_first;
        } else if now - playing.moved >= self.timing.stalled {
            return Some(format!(
                "the stream asked for no sound for {:.1} s",
                (now - playing.moved).as_secs_f64()
            ));
        }
        if now >= playing.next_look {
            playing.next_look = now + self.timing.check;
            if self.host.default_device() != playing.on {
                return Some("the default device changed".into());
            }
        }
        None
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
                        let now = Instant::now();
                        let playing = Playing {
                            stream,
                            on,
                            frames: self.frames.load(Ordering::Relaxed),
                            moved: now,
                            next_look: now + self.timing.check,
                            wait: (wait * 2).min(self.timing.retry_most),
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
        move |error| reports.failed(fatal(error.kind()), error.to_string()),
        None,
    )?;
    stream.play()?;
    Ok(stream)
}
