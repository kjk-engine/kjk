//! What the hull of a ship leaves of a sound that goes through it.
//!
//! Only the sounds of vehicles and ships can go through a hull (`HullWay`). The mixer is told what
//! is left of each of these ways (`Mixer::set_passage`). The work is done inside each sound, as that
//! of a wall is (`through`). So the room's echo gets the sound as the listener hears it: a sound that
//! the hull keeps out does not come back as an echo.

use std::f32::consts::TAU;

use kira::Frame;

/// How a sound comes to the listener with regard to the ship that the listener is in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum HullWay {
    /// Through the air around the listener, as the sounds of every area.
    #[default]
    Direct,
    /// From the listener's own ship.
    Own,
    /// From outside of the listener's own ship.
    Outside,
}

/// What is left of the sounds that come a way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Passage {
    /// How loud they are, where 1 is as made and 0 is silent.
    pub gain: f32,
    /// Higher notes than this are softer, in hertz.
    pub cutoff_hz: f32,
}

impl Passage {
    /// Nothing is in the way.
    pub const OPEN: Self = Self {
        gain: 1.0,
        cutoff_hz: 20_000.0,
    };

    /// Whether no hull is in the way.
    pub fn is_open(self) -> bool {
        self == Self::OPEN
    }
}

/// How long a way takes to become louder or duller, in seconds. A listener who comes into a ship
/// hears the change and no click.
const PASSAGE_S: f32 = 0.25;
/// While the hull opens, the filter hands over to the sound as it was made from this many hertz on.
/// Without this step there would be a small click when the filter stops.
const HANDS_OVER_HZ: f32 = 10_000.0;

/// A number that moves to a new value in `PASSAGE_S`, however far that is.
struct Change {
    now: f32,
    to: f32,
    /// How far it moves in a second.
    speed: f32,
}

impl Change {
    fn at(now: f32) -> Self {
        Self {
            now,
            to: now,
            speed: 0.0,
        }
    }

    fn towards(&mut self, to: f32) {
        if self.to != to {
            self.to = to;
            self.speed = (to - self.now).abs() / PASSAGE_S;
        }
    }

    fn step(&mut self, seconds: f32) -> f32 {
        let (left, most) = (self.to - self.now, self.speed * seconds);
        if left.abs() <= most {
            self.now = self.to;
        } else {
            self.now += most.copysign(left);
        }
        self.now
    }
}

/// The hull before one sound. It takes the high notes away by 12 dB for each octave.
pub(crate) struct Hull {
    gain: Change,
    cutoff_hz: Change,
    low: [Frame; 2],
}

impl Hull {
    pub(crate) fn new(passage: Passage) -> Self {
        Self {
            gain: Change::at(passage.gain),
            cutoff_hz: Change::at(passage.cutoff_hz),
            low: [Frame::ZERO; 2],
        }
    }

    /// What `passage` leaves of `sounds`, of which each sample takes `dt` seconds. With no hull in
    /// the way they stay the same to the bit.
    pub(crate) fn run(&mut self, sounds: &mut [Frame], passage: Passage, dt: f32) {
        let now = Passage {
            gain: self.gain.now,
            cutoff_hz: self.cutoff_hz.now,
        };
        if now.is_open() {
            if passage.is_open() {
                return;
            }
            // The filter begins where the sound is.
            self.low = [sounds.first().copied().unwrap_or(Frame::ZERO); 2];
        }
        self.gain.towards(passage.gain);
        self.cutoff_hz.towards(passage.cutoff_hz);
        let cutoff_hz = self.cutoff_hz.step(dt * sounds.len() as f32);
        let part = 1.0 - (-TAU * cutoff_hz * dt).exp();
        let clear = (cutoff_hz - HANDS_OVER_HZ) / (Passage::OPEN.cutoff_hz - HANDS_OVER_HZ);
        let clear = clear.clamp(0.0, 1.0);
        let [mut first, mut second] = self.low;
        for sound in sounds {
            first += (*sound - first) * part;
            second += (first - second) * part;
            *sound = (*sound * clear + second * (1.0 - clear)) * self.gain.step(dt);
        }
        self.low = [first, second];
    }
}
