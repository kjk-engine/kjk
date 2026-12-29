//! What a sound loses on its way to the listener, beside its volume over
//! distance (`spatial`): a wall takes away most of its high sounds and some
//! of its volume, and a long way takes some of the high ones. `Way` says how
//! much, for the mixer and for whoever shows it.
//!
//! The work is done inside each sound (`Through`) and not on a track of its
//! own: a track for each sound cost two thirds more than the whole mix, and
//! this costs a fifth.
//!
//! Each sound also gives its own share to the echo of the listener's room
//! (`Feed`, `room`). An echo fills the room, so it falls off more slowly over
//! distance than the sound that made it.
//!
//! A sound of a ship first goes through the hull that the listener is in (`hull`).
//!
//! With headphones the last thing done to a sound is to bring it to two ears
//! (`ears`). The echo gets it from before that: it comes from everywhere.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use glam::Vec3;
use kira::Frame;
use kira::info::Info;
use kira::sound::{Sound, SoundData};

use crate::ears::Ears;
use crate::hull::{Hull, Passage};
use crate::room::Glide;

/// How loud a sound is from fully behind a wall, 1 as in the clear.
const BEHIND: f32 = 0.4;
/// How much of its high sounds is left there, next to its low ones, and from
/// about where on a sound is high (Hz). With `BEHIND` it comes out as loud
/// as a quarter of the whole sound would, on average.
const BEHIND_HIGH: f32 = 0.15;
const BEHIND_FROM: f32 = 400.0;
/// How much of its high sounds is left of a sound at the end of its range,
/// and from about where on it is high there (Hz).
const FAR_HIGH: f32 = 0.5;
const FAR_FROM: f32 = 3000.0;
/// How much louder than the sound itself its echo can get over distance.
const FAR_ECHO: f32 = 4.0;
/// How long a new number takes to be heard (seconds), as kira's volumes do.
const GLIDE: f32 = 0.01;

/// How a sound comes to the listener.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Way {
    /// What its distance leaves of its volume (`spatial::volume`).
    pub volume: f32,
    /// How much of it a wall hides: 0 in the clear, 1 all of it.
    pub wall: f32,
}

impl Way {
    /// Close by, in the clear.
    pub const OPEN: Way = Way {
        volume: 1.0,
        wall: 0.0,
    };

    /// What the wall leaves of its volume.
    pub fn through(self) -> f32 {
        1.0 - self.wall * (1.0 - BEHIND)
    }

    /// How loud it is, 1 as made: over its distance and through the wall.
    pub fn loud(self) -> f32 {
        self.volume * self.through()
    }

    /// What the wall leaves of its high sounds, next to its low ones.
    pub fn behind(self) -> f32 {
        1.0 - self.wall * (1.0 - BEHIND_HIGH)
    }

    /// What its distance leaves of them.
    fn far(self) -> f32 {
        1.0 - (1.0 - self.volume) * (1.0 - FAR_HIGH)
    }

    /// One way that sounds as this one and `other` do together: as loud as both
    /// powers added up, and with as much treble. Its volume is at most 1.
    pub fn and(self, other: Way) -> Way {
        let low = self.loud().hypot(other.loud());
        if low == 0.0 {
            return self;
        }
        let high = (self.loud() * self.behind()).hypot(other.loud() * other.behind());
        let wall = ((1.0 - high / low) / (1.0 - BEHIND_HIGH)).clamp(0.0, 1.0);
        let volume = low / Way { volume: 1.0, wall }.through();
        Way {
            volume: volume.min(1.0),
            wall,
        }
    }

    /// What is left of its high sounds, next to its low ones, after both.
    pub fn high(self) -> f32 {
        self.behind() * self.far()
    }

    /// How loud its echo is next to the sound itself, 1 as close by: the
    /// echo falls with the root of the volume.
    pub fn echo(self) -> f32 {
        (1.0 / self.volume.sqrt()).min(FAR_ECHO)
    }
}

