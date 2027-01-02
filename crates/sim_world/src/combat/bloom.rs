//! Read-only blaster bloom, stance, and kick queries shared with `game`
//! crosshair and recoil views.

use crate::combat::sheet::Blaster;
use crate::combat::specials::Shooting;
use crate::combat::weapons;
use crate::math;
use crate::math::DetFloat as _;
use crate::motion::{Ground, MotionState};

/// How one blaster blooms and kicks (degrees, degrees a second, ms).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tune {
    pub per_shot: f32,
    pub max: f32,
    pub decay: f32,
    pub rest_ms: u32,
    pub kick_up: f32,
    pub kick_side: f32,
}

/// How fast a body moves, for its spread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pace {
    #[default]
    Still,
    Walking,
    Running,
}

/// What widens or narrows a shot's spread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stance {
    pub pace: Pace,
    pub crouched: bool,
    pub airborne: bool,
    pub aiming: bool,
}

/// Bloom and kick tuning of `blaster`.
#[inline]
pub fn tune(blaster: Blaster) -> Tune {
    tune_with_rules(blaster, &rules::DEFAULTS)
}

/// [`tune`] reading a live [`rules::RuleBook`].
#[inline]
pub fn tune_with_rules(blaster: Blaster, book: &rules::RuleBook) -> Tune {
    let ([per_shot, max, decay], rest_ms, [kick_up, kick_side]) = match blaster {
        Blaster::Pistol => (
            book.weapons.pistol.bloom,
            book.weapons.pistol.bloom_rest_ms,
            book.weapons.pistol.kick,
        ),
        Blaster::Rifle => (
            book.weapons.rifle.bloom,
            book.weapons.rifle.bloom_rest_ms,
            book.weapons.rifle.kick,
        ),
        Blaster::Repeater => (
            book.weapons.repeater.bloom,
            book.weapons.repeater.bloom_rest_ms,
            book.weapons.repeater.kick,
        ),
        Blaster::Bowcaster => (
            book.weapons.bowcaster.bloom,
            book.weapons.bowcaster.bloom_rest_ms,
            book.weapons.bowcaster.kick,
        ),
        Blaster::Disruptor => (
            book.weapons.disruptor.bloom,
            book.weapons.disruptor.bloom_rest_ms,
            book.weapons.disruptor.kick,
        ),
        Blaster::Ion => (
            book.weapons.ion.bloom,
            book.weapons.ion.bloom_rest_ms,
            book.weapons.ion.kick,
        ),
        Blaster::Sonic => (
            book.weapons.sonic.bloom,
            book.weapons.sonic.bloom_rest_ms,
            book.weapons.sonic.kick,
        ),
    };
    Tune {
        per_shot,
        max,
        decay,
        rest_ms,
        kick_up,
        kick_side,
    }
}

/// Movement and aim stance of `ps` for its spread.
#[inline]
pub fn stance(ps: &MotionState, shooting: &Shooting) -> Stance {
    stance_with_rules(ps, shooting, &rules::DEFAULTS)
}

/// [`stance`] reading a live [`rules::RuleBook`].
#[inline]
pub fn stance_with_rules(ps: &MotionState, shooting: &Shooting, book: &rules::RuleBook) -> Stance {
    let [walking, running] = book.weapons.bloom.pace;
    let speed = math::flat_length(ps.velocity);
    let pace = if speed > running {
        Pace::Running
    } else if speed > walking {
        Pace::Walking
    } else {
        Pace::Still
    };
    Stance {
        pace,
        crouched: ps.ducked(),
        airborne: ps.ground.is_none(),
        aiming: shooting.aiming,
    }
}

/// The body `ps` of a character in the seat of a vehicle, as it counts for the
/// spread of its shots. It counts as standing on the ground, although the
/// vehicle moves and nothing is under its feet.
#[inline]
pub fn seated(ps: &MotionState) -> MotionState {
    MotionState {
        velocity: [0.0; 3],
        ground: Some(Ground::World),
        ..*ps
    }
}

/// Thousandths of a degree to degrees.
#[inline]
fn degrees(milli: f32) -> f32 {
    milli / 1000.0
}

/// Decay amount after `since_ms` with delay `wait_ms` at rate `per_second`.
#[inline]
fn fallen(per_second: f32, wait_ms: u64, since_ms: u64) -> f32 {
    per_second * since_ms.saturating_sub(wait_ms) as f32 / 1000.0
}

/// Settled bloom at `now`, in degrees.
#[inline]
pub fn settled(shooting: &Shooting, tune: &Tune, now: u64) -> f32 {
    let since = now.saturating_sub(shooting.fired_at);
    let fall = fallen(tune.decay, u64::from(tune.rest_ms), since);
    (degrees(f32::from(shooting.bloom_mdeg)) - fall).fmax(0.0)
}

/// Shot spread cone in degrees from `base`, `bloom`, and `stance`.
#[inline]
pub fn cone(base: f32, bloom: f32, stance: Stance) -> f32 {
    cone_with_rules(base, bloom, stance, &rules::DEFAULTS)
}

/// [`cone`] reading a live [`rules::RuleBook`].
#[inline]
pub fn cone_with_rules(base: f32, bloom: f32, stance: Stance, book: &rules::RuleBook) -> f32 {
    let b = &book.weapons.bloom;
    let [airborne, aiming, crouched] = b.stance;
    let [walking, running] = b.pace_spread;
    let on_the_move = match stance.pace {
        Pace::Still => 0.0,
        Pace::Walking => walking,
        Pace::Running => running,
    };
    let hip = if stance.aiming { 0.0 } else { b.hip_spread };
    let by = |on: bool, factor: f32| if on { factor } else { 1.0 };
    (base + bloom + on_the_move + hip)
        * by(stance.airborne, airborne)
        * by(stance.aiming, aiming)
        * by(stance.crouched, crouched)
}

/// Aim kick at `now`, in pitch and yaw degrees.
#[inline]
pub fn kick_at(shooting: &Shooting, now: u64) -> [f32; 2] {
    kick_at_with_rules(shooting, now, &rules::DEFAULTS)
}

/// [`kick_at`] reading a live [`rules::RuleBook`].
#[inline]
pub fn kick_at_with_rules(shooting: &Shooting, now: u64, book: &rules::RuleBook) -> [f32; 2] {
    let [_, recover, after] = book.weapons.bloom.kick_limit;
    let since = now.saturating_sub(shooting.fired_at);
    let fall = fallen(recover, after as u64, since);
    shooting.kick_mdeg.map(|axis| {
        let axis = degrees(f32::from(axis));
        axis.signum() * (axis.abs() - fall).fmax(0.0)
    })
}

/// Spread cone in degrees for a player's next shot of `blaster` at `now`.
#[inline]
pub fn shot_cone(ps: &MotionState, shooting: &Shooting, blaster: Blaster, now: u64) -> f32 {
    shot_cone_with_rules(ps, shooting, blaster, now, &rules::DEFAULTS)
}

/// [`shot_cone`] reading a live [`rules::RuleBook`].
#[inline]
fn shot_cone_with_rules(
    ps: &MotionState,
    shooting: &Shooting,
    blaster: Blaster,
    now: u64,
    book: &rules::RuleBook,
) -> f32 {
    let base = weapons::primary_with_rules(blaster, book).spread;
    let bloom = settled(shooting, &tune_with_rules(blaster, book), now);
    cone_with_rules(base, bloom, stance_with_rules(ps, shooting, book), book)
}
