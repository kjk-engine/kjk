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

/// The ticks of `msec` a hit is held on a player whose view lags `lag_ms`.
#[inline]
pub fn wait(lag_ms: u16, msec: u32) -> u8 {
    (u32::from(lag_ms.min(GRACE_MS)) / msec.max(1)).min(u32::from(u8::MAX)) as u8
}

/// Whether the command for `tick`, made `lag_ms` behind it, was made while
/// its player saw the world as it was before `hit_tick`.
#[inline]
pub fn saw_before(tick: u64, lag_ms: u16, msec: u32, hit_tick: u64) -> bool {
    tick.saturating_sub(u64::from(lag_ms) / u64::from(msec.max(1))) < hit_tick
}

/// Holds `held` in a free slot of `grace`; when none is free the oldest
/// leaves for it, and comes back to land at once.
pub fn hold(grace: &mut Grace, held: Held) -> Option<Held> {
    if let Some(free) = grace.iter_mut().find(|slot| slot.is_none()) {
        *free = Some(held);
        return None;
    }
    let oldest = grace
        .iter_mut()
        .min_by_key(|slot| slot.map_or(u64::MAX, |h| h.tick))
        .expect("a fighter holds some");
    oldest.replace(held)
}
