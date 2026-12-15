//! The animations a scripted blow plays on bodies (`Acting::animation`).

use super::ROUND_MS;
use super::fighter::Fighter;
use super::idle::{Acting, ActingOrigin};

/// The attacker's swing.
pub const SWING: u16 = 1000;
/// Its target struck by it.
pub const HURT: u16 = 2000;
/// Its target parrying or dodging it.
pub const GUARD: u16 = 3000;
/// Rows are below this.
pub const ROWS: u16 = 1000;

/// What `animation` plays and its row, if it is one of these.
#[inline]
pub fn of(animation: u16) -> Option<(u16, u16)> {
    let kind = animation / ROWS * ROWS;
    matches!(kind, SWING | HURT | GUARD).then_some((kind, animation - kind))
}

/// The target of a scene's shot, struck at `now`: it plays its answer `row`
/// (`HURT`), unless its own attack plays, the blow killed it, or the table
/// gives it none.
pub fn struck(target: &mut Fighter, row: u16, now: u64) {
    let attacking = target.acting.is_some_and(|acting| {
        acting.playing(now) && of(acting.animation).is_some_and(|(kind, _)| kind == SWING)
    });
    if row < ROWS && !attacking && !target.dead() {
        target.acting = Some(Acting {
            animation: HURT + row,
            since: now,
            ms: (ROUND_MS / 2) as u32,
            origin: ActingOrigin::Combat,
        });
    }
}
