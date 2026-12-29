//! What a room gives back of the sounds made in it: its echo, for the
//! kinds of room KOTOR's areas name (`EnvAudio`, the rows of
//! `soundeax.2da`). The games only name the kinds. How each one sounds is
//! ours (`KINDS`), set from how big such a place is and how hard its walls
//! are.
//!
//! An echo is made by sixteen delay lines that feed each other. The lines
//! are as long as sound takes from wall to wall, so a big room answers later
//! and sparser than a small one. What goes round loses its high sounds
//! faster than its low ones, as air and soft walls take them.
//!
//! A line rings at as many pitches as it is long. A small room with a long
//! echo has short lines, and the few pitches of those are heard one by one, as
//! in a metal tube. So each line of such a room has an all-pass filter in it
//! (`Hall::nests`), which adds pitches and leaves the first echoes where they
//! are.
//!
//! There are two such echoes (`Hall`). On a change of room the new sounds go
//! to the other one, set up for the new room, and the old one rings out. So
//! the last room is still heard dying away behind the listener, and no
//! room's echo is ever bent into another's.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use kira::Frame;
use kira::effect::Effect;
use kira::info::Info;

use crate::through::Feed;

/// How a kind of room sounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    /// How far apart its walls are (metres).
    pub size: f32,
    /// How long a sound takes to die away in it (seconds to -60 dB).
    pub decay: f32,
    /// How much of that time the high sounds (`HIGH_HZ`) last, 0 to 1.
    pub high: f32,
    /// How long after a sound its echo begins (seconds).
    pub gap: f32,
    /// How loud all of the echo together is next to the sound that made it,
    /// 1 as loud, counted on its low sounds. None at 0.
    pub level: f32,
}

const fn room(size: f32, decay: f32, high: f32, gap: f32, level: f32) -> Room {
    Room {
        size,
        decay,
        high,
        gap,
        level,
    }
}

/// The kind of room without an echo.
pub const DRY: u8 = 23;

/// Every kind of room, by its row of `soundeax.2da`.
pub const KINDS: [Room; 24] = [
    // Generic: a room of no special kind.
    room(8.0, 0.7, 0.60, 0.008, 0.22),
    // Padded cell.
    room(3.0, 0.15, 0.15, 0.002, 0.15),
    // Room.
    room(6.0, 0.5, 0.65, 0.005, 0.28),
    // Bathroom.
    room(3.5, 1.0, 0.75, 0.004, 0.42),
    // Living room: carpets and cushions.
    room(5.0, 0.4, 0.30, 0.005, 0.20),
    // Stone room.
    room(9.0, 1.6, 0.70, 0.010, 0.38),
    // Auditorium.
    room(25.0, 2.0, 0.55, 0.022, 0.36),
    // Concert hall.
    room(35.0, 2.4, 0.60, 0.028, 0.38),
    // Cave.
    room(18.0, 2.6, 0.45, 0.016, 0.44),
    // Arena.
    room(50.0, 3.5, 0.40, 0.035, 0.36),
    // Hangar.
    room(45.0, 3.8, 0.50, 0.030, 0.40),
    // Carpeted hallway.
    room(5.0, 0.3, 0.20, 0.004, 0.18),
    // Hallway.
    room(7.0, 1.0, 0.60, 0.007, 0.32),
    // Stone corridor.
    room(8.0, 1.9, 0.70, 0.009, 0.38),
    // Alley: open to the sky.
    room(10.0, 0.9, 0.70, 0.012, 0.22),
    // Forest: trunks far apart, and leaves.
    room(30.0, 0.9, 0.25, 0.040, 0.12),
    // City: houses across a street.
    room(35.0, 1.2, 0.55, 0.045, 0.14),
    // Mountains.
    room(48.0, 2.2, 0.25, 0.095, 0.14),
    // Quarry.
    room(45.0, 1.8, 0.55, 0.070, 0.22),
    // Plain: next to nothing answers.
    room(40.0, 0.6, 0.30, 0.050, 0.05),
    // Parking lot: low, wide and bare.
    room(20.0, 1.9, 0.70, 0.012, 0.32),
    // Sewer pipe.
    room(5.5, 2.4, 0.60, 0.006, 0.50),
    // Underwater: hardly a high sound.
    room(12.0, 1.6, 0.10, 0.007, 0.55),
    // No reverb (`DRY`).
    room(5.0, 0.1, 0.5, 0.0, 0.0),
];

