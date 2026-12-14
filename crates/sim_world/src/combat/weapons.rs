//! Shared blaster primary-fire tables, weapon cadence timers, and aim helpers.

use crate::combat::Fighter;
use crate::combat::damage::held_with_rules;
use crate::combat::sheet::{Blaster, Delivery, Sheet};
use crate::input::{Command, holds};

/// How one weapon's primary fire behaves (JA's table).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fire {
    /// Milliseconds between shots and the attack's cadence for the pace factor.
    pub refire_ms: u32,
    /// Units per second, or `None` for a hitscan weapon (the disruptor).
    pub speed: Option<f32>,
    /// Random turn of up to this many degrees on pitch and yaw.
    pub spread: f32,
    /// Shards per shot (the flechette's five).
    pub shards: u8,
    /// The bolt's box: this many units either side of its point.
    pub half_size: f32,
    /// Whether a saber can block, deflect, or reflect the bolt.
    pub blockable: bool,
    /// Muzzle offset in units forward, right, and up of the eye.
    pub muzzle: [f32; 3],
}

/// Primary fire specification of `blaster` using the default rulebook.
#[inline]
pub fn primary(blaster: Blaster) -> Fire {
    primary_with_rules(blaster, &rules::DEFAULTS)
}

/// [`primary`] reading a live [`rules::RuleBook`].
#[inline]
pub fn primary_with_rules(blaster: Blaster, book: &rules::RuleBook) -> Fire {
    let b = &book.weapons.bolt;
    let bolt = |refire_ms, speed| Fire {
        refire_ms,
        speed: Some(speed),
        spread: b.spread,
        shards: b.shards,
        half_size: b.half_size,
        blockable: b.blockable,
        muzzle: b.muzzle,
    };
    match blaster {
        Blaster::Pistol => bolt(book.weapons.pistol.refire_ms, book.weapons.pistol.speed),
        Blaster::Rifle => bolt(book.weapons.rifle.refire_ms, book.weapons.rifle.speed),
        Blaster::Repeater => {
            let w = &book.weapons.repeater;
            Fire {
                spread: w.spread,
                muzzle: w.muzzle,
                ..bolt(w.refire_ms, w.speed)
            }
        }
        Blaster::Bowcaster => {
            let w = &book.weapons.bowcaster;
            Fire {
                half_size: w.half_size,
                muzzle: w.muzzle,
                ..bolt(w.refire_ms, w.speed)
            }
        }
        Blaster::Disruptor => {
            let w = &book.weapons.disruptor;
            Fire {
                speed: None,
                muzzle: w.muzzle,
                blockable: w.blockable,
                ..bolt(w.refire_ms, 0.0)
            }
        }
        Blaster::Ion => {
            let w = &book.weapons.ion;
            Fire {
                half_size: w.half_size,
                blockable: w.blockable,
                ..bolt(w.refire_ms, w.speed)
            }
        }
        Blaster::Sonic => {
            let w = &book.weapons.sonic;
            Fire {
                shards: w.shards,
                half_size: w.half_size,
                spread: w.spread,
                ..bolt(w.refire_ms, w.speed)
            }
        }
    }
}

/// Attack cadence in milliseconds for a player shot of `blaster`.
#[inline]
pub fn pace_ms(blaster: Blaster) -> u32 {
    pace_ms_with_rules(blaster, &rules::DEFAULTS)
}

/// [`pace_ms`] reading a live [`rules::RuleBook`].
#[inline]
pub fn pace_ms_with_rules(blaster: Blaster, book: &rules::RuleBook) -> u32 {
    let refire_ms = primary_with_rules(blaster, book).refire_ms;
    match blaster {
        Blaster::Repeater => refire_ms * book.weapons.repeater.damage / 1000,
        _ => refire_ms,
    }
}

/// How far a hitscan reaches (units).
pub const HITSCAN_RANGE: f32 = rules::weapons::disruptor::RANGE;

/// How long a bolt flies before expiring (ms).
pub const BOLT_LIFE_MS: u64 = rules::weapons::flight::LIFE_MS;

/// Counts `timer_ms` down by `msec` and returns whether the timer has run out.
#[inline]
pub fn count_down(timer_ms: &mut i32, msec: u32) -> bool {
    if *timer_ms > 0 {
        *timer_ms -= msec as i32;
    }
    *timer_ms <= 0
}

/// Fires on `held` once `ready` is true, adding `refire_ms` to `timer_ms` or
/// clearing `timer_ms` when released.
#[inline]
pub fn trigger(timer_ms: &mut i32, ready: bool, held: bool, refire_ms: u32) -> bool {
    if !ready {
        return false;
    }
    if !held {
        *timer_ms = 0;
        return false;
    }
    *timer_ms += refire_ms as i32;
    true
}

/// Raises a stowed gun: extends the main hand timer by `raise_ms` and keeps
/// the off-hand pistol timer at least as long.
#[inline]
pub fn pair_raise(fighter: &mut Fighter, raise_ms: i32) {
    fighter.weapon_wait_ms = fighter.weapon_wait_ms.max(0) + raise_ms;
    fighter.shooting.off_ms = fighter.shooting.off_ms.max(fighter.weapon_wait_ms);
}

/// Whether `command` raises the blaster in `fighter`'s active hand at `now`.
#[inline]
pub fn aims_with_rules(
    command: &Command,
    fighter: &Fighter,
    sheet: &Sheet,
    creature: bool,
    now: u64,
    book: &rules::RuleBook,
) -> bool {
    !creature
        && fighter.alive()
        && command.holds & holds::AIM != 0
        && matches!(
            held_with_rules(sheet, fighter, book).delivery,
            Delivery::Blaster(_)
        )
        && !fighter.weapon_away(now)
}
