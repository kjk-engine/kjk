//! A player's blaster blooms and kicks (`data/rules/weapons.toml`, Bloom
//! and Kick): each shot widens the spread the next one may stray by and
//! lifts the aim a little; resting the trigger brings both back. The
//! crosshair shows the same cone (`shot_cone`), so it never shows less
//! spread than the shot has. Creatures keep their own aim
//! (`combat::troop`).

use crate::combat::sheet::Blaster;
use crate::combat::specials::Shooting;
use crate::math;
use crate::motion::MotionState;
use crate::rng::SimRng;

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

/// The bloom and kick of `blaster`.
pub fn tune(blaster: Blaster) -> Tune {
    tune_with_rules(blaster, &rules::DEFAULTS)
}

/// [`tune`] reading a live [`rules::RuleBook`].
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

/// `ps`'s stance for its spread: walking or running by its speed over the
/// floor (`weapons.bloom.pace`), crouched, off the ground, and aimed. A gun
/// still rising to aim is not aimed yet, so its shot keeps the normal
/// spread.
pub fn stance(ps: &MotionState, shooting: &Shooting) -> Stance {
    stance_with_rules(ps, shooting, &rules::DEFAULTS)
}

/// [`stance`] reading a live [`rules::RuleBook`].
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

/// Thousandths of a degree to degrees.
fn degrees(milli: f32) -> f32 {
    milli / 1000.0
}

/// How far a value that falls `per_second` once `wait_ms` has passed has
/// fallen `since_ms` after it was set.
fn fallen(per_second: f32, wait_ms: u64, since_ms: u64) -> f32 {
    per_second * since_ms.saturating_sub(wait_ms) as f32 / 1000.0
}

/// The bloom at `now`, in degrees.
pub fn settled(shooting: &Shooting, tune: &Tune, now: u64) -> f32 {
    let since = now.saturating_sub(shooting.fired_at);
    let fall = fallen(tune.decay, u64::from(tune.rest_ms), since);
    (degrees(f32::from(shooting.bloom_mdeg)) - fall).max(0.0)
}

/// A shot's spread: how far it may stray from the aim line, degrees.
pub fn cone(base: f32, bloom: f32, stance: Stance) -> f32 {
    cone_with_rules(base, bloom, stance, &rules::DEFAULTS)
}

/// [`cone`] reading a live [`rules::RuleBook`].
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

/// The aim's kick at `now`, pitch and yaw degrees.
pub fn kick_at(shooting: &Shooting, now: u64) -> [f32; 2] {
    kick_at_with_rules(shooting, now, &rules::DEFAULTS)
}

/// [`kick_at`] reading a live [`rules::RuleBook`].
pub fn kick_at_with_rules(shooting: &Shooting, now: u64, book: &rules::RuleBook) -> [f32; 2] {
    let [_, recover, after] = book.weapons.bloom.kick_limit;
    let since = now.saturating_sub(shooting.fired_at);
    let fall = fallen(recover, after as u64, since);
    shooting.kick_mdeg.map(|axis| {
        let axis = degrees(f32::from(axis));
        axis.signum() * (axis.abs() - fall).max(0.0)
    })
}

/// A shot leaves at `now`: the bloom grows and the aim kicks up, and
/// `side` degrees to the side.
pub fn on_shot(shooting: &mut Shooting, tune: &Tune, now: u64, side: f32) {
    on_shot_with_rules(shooting, tune, now, side, &rules::DEFAULTS);
}

/// [`on_shot`] reading a live [`rules::RuleBook`].
pub fn on_shot_with_rules(
    shooting: &mut Shooting,
    tune: &Tune,
    now: u64,
    side: f32,
    book: &rules::RuleBook,
) {
    let most = book.weapons.bloom.kick_limit[0];
    let bloom = (settled(shooting, tune, now) + tune.per_shot).min(tune.max);
    let [pitch, yaw] = kick_at_with_rules(shooting, now, book);
    let kick = [
        (pitch - tune.kick_up).clamp(-most, most),
        (yaw + side).clamp(-most, most),
    ];
    shooting.bloom_mdeg = (bloom * 1000.0).round() as u16;
    shooting.kick_mdeg = kick.map(|axis| (axis * 1000.0).round() as i16);
    shooting.fired_at = now;
}

/// The spread a player's next shot of `blaster` would have at `now`: what
/// the crosshair shows.
pub fn shot_cone(ps: &MotionState, shooting: &Shooting, blaster: Blaster, now: u64) -> f32 {
    shot_cone_with_rules(ps, shooting, blaster, now, &rules::DEFAULTS)
}

/// [`shot_cone`] reading a live [`rules::RuleBook`].
pub fn shot_cone_with_rules(
    ps: &MotionState,
    shooting: &Shooting,
    blaster: Blaster,
    now: u64,
    book: &rules::RuleBook,
) -> f32 {
    let base = crate::combat::weapons::primary_with_rules(blaster, book).spread;
    let bloom = settled(shooting, &tune_with_rules(blaster, book), now);
    cone_with_rules(base, bloom, stance_with_rules(ps, shooting, book), book)
}

/// `(pellet_cone, aim_sway)` in degrees for a shot with `shards` bolts and
/// intrinsic `base_spread`. Single-bolt weapons expand their shot cone
/// directly (`aim_sway == 0`). Multi-pellet weapons (shotgun / flechette)
/// narrow their pellet cone with aim and crouch (`stance.aiming`,
/// `stance.crouched`) and turn any extra spread from hip fire, movement,
/// jumping or bloom into aim-center sway instead.
pub fn shot_spread_and_sway_with_rules(
    ps: &MotionState,
    shooting: &Shooting,
    blaster: Blaster,
    shards: u8,
    base_spread: f32,
    now: u64,
    book: &rules::RuleBook,
) -> (f32, f32) {
    let stance = stance_with_rules(ps, shooting, book);
    let bloom = settled(shooting, &tune_with_rules(blaster, book), now);
    let total = cone_with_rules(
        crate::combat::weapons::primary_with_rules(blaster, book).spread,
        bloom,
        stance,
        book,
    );
    if shards > 1 {
        let [_, aiming, crouched] = book.weapons.bloom.stance;
        let by = |on: bool, factor: f32| if on { factor } else { 1.0 };
        let pellet_cone = base_spread * by(stance.aiming, aiming) * by(stance.crouched, crouched);
        let sway = (total - pellet_cone).max(0.0);
        (pellet_cone, sway)
    } else {
        (total, 0.0)
    }
}

/// A point inside a disc of `radius`, evenly over its area.
pub fn disc(rng: &mut SimRng, radius: f32) -> [f32; 2] {
    let (sin, cos) = math::sin_cos_deg(rng.unit() * 360.0);
    let reach = rng.unit().sqrt() * radius;
    [reach * cos, reach * sin]
}