/// What the rows of `soundeax.2da` are called, in our words.
const NAMES: [&str; 24] = [
    "Generic",
    "Padded cell",
    "Room",
    "Bathroom",
    "Living room",
    "Stone room",
    "Auditorium",
    "Concert hall",
    "Cave",
    "Arena",
    "Hangar",
    "Carpeted hallway",
    "Hallway",
    "Stone corridor",
    "Alley",
    "Forest",
    "City",
    "Mountains",
    "Quarry",
    "Plain",
    "Parking lot",
    "Sewer pipe",
    "Underwater",
    "No echo",
];

/// The name of a kind of room (`KINDS`); one there is not has none.
pub fn name(kind: u8) -> &'static str {
    NAMES.get(usize::from(kind)).copied().unwrap_or("Unknown")
}

/// Where `Room::high` counts (Hz).
const HIGH_HZ: f32 = 5000.0;
const SOUND_SPEED: f32 = 343.0;
const LINES: usize = 16;
/// The lines' lengths, as shares of the way across the room: about 0.6 on
/// average, as a sound meets a ceiling or a near wall more often than the far
/// one. None is a simple multiple of another, so their echoes do not fall
/// together.
const SPREAD: [f32; LINES] = [
    0.31, 0.34, 0.37, 0.41, 0.45, 0.49, 0.53, 0.57, 0.61, 0.66, 0.70, 0.75, 0.80, 0.85, 0.91, 0.97,
];
/// The shortest and the longest line (seconds). Shorter ones ring like a
/// tube, whatever the room.
const SHORTEST: f32 = 0.009;
const LONGEST: f32 = 0.15;
/// The longest gap before an echo (seconds).
const LONGEST_GAP: f32 = 0.1;
/// The smears of a sound before it goes into the lines (seconds), and how
/// strong they are. Without them a click comes back as a rattle.
const SMEARS: [f32; 4] = [0.0031, 0.0047, 0.0083, 0.0127];
const SMEAR: f32 = 0.6;
/// How long all lines of a room are together with their all-pass filters, as a
/// share of its decay, if they are not longer already. From about this on its
/// pitches lie so close that none is heard alone.
const DENSE: f32 = 0.5;
/// The most that the filters add to a line on average (seconds), and how far
/// the shortest and the longest are from that: the first line has the longest.
/// Also how much of its sound a filter sends round again.
const MOST_NEST: f32 = 0.08;
const NESTS: [f32; 2] = [1.45, 0.55];
const NEST: f32 = 0.5;
/// How long sounds take to move from one room's echo to the next one's, and
/// an echo to be put out when a third room needs it (seconds).
const MOVE: f32 = 0.25;
const PUT_OUT: f32 = 0.03;
/// Below this an echo has died away.
const SILENT: f32 = 1e-6;

/// A ring of samples read `len` samples after they were written.
struct Ring {
    samples: Vec<f32>,
    len: usize,
    at: usize,
}

impl Ring {
    fn new(longest: f32, rate: f32) -> Ring {
        Ring {
            samples: vec![0.0; (longest * rate) as usize + 2],
            len: 1,
            at: 0,
        }
    }

    /// Empty, and `len` samples long (at least one).
    fn set(&mut self, len: usize) {
        self.len = len.clamp(1, self.samples.len());
        self.at = 0;
        self.samples[..self.len].fill(0.0);
    }

    /// What was written `len` samples ago.
    fn oldest(&self) -> f32 {
        self.samples[self.at]
    }

    fn write(&mut self, sample: f32) {
        self.samples[self.at] = sample;
        self.at += 1;
        if self.at == self.len {
            self.at = 0;
        }
    }

    /// `sample` smeared over the ring's length, of which `keep` is left of what
    /// comes out of it: as loud as before at 1.
    fn smear(&mut self, sample: f32, share: f32, keep: f32) -> f32 {
        let old = self.oldest() * keep;
        let new = sample + old * share;
        self.write(new);
        old - new * share
    }
}

