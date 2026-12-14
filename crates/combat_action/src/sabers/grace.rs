//! Lag-compensation grace helpers for blade hits and blaster bolts.

pub use sim_world::saber::grace::{GRACE_MS, Grace, HELD, Held};

/// Returns the tick count of `msec` that a hit waits on a player whose view lags `lag_ms`.
#[inline]
pub fn wait(lag_ms: u16, msec: u32) -> u8 {
    (u32::from(lag_ms.min(GRACE_MS)) / msec.max(1)).min(u32::from(u8::MAX)) as u8
}

/// Returns true when the command for `tick`, sent `lag_ms` behind it, was made
/// while the player saw the world before `hit_tick`.
#[inline]
pub fn saw_before(tick: u64, lag_ms: u16, msec: u32, hit_tick: u64) -> bool {
    tick.saturating_sub(u64::from(lag_ms) / u64::from(msec.max(1))) < hit_tick
}

/// Stores `held` in a free slot of `grace`, returning the oldest entry when all
/// slots are occupied.
pub fn hold(grace: &mut Grace, held: Held) -> Option<Held> {
    if let Some(free) = grace.iter_mut().find(|slot| slot.is_none()) {
        *free = Some(held);
        return None;
    }
    let oldest = grace
        .iter_mut()
        .min_by_key(|slot| slot.map_or(u64::MAX, |h| h.tick))
        .expect("grace has at least one occupied slot");
    oldest.replace(held)
}
