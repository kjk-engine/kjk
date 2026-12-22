//! Player blaster bloom and kick updates (`data/rules/weapons.toml`).
//!
//! Read-only crosshair and stance helpers live in [`sim_world::combat::bloom`]
//! and are re-exported here. This module adds shot-time bloom mutation,
//! multi-pellet sway calculation, and uniform disc sampling.

use sim_core::math::DetFloat as _;
pub use sim_world::combat::bloom::*;

use sim_core::rng::SimRng;
use sim_world::combat::sheet::Blaster;
use sim_world::combat::specials::Shooting;
use sim_world::combat::weapons;
use sim_world::math;
use sim_world::motion::MotionState;

/// Records a shot leaving at `now`, increasing bloom and applying vertical
/// and horizontal recoil kick using the default rulebook.
#[inline]
pub fn on_shot(shooting: &mut Shooting, tune: &Tune, now: u64, side: f32) {
    on_shot_with_rules(shooting, tune, now, side, &rules::DEFAULTS);
}

/// [`on_shot`] reading a live [`rules::RuleBook`].
#[inline]
pub fn on_shot_with_rules(
    shooting: &mut Shooting,
    tune: &Tune,
    now: u64,
    side: f32,
    book: &rules::RuleBook,
) {
    let most = book.weapons.bloom.kick_limit[0];
    let bloom = (settled(shooting, tune, now) + tune.per_shot).fmin(tune.max);
    let [pitch, yaw] = kick_at_with_rules(shooting, now, book);
    let kick = [
        (pitch - tune.kick_up).clamp(-most, most),
        (yaw + side).clamp(-most, most),
    ];
    shooting.bloom_mdeg = (bloom * 1000.0).round() as u16;
    shooting.kick_mdeg = kick.map(|axis| (axis * 1000.0).round() as i16);
    shooting.fired_at = now;
}

/// Returns `(pellet_cone, aim_sway)` in degrees for a shot with `shards`
/// bolts and intrinsic `base_spread`. Single-bolt weapons expand their shot
/// cone directly with zero sway. Multi-pellet weapons narrow their pellet cone
/// with aim and crouch and turn extra spread from hip fire, movement, jumping,
/// or bloom into aim-center sway instead.
#[inline]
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
        weapons::primary_with_rules(blaster, book).spread,
        bloom,
        stance,
        book,
    );
    if shards > 1 {
        let [_, aiming, crouched] = book.weapons.bloom.stance;
        let by = |on: bool, factor: f32| if on { factor } else { 1.0 };
        let pellet_cone = base_spread * by(stance.aiming, aiming) * by(stance.crouched, crouched);
        let sway = (total - pellet_cone).fmax(0.0);
        (pellet_cone, sway)
    } else {
        (total, 0.0)
    }
}

/// Samples a point uniformly over the area of a disc with `radius`.
#[inline]
pub fn disc(rng: &mut SimRng, radius: f32) -> [f32; 2] {
    let (sin, cos) = math::sin_cos_deg(rng.unit() * 360.0);
    let reach = rng.unit().sqrt() * radius;
    [reach * cos, reach * sin]
}