/// A gain that moves to where it is told in a straight line.
#[derive(Clone, Copy)]
pub(crate) struct Glide {
    pub now: f32,
    pub to: f32,
}

impl Glide {
    pub(crate) fn step(&mut self, by: f32) -> f32 {
        self.now = if self.now < self.to {
            (self.now + by).min(self.to)
        } else {
            (self.now - by).max(self.to)
        };
        self.now
    }
}

/// One room's echo.
struct Hall {
    kind: u8,
    gaps: [Ring; 2],
    smears: [[Ring; SMEARS.len()]; 2],
    /// How much each of them sends round again.
    shares: [f32; SMEARS.len()],
    lines: [Ring; LINES],
    /// The all-pass filter in each line, where the room needs them.
    nests: [Ring; LINES],
    /// How much is left after the length of each. The filter holds some pitches
    /// longer than others, so with the loss outside of it they would die away
    /// slower.
    nest_keeps: [f32; LINES],
    nested: bool,
    /// What each line keeps on a round, and how much of its last sample it
    /// blends in (which takes the high sounds).
    keeps: [f32; LINES],
    blends: [f32; LINES],
    last: [f32; LINES],
    scale: f32,
    /// How much of the sounds goes in, and how much of the echo comes out.
    feed: Glide,
    out: Glide,
    /// How many samples in a row nothing went in and nothing was heard, and
    /// after how many the echo is over.
    quiet: usize,
    over: usize,
}

impl Hall {
    fn new(rate: f32) -> Hall {
        let mut hall = Hall {
            kind: DRY,
            gaps: std::array::from_fn(|_| Ring::new(LONGEST_GAP, rate)),
            smears: std::array::from_fn(|_| SMEARS.map(|smear| Ring::new(smear, rate))),
            shares: [0.0; SMEARS.len()],
            lines: std::array::from_fn(|_| Ring::new(LONGEST, rate)),
            nests: std::array::from_fn(|_| Ring::new(MOST_NEST * NESTS[0], rate)),
            nest_keeps: [1.0; LINES],
            nested: false,
            keeps: [0.0; LINES],
            blends: [0.0; LINES],
            last: [0.0; LINES],
            scale: 0.0,
            feed: Glide { now: 0.0, to: 0.0 },
            out: Glide { now: 1.0, to: 1.0 },
            quiet: 0,
            over: 0,
        };
        hall.set(DRY, rate);
        hall
    }

    /// Empty, and room `kind`'s.
    fn set(&mut self, kind: u8, rate: f32) {
        let room = KINDS[usize::from(kind)];
        self.kind = kind;
        for gap in &mut self.gaps {
            gap.set((room.gap * rate) as usize);
        }
        for side in &mut self.smears {
            for (ring, smear) in side.iter_mut().zip(SMEARS) {
                ring.set((smear * rate) as usize);
            }
        }
        // They die away in a third of the room's time at most, so a room that
        // swallows its sounds is no longer than it is set to.
        self.shares = SMEARS.map(|smear| SMEAR.min(10f32.powf(-3.0 * smear / (room.decay / 3.0))));
        // How much of a high sound's step from one sample to the next is
        // left (`blend`).
        let turn = (std::f32::consts::TAU * HIGH_HZ / rate).cos();
        let mut kept = 0.0;
        let mut longest = 0;
        let long: [f32; LINES] = std::array::from_fn(|at| {
            (room.size / SOUND_SPEED * SPREAD[at])
                .clamp(SHORTEST * (1.0 + at as f32 / LINES as f32), LONGEST)
        });
        let missing = (room.decay * DENSE - long.iter().sum::<f32>()) / LINES as f32;
        self.nested = missing > 0.0;
        let samples = |seconds: f32, ring: &Ring| {
            next_prime((seconds * rate) as usize).min(ring.samples.len())
        };
        // What is left of a sound after `len` samples, if it dies away in `decay`.
        let keeps = |len: usize, decay: f32| 10f32.powf(-3.0 * len as f32 / rate / decay);
        for (at, line) in self.lines.iter_mut().enumerate() {
            let mut len = samples(long[at], line);
            line.set(len);
            self.keeps[at] = keeps(len, room.decay);
            let mut power = self.keeps[at].powi(2);
            if self.nested {
                // No line next to another has a filter of nearly its length.
                let along = ((at * 7) % LINES) as f32 / (LINES - 1) as f32;
                let share = NESTS[0] + (NESTS[1] - NESTS[0]) * along;
                let nest = &mut self.nests[at];
                nest.set(samples(missing.min(MOST_NEST) * share, nest));
                len += nest.len;
                let keep = keeps(nest.len, room.decay);
                self.nest_keeps[at] = keep;
                // The power of what the filter makes of a click.
                let (share, keep) = (NEST * NEST, keep * keep);
                power *= share + (1.0 - share).powi(2) * keep / (1.0 - share * keep);
            }
            longest = longest.max(len);
            let high = keeps(len, room.decay * room.high) / keeps(len, room.decay);
            self.blends[at] = blend(high, turn);
            kept += power / LINES as f32;
        }
        self.last = [0.0; LINES];
        // A click goes into half the lines and each round keeps `kept` of
        // its energy, half of it heard in each ear. So this is what makes
        // the whole echo as loud as `level` says.
        self.scale = room.level * ((1.0 - kept) / (LINES as f32 / 2.0 * kept)).sqrt();
        self.over = longest + self.gaps[0].len + ((SMEARS.iter().sum::<f32>()) * rate) as usize;
        self.quiet = self.over;
        self.feed = Glide { now: 0.0, to: 0.0 };
        self.out = Glide { now: 1.0, to: 1.0 };
    }

