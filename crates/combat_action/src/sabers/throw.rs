//! Real-time saber throw flight rules (`combat.sabers`).
//!
//! Shared throw state types (`Flight`, `Thrown`) and query helpers (`is_throw`,
//! `level`) remain in [`sim_world::saber::throw`].

use rules::saber_throw::{back, down, hits, out};
use sim_world::input::{Command, buttons};
use sim_world::math::{self, Vec3};

pub use sim_world::saber::throw::{
    Flight, HALF_SIZE, HOLD_MS, OUT_SPEED, Thrown, is_throw, level,
};

pub const AIMED_SPEED: f32 = out::AIMED_SPEED;
pub const RANGE_PER_LEVEL: f32 = out::RANGE_PER_LEVEL;
pub const MAX_OUT_MS: u64 = out::MAX_OUT_MS;
pub const AIM_L2_MS: u64 = out::AIM_L2_MS;
pub const AIM_L3_MS: u64 = out::AIM_L3_MS;
pub const AIM_BACK_MS: u64 = back::AIM_BACK_MS;
pub const CATCH: f32 = back::CATCH;
pub const CATCH_MS: i32 = back::CATCH_MS;
pub const HIT_OUT: f32 = hits::HIT_OUT;
pub const HIT_BACK: f32 = hits::HIT_BACK;
pub const HIT_EVERY_MS: u64 = hits::HIT_EVERY_MS;
pub const CADENCE_MS: u32 = hits::CADENCE_MS;
pub const RETRIEVE_MS: u64 = down::RETRIEVE_MS;
pub const AUTO_RETURN_MS: u64 = down::AUTO_RETURN_MS;
pub const KNOCKED_SPEED: f32 = down::KNOCKED_SPEED;
pub const GRAVITY: f32 = down::GRAVITY;
pub const CLEAR_AHEAD: f32 = out::CLEAR_AHEAD;

/// Computes the bounce velocity off a wall or floor normal under default rules.
#[inline]
pub fn bounce(velocity: Vec3, normal: Vec3) -> Option<Vec3> {
    bounce_with_rules(velocity, normal, &rules::DEFAULTS)
}

/// Computes the bounce velocity off a wall or floor normal under `book`.
#[inline]
pub fn bounce_with_rules(velocity: Vec3, normal: Vec3, book: &rules::RuleBook) -> Option<Vec3> {
    let down = &book.saber_throw.down;
    math::bounce(velocity, normal, down.bounce, down.rest_speed, down.floor)
}

/// Returns whether `command` presses a saber throw Force power.
#[inline]
pub fn by_power(command: &Command) -> bool {
    command.buttons & buttons::FORCE_POWER != 0 && is_throw(command.force)
}

/// Returns whether a blocked thrown saber is knocked down under default rules.
#[inline]
pub fn blocked_down(defence: u8, level: u8, roll_1_10: i32) -> bool {
    blocked_down_with_rules(defence, level, roll_1_10, &rules::DEFAULTS)
}

/// Returns whether a blocked thrown saber is knocked down under `book`.
#[inline]
pub fn blocked_down_with_rules(
    defence: u8,
    level: u8,
    roll_1_10: i32,
    book: &rules::RuleBook,
) -> bool {
    match defence.cmp(&level) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Equal => roll_1_10 <= book.saber_throw.hits.knock_odds,
        std::cmp::Ordering::Less => false,
    }
}

/// Real-time flight methods on [`Thrown`].
pub trait ThrownActionExt {
    fn reach(&self) -> f32;
    fn reach_with_rules(&self, book: &rules::RuleBook) -> f32;
    fn home_speed(level: u8, distance: f32) -> f32;
    fn home_speed_with_rules(level: u8, distance: f32, book: &rules::RuleBook) -> f32;
    fn steer(&mut self, target: Vec3, speed: f32);
    fn turn_back(&mut self, now: u64);
}

impl ThrownActionExt for Thrown {
    #[inline]
    fn reach(&self) -> f32 {
        self.reach_with_rules(&rules::DEFAULTS)
    }

    #[inline]
    fn reach_with_rules(&self, book: &rules::RuleBook) -> f32 {
        if self.flight == Flight::Back {
            book.saber_throw.hits.hit_back
        } else {
            book.saber_throw.hits.hit_out
        }
    }

    #[inline]
    fn home_speed(level: u8, distance: f32) -> f32 {
        Self::home_speed_with_rules(level, distance, &rules::DEFAULTS)
    }

    #[inline]
    fn home_speed_with_rules(level: u8, distance: f32, book: &rules::RuleBook) -> f32 {
        let back = &book.saber_throw.back;
        let base = if level >= 3 {
            back.home_speed[1]
        } else {
            back.home_speed[0]
        };
        let slowdown = back
            .slower_within
            .iter()
            .zip(back.slower)
            .find(|&(&within, _)| distance < within)
            .map_or(0.0, |(_, slower)| slower);
        base - slowdown
    }

    #[inline]
    fn steer(&mut self, target: Vec3, speed: f32) {
        let mut way = math::sub(target, self.at);
        math::normalize(&mut way);
        self.velocity = math::scale(way, speed);
    }

    #[inline]
    fn turn_back(&mut self, now: u64) {
        if self.flight == Flight::Out || self.flight == Flight::Leaving {
            self.flight = Flight::Back;
            self.since = now;
            self.aim_at = now;
        }
    }
}