/// What the game's thread tells a sound on its way.
pub(crate) struct Told {
    behind: AtomicU32,
    far: AtomicU32,
    /// How much of it goes into the echo.
    echo: AtomicU32,
    /// What a ship's hull leaves of it: how loud, and up to which notes (`Passage`).
    hull: [AtomicU32; 2],
    /// Whether two ears hear it from somewhere (`ears`), and from where.
    placed: AtomicBool,
    from: [AtomicU32; 3],
}

impl Told {
    /// A sound that comes by `way` and through a hull that leaves `passage` of
    /// it, with `echo` of it (next to the sound close by) for the room, heard by
    /// two ears from `from` (`face`).
    pub(crate) fn new(way: Way, passage: Passage, echo: f32, from: Option<Vec3>) -> Arc<Told> {
        let told = Told {
            behind: AtomicU32::new(0),
            far: AtomicU32::new(0),
            echo: AtomicU32::new(0),
            hull: Default::default(),
            placed: AtomicBool::new(false),
            from: Default::default(),
        };
        told.pass(passage);
        told.set(way, echo);
        told.face(from);
        Arc::new(told)
    }

    /// A ship's hull leaves `passage` of it. This comes before `set` and
    /// `set_mean`, which go by it.
    pub(crate) fn pass(&self, passage: Passage) {
        for (to, value) in (self.hull.iter()).zip([passage.gain, passage.cutoff_hz]) {
            to.store(value.to_bits(), Ordering::Relaxed);
        }
    }

    fn passage(&self) -> Passage {
        let [gain, cutoff_hz] =
            [0, 1].map(|at: usize| f32::from_bits(self.hull[at].load(Ordering::Relaxed)));
        Passage { gain, cutoff_hz }
    }

    pub(crate) fn set(&self, way: Way, echo: f32) {
        self.set_parts(way.behind(), way.far(), echo * self.echoes(way));
    }

    /// How loud its echo is next to the sound itself. What comes through a hull
    /// comes out of the walls of the listener's room, however far off it was
    /// made, so it echoes as a sound close by does.
    fn echoes(&self, way: Way) -> f32 {
        if self.passage().is_open() {
            way.echo()
        } else {
            1.0
        }
    }

    /// The same for several sounds that play as one: the mean of what each
    /// is told, by how loud it is.
    pub(crate) fn set_mean(&self, ways: impl Iterator<Item = (Way, f32)>, echo: f32) {
        let (mut all, mut behind, mut far, mut echoes) = (0.0, 0.0, 0.0, 0.0);
        for (way, loud) in ways {
            all += loud;
            behind += way.behind() * loud;
            far += way.far() * loud;
            echoes += self.echoes(way) * loud;
        }
        // Heard by nobody, it stays as it was.
        if all > 0.0 {
            self.set_parts(behind / all, far / all, echo * echoes / all);
        }
    }

    fn set_parts(&self, behind: f32, far: f32, echo: f32) {
        for (to, value) in [(&self.behind, behind), (&self.far, far), (&self.echo, echo)] {
            to.store(value.to_bits(), Ordering::Relaxed);
        }
    }

    /// Two ears hear it from `from` (`spatial::from`), or as it comes.
    pub(crate) fn face(&self, from: Option<Vec3>) {
        if let Some(from) = from {
            for (to, value) in self.from.iter().zip(from.to_array()) {
                to.store(value.to_bits(), Ordering::Relaxed);
            }
        }
        self.placed.store(from.is_some(), Ordering::Release);
    }

    fn faced(&self) -> Option<Vec3> {
        self.placed.load(Ordering::Acquire).then(|| {
            let from = |at: usize| f32::from_bits(self.from[at].load(Ordering::Relaxed));
            Vec3::new(from(0), from(1), from(2))
        })
    }

    /// The numbers now: behind, far, echo.
    fn now(&self) -> [f32; 3] {
        [&self.behind, &self.far, &self.echo]
            .map(|told| f32::from_bits(told.load(Ordering::Relaxed)))
    }
}