    /// Whether nothing of it is heard any more.
    fn silent(&self) -> bool {
        self.scale == 0.0 || self.out.now == 0.0 || self.quiet >= self.over
    }

    /// What the room gives back, `sound` made in it now.
    fn step(&mut self, sound: Frame, moved: f32, put_out: f32) -> Frame {
        let feed = self.feed.step(moved);
        let out = self.out.step(put_out);
        if self.scale == 0.0 {
            return Frame::ZERO;
        }
        let sides = [sound.left * feed, sound.right * feed];
        if sides == [0.0; 2] {
            if self.silent() {
                return Frame::ZERO;
            }
            self.quiet += 1;
        } else {
            self.quiet = 0;
        }
        let into: [f32; 2] = std::array::from_fn(|side| {
            let late = self.gaps[side].oldest();
            self.gaps[side].write(sides[side]);
            (self.smears[side].iter_mut().zip(self.shares))
                .fold(late, |sound, (ring, share)| ring.smear(sound, share, 1.0))
        });
        let mut round = [0.0f32; LINES];
        for (at, sample) in round.iter_mut().enumerate() {
            let mut old = self.lines[at].oldest();
            if self.nested {
                old = self.nests[at].smear(old, NEST, self.nest_keeps[at]);
            }
            let last = &mut self.last[at];
            *last = old + (*last - old) * self.blends[at];
            *sample = *last * self.keeps[at];
        }
        let mut heard = [0.0f32; 2];
        for (at, sample) in round.iter().enumerate() {
            // Every other pair turned over, so what the two ears hear is as
            // often opposed as alike and nothing piles up in the middle.
            let sign = if at / 2 % 2 == 0 { 1.0 } else { -1.0 };
            heard[at % 2] += sample * sign;
        }
        if heard.iter().any(|side| side.abs() > SILENT) {
            self.quiet = 0;
        }
        spread(&mut round);
        for (at, sample) in round.iter().enumerate() {
            self.lines[at].write(sample + into[at % 2]);
        }
        let gain = self.scale * out;
        Frame::new(heard[0] * gain, heard[1] * gain)
    }
}

/// Every line's sound shared out to all of them, none lost and none added
/// (a Hadamard matrix, in four passes).
fn spread(lines: &mut [f32; LINES]) {
    let mut apart = 1;
    while apart < LINES {
        for start in (0..LINES).step_by(apart * 2) {
            for at in start..start + apart {
                let (a, b) = (lines[at], lines[at + apart]);
                lines[at] = a + b;
                lines[at + apart] = a - b;
            }
        }
        apart *= 2;
    }
    for line in lines {
        *line *= 0.25;
    }
}

