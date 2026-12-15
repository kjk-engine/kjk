//! Defender lag-compensation grace types and helpers carried on `Fighter` and
//! read by `combat.bolts`.

use sim_core::SimId;

use super::{Move, Style};
use crate::math::Vec3;

/// The longest hold (ms).
pub const GRACE_MS: u16 = rules::sabers::lag::GRACE_MS;

/// Hits a fighter holds at once.
pub const HELD: usize = 4;

/// A blade's hit held for its target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    pub by: SimId,
    pub tick: u64,
    pub wait: u8,
    pub hand: u8,
    pub style: Style,
    pub share: u16,
    pub cadence_ms: u32,
    pub point: Vec3,
    pub direction: Vec3,
    pub swung: Move,
}

/// A fighter's held hits, in slots.
pub type Grace = [Option<Held>; HELD];

impl Held {
    pub const BLANK: Held = Held {
        by: SimId(0),
        tick: 0,
        wait: 0,
        hand: 0,
        style: Style::Fast,
        share: 0,
        cadence_ms: 0,
        point: [0.0; 3],
        direction: [0.0; 3],
        swung: Move::READY,
    };

    /// This hit as a world at `tick` holds it.
    #[inline]
    pub fn restamped(self, tick: u64) -> Held {
        Held {
            tick: self.tick.min(tick),
            ..self
        }
    }

    /// The tick it lands unless it is blocked first.
    #[inline]
    pub fn until(&self) -> u64 {
        self.tick + u64::from(self.wait)
    }
}
