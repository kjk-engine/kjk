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