/// How much of the last sample to blend into the next, so that a high sound
/// (`turn`: the cosine of how far it turns in one sample) comes out at
/// `share` of the low ones.
fn blend(share: f32, turn: f32) -> f32 {
    let share = share.clamp(0.0, 0.9999).powi(2);
    let middle = (1.0 - share * turn) / (1.0 - share);
    (middle - (middle * middle - 1.0).max(0.0).sqrt()).clamp(0.0, 0.999)
}

/// The first prime from `from` on, so no two lines come round together.
fn next_prime(from: usize) -> usize {
    let prime = |n: usize| {
        (2..)
            .take_while(|by| by * by <= n)
            .all(|by| !n.is_multiple_of(by))
    };
    (from.max(2)..).find(|&n| prime(n)).expect("primes go on")
}

/// What the game's thread tells the echo.
pub(crate) struct Told {
    /// The listener's room (`KINDS`).
    kind: AtomicU8,
    /// Put out what still rings (`Mixer::reset`).
    put_out: AtomicBool,
}

impl Told {
    pub(crate) fn new() -> Arc<Told> {
        Arc::new(Told {
            kind: AtomicU8::new(DRY),
            put_out: AtomicBool::new(false),
        })
    }

    /// The listener is in a room of `kind` now. A kind there is not is
    /// `DRY`.
    pub(crate) fn room(&self, kind: u8) {
        let known = usize::from(kind) < KINDS.len();
        self.kind
            .store(if known { kind } else { DRY }, Ordering::Relaxed);
    }

    pub(crate) fn kind(&self) -> u8 {
        self.kind.load(Ordering::Relaxed)
    }

    pub(crate) fn put_out(&self) {
        self.put_out.store(true, Ordering::Relaxed);
    }
}

/// The echo of the room the listener is in, made of what the sounds give to
/// it (`Feed`).
pub(crate) struct Echo {
    told: Arc<Told>,
    feed: Arc<Feed>,
    rate: f32,
    halls: [Hall; 2],
    /// Which of the halls the sounds go to.
    now: usize,
}

impl Echo {
    pub(crate) fn new(told: Arc<Told>, feed: Arc<Feed>) -> Echo {
        let rate = 1000.0;
        Echo {
            told,
            feed,
            rate,
            halls: [Hall::new(rate), Hall::new(rate)],
            now: 0,
        }
    }

    /// Sends the sounds to a hall of room `kind`: the other one, if it is of
    /// that kind still or has died away. One that still rings is put out
    /// first, and the sounds stay where they are until it is.
    fn follow(&mut self, kind: u8) {
        if self.halls[self.now].kind == kind {
            return;
        }
        let other = 1 - self.now;
        let hall = &mut self.halls[other];
        if hall.kind != kind || hall.out.to == 0.0 {
            if !hall.silent() {
                hall.out.to = 0.0;
                return;
            }
            hall.set(kind, self.rate);
        }
        hall.feed.to = 1.0;
        self.halls[self.now].feed.to = 0.0;
        self.now = other;
    }
}

impl Effect for Echo {
    fn init(&mut self, sample_rate: u32, _internal_buffer_size: usize) {
        self.on_change_sample_rate(sample_rate);
    }

    fn on_change_sample_rate(&mut self, sample_rate: u32) {
        self.rate = sample_rate as f32;
        self.halls = std::array::from_fn(|_| Hall::new(self.rate));
        self.now = 0;
    }

    fn process(&mut self, sounds: &mut [Frame], _dt: f64, _info: &Info) {
        self.feed.take(sounds);
        if self.told.put_out.swap(false, Ordering::Relaxed) {
            for hall in &mut self.halls {
                hall.out.to = 0.0;
            }
            // The room starts again empty once it is out (below).
            self.halls[self.now].feed.to = 0.0;
        }
        let kind = self.told.kind();
        if self.halls[self.now].out.to == 0.0 && self.halls[self.now].silent() {
            self.halls[self.now].set(kind, self.rate);
            self.halls[self.now].feed = Glide { now: 1.0, to: 1.0 };
        }
        self.follow(kind);
        let (moved, put_out) = (1.0 / (MOVE * self.rate), 1.0 / (PUT_OUT * self.rate));
        for sound in sounds {
            let mut echo = Frame::ZERO;
            for hall in &mut self.halls {
                echo += hall.step(*sound, moved, put_out);
            }
            *sound = echo;
        }
    }
}
