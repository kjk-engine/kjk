//! Shared per-thread probe tap for lightsaber duel decisions.
//!
//! Real-time saber stages record decisions here while a measuring verb or probe
//! listens on the current thread. Reading the tap does not change simulation state.

use std::cell::RefCell;

use sim_core::SimId;

use super::duel::{DuelGuard as Guard, DuelTook as Took};

/// One decision recorded on the tick it happened, with `a` swinging at `d`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tapped {
    /// A duel mode exchange decision.
    Exchange {
        tick: u64,
        a: SimId,
        d: SimId,
        guard: Guard,
        points: [i32; 2],
        took: [Took; 2],
        perfect: bool,
        stopped: bool,
        met: bool,
        /// True when the block emptied the defender's stamina bar.
        emptied: bool,
    },
    /// A JA-rules state block by `d` against `a`.
    Block { tick: u64, a: SimId, d: SimId },
    /// A JA-rules blade clash between `a` and `d`.
    Clash { tick: u64, a: SimId, d: SimId },
}

thread_local! {
    static TAP: RefCell<Option<Vec<Tapped>>> = const { RefCell::new(None) };
}

/// Starts recording decisions on this thread and clears any earlier buffer.
pub fn listen() {
    TAP.with(|tap| *tap.borrow_mut() = Some(Vec::new()));
}

/// Stops recording decisions on this thread.
pub fn stop() {
    TAP.with(|tap| *tap.borrow_mut() = None);
}

/// Returns and clears the decisions recorded since the last call, oldest first.
pub fn take() -> Vec<Tapped> {
    TAP.with(|tap| {
        tap.borrow_mut()
            .as_mut()
            .map_or_else(Vec::new, std::mem::take)
    })
}

/// Appends `tapped` when this thread is listening.
pub fn tell(tapped: Tapped) {
    TAP.with(|tap| {
        if let Some(kept) = tap.borrow_mut().as_mut() {
            kept.push(tapped);
        }
    });
}
