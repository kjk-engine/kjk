//! Gunner AI pacing state carried on [`crate::combat::ai::Mind`].

use crate::math::Vec3;

/// A gunner's timers (sim ms each ends at), aim and spot.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Troop {
    pub rated: u32,
    pub aim: i8,
    pub aim_at: u64,
    pub sight_check_at: u64,
    pub spot: Option<Vec3>,
    pub shot_at: u64,
    pub burst: u8,
    pub pace_ms: u32,
    pub sees: bool,
}

/// A creature shot's spread in degrees each way on pitch and yaw at `aim`.
#[inline]
pub fn spread(aim: i8) -> f32 {
    spread_with_rules(aim, &rules::DEFAULTS)
}

/// [`spread`] reading a live [`rules::RuleBook`].
#[inline]
pub fn spread_with_rules(aim: i8, book: &rules::RuleBook) -> f32 {
    let s = &book.ai.gunners.spread;
    (s.base + f32::from(s.par - aim) * s.per_aim).max(s.floor)
}
