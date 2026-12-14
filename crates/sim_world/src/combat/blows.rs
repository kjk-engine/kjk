//! The animations a scripted blow plays on bodies (`Acting::animation`).

use super::ROUND_MS;
use super::fighter::{Fighter, Fists};
use super::idle::{Acting, ActingOrigin};
use crate::motion::{Anim, AnimTable};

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

/// Returns the punch animation for the given chain step.
#[inline]
pub fn punch(chain: u8) -> Anim {
    if chain.is_multiple_of(2) {
        Anim::BOTH_MELEE1
    } else {
        Anim::BOTH_MELEE2
    }
}

/// Returns the hit time in milliseconds into a bare-handed punch clip.
#[inline]
pub fn punch_hit_ms_with_rules(anims: &AnimTable, anim: Anim, book: &::rules::RuleBook) -> u16 {
    let length = anims.get(anim).length_ms();
    let length = if length > 0 {
        length
    } else {
        book.combat.timing.round_ms as i32
    };
    (length / 2).clamp(0, i32::from(u16::MAX)) as u16
}

/// Scales a punch duration and hit time by the active fist style speed.
#[inline]
fn at_style_speed(fists: Fists, length: i32, hit: i32, book: &::rules::RuleBook) -> (i32, u16) {
    let speed = book.duel.speed.fists[usize::from(fists.style.min(Fists::STYLES - 1))].max(1);
    let hit = (hit * 100 / speed).clamp(0, i32::from(u16::MAX)) as u16;
    ((length * 100 / speed).max(1), hit)
}

/// Returns the base duration in milliseconds of a chained punch clip.
#[inline]
fn chained(anims: &AnimTable, anim: Anim, book: &::rules::RuleBook) -> i32 {
    match anims.get(anim).length_ms() {
        length if length > 0 => length,
        _ => book.combat.timing.round_ms as i32,
    }
}

/// Returns the duration and hit moment in milliseconds of a bare-handed finisher.
#[inline]
pub fn finisher_timing(fists: Fists, book: &::rules::RuleBook) -> (i32, u16) {
    let rules = &book.duel.fists;
    let at = usize::from(fists.style.min(Fists::STYLES - 1)) * usize::from(Fists::FINISHERS)
        + usize::from(fists.finisher.clamp(1, Fists::FINISHERS) - 1);
    let hit = rules.finisher_hit_ms[at.min(rules.finisher_hit_ms.len() - 1)];
    at_style_speed(fists, rules.finisher_ms, hit, book)
}

/// Returns the duration and hit moment in milliseconds of a bare-handed punch.
#[inline]
pub fn punch_timing_of(
    fists: Fists,
    chain: u8,
    anims: &AnimTable,
    book: &::rules::RuleBook,
) -> (i32, u16) {
    if fists.finishing() {
        return finisher_timing(fists, book);
    }
    let anim = punch(chain);
    let hit = i32::from(punch_hit_ms_with_rules(anims, anim, book));
    at_style_speed(fists, chained(anims, anim, book), hit, book)
}