/// What the sounds give to the echo of the listener's room, added up. Only
/// the thread that mixes takes the lock: kira plays every track before the
/// one that echoes, so the echo finds all of it there.
#[derive(Default)]
pub(crate) struct Feed(Mutex<Vec<Frame>>);

impl Feed {
    fn give(&self, sounds: &[Frame], echo: &mut Glide, by: f32) {
        let Ok(mut fed) = self.0.lock() else { return };
        if fed.len() < sounds.len() {
            fed.resize(sounds.len(), Frame::ZERO);
        }
        for (fed, sound) in fed.iter_mut().zip(sounds) {
            *fed += *sound * echo.step(by);
        }
    }

    /// Adds what was given to `out`, and is empty again.
    pub(crate) fn take(&self, out: &mut [Frame]) {
        let Ok(mut fed) = self.0.lock() else { return };
        for (out, fed) in out.iter_mut().zip(fed.iter_mut()) {
            *out += std::mem::replace(fed, Frame::ZERO);
        }
    }
}

/// Leaves only part of the high sounds.
struct Dull {
    high: Glide,
    /// From about where on a sound is high (Hz).
    from: f32,
    low: Frame,
}

impl Dull {
    fn new(high: f32, from: f32) -> Dull {
        Dull {
            high: Glide {
                now: high,
                to: high,
            },
            from,
            low: Frame::ZERO,
        }
    }

    /// `sounds` with `high` of their high sounds, a sample taking `dt`
    /// seconds. With all of them they stay the same to the bit.
    fn run(&mut self, sounds: &mut [Frame], high: f32, dt: f32) {
        self.high.to = high;
        if self.high.now == 1.0 {
            if high == 1.0 {
                return;
            }
            self.low = sounds.first().copied().unwrap_or(Frame::ZERO);
        }
        let part = 1.0 - (-TAU * self.from * dt).exp();
        for sound in sounds {
            let high = self.high.step(dt / GLIDE);
            self.low += (*sound - self.low) * part;
            *sound = *sound * high + self.low * (1.0 - high);
        }
    }
}

/// A sound on its way to the listener.
struct Through {
    sound: Box<dyn Sound>,
    told: Arc<Told>,
    feed: Arc<Feed>,
    hull: Hull,
    wall: Dull,
    air: Dull,
    echo: Glide,
    ears: Box<Ears>,
}

impl Sound for Through {
    fn on_start_processing(&mut self) {
        self.sound.on_start_processing();
    }

    fn process(&mut self, out: &mut [Frame], dt: f64, info: &Info) {
        self.sound.process(out, dt, info);
        let dt = dt as f32;
        let [behind, far, echo] = self.told.now();
        self.hull.run(out, self.told.passage(), dt);
        self.wall.run(out, behind, dt);
        self.air.run(out, far, dt);
        self.echo.to = echo;
        if self.echo.now != 0.0 || echo != 0.0 {
            self.feed.give(out, &mut self.echo, FAR_ECHO * dt / GLIDE);
        }
        self.ears.run(out, self.told.faced(), dt);
    }

    fn finished(&self) -> bool {
        self.sound.finished()
    }
}

/// A sound to play as it comes to the listener.
pub(crate) struct Sent<D> {
    pub data: D,
    pub told: Arc<Told>,
    pub feed: Arc<Feed>,
}

impl<D: SoundData> SoundData for Sent<D> {
    type Error = D::Error;
    type Handle = D::Handle;

    fn into_sound(self) -> Result<(Box<dyn Sound>, D::Handle), D::Error> {
        let (sound, handle) = self.data.into_sound()?;
        let [behind, far, echo] = self.told.now();
        let ears = Box::new(Ears::new(self.told.faced()));
        let hull = Hull::new(self.told.passage());
        let through = Through {
            sound,
            told: self.told,
            feed: self.feed,
            hull,
            wall: Dull::new(behind, BEHIND_FROM),
            air: Dull::new(far, FAR_FROM),
            echo: Glide {
                now: echo,
                to: echo,
            },
            ears,
        };
        Ok((Box::new(through), handle))
    }
}
