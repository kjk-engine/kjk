//! The saber away from the hand (`Thrown`, `Flight`, `level`, `is_throw`, `by_power`).

use rules::saber_throw::back;
use rules::saber_throw::down;
use rules::saber_throw::hits;
use rules::saber_throw::out;
use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::math::{self, Vec3};

/// Where a saber away from the hand is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flight {
    Leaving,
    Out,
    Back,
    Falling,
    Lying,
}

impl Flight {
    #[inline]
    pub fn flies(self) -> bool {
        matches!(self, Flight::Leaving | Flight::Out | Flight::Back)
    }
}

const FLIGHTS: [Flight; 5] = [
    Flight::Leaving,
    Flight::Out,
    Flight::Back,
    Flight::Falling,
    Flight::Lying,
];

/// A saber away from the hand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thrown {
    pub flight: Flight,
    pub at: Vec3,
    pub velocity: Vec3,
    pub since: u64,
    pub aim_at: u64,
    pub hit_until: u64,
    pub level: u8,
}

pub const OUT_SPEED: f32 = out::OUT_SPEED;
pub const AIMED_SPEED: f32 = out::AIMED_SPEED;
pub const RANGE_PER_LEVEL: f32 = out::RANGE_PER_LEVEL;
pub const HOLD_MS: u64 = out::HOLD_MS;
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

#[inline]
pub fn bounce(velocity: Vec3, normal: Vec3) -> Option<Vec3> {
    bounce_with_rules(velocity, normal, &rules::DEFAULTS)
}

#[inline]
pub fn bounce_with_rules(velocity: Vec3, normal: Vec3, book: &rules::RuleBook) -> Option<Vec3> {
    let down = &book.saber_throw.down;
    math::bounce(velocity, normal, down.bounce, down.rest_speed, down.floor)
}

pub const CLEAR_AHEAD: f32 = out::CLEAR_AHEAD;
pub const HALF_SIZE: f32 = hits::HALF_SIZE;

impl Thrown {
    pub const BLANK: Thrown = Thrown {
        flight: Flight::Leaving,
        at: [0.0; 3],
        velocity: [0.0; 3],
        since: 0,
        aim_at: 0,
        hit_until: 0,
        level: 0,
    };

    #[inline]
    pub fn leaving(level: u8, now: u64) -> Thrown {
        Thrown {
            level,
            since: now,
            ..Thrown::BLANK
        }
    }

    #[inline]
    pub fn knocked(at: Vec3, velocity: Vec3, now: u64) -> Thrown {
        Thrown {
            flight: Flight::Falling,
            at,
            velocity,
            since: now,
            ..Thrown::BLANK
        }
    }

    #[inline]
    pub fn flying(&self) -> bool {
        matches!(self.flight, Flight::Leaving | Flight::Out | Flight::Back)
    }

    #[inline]
    pub fn down(&self) -> bool {
        matches!(self.flight, Flight::Falling | Flight::Lying)
    }

    #[inline]
    pub fn reach(&self) -> f32 {
        self.reach_with_rules(&rules::DEFAULTS)
    }

    #[inline]
    pub fn reach_with_rules(&self, book: &rules::RuleBook) -> f32 {
        if self.flight == Flight::Back {
            book.saber_throw.hits.hit_back
        } else {
            book.saber_throw.hits.hit_out
        }
    }

    pub fn home_speed(level: u8, distance: f32) -> f32 {
        Self::home_speed_with_rules(level, distance, &rules::DEFAULTS)
    }

    pub fn home_speed_with_rules(level: u8, distance: f32, book: &rules::RuleBook) -> f32 {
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

    pub fn steer(&mut self, target: Vec3, speed: f32) {
        let mut way = math::sub(target, self.at);
        math::normalize(&mut way);
        self.velocity = math::scale(way, speed);
    }

    pub fn turn_back(&mut self, now: u64) {
        if self.flight == Flight::Out || self.flight == Flight::Leaving {
            self.flight = Flight::Back;
            self.since = now;
            self.aim_at = now;
        }
    }

    pub fn encode(&self, out: &mut Writer) {
        out.u8(self.flight as u8);
        for value in self.at.iter().chain(&self.velocity) {
            out.f32(*value);
        }
        out.u64(self.since);
        out.u64(self.aim_at);
        out.u64(self.hit_until);
        out.u8(self.level);
    }

    pub fn decode(input: &mut ByteReader) -> Result<Thrown, DecodeError> {
        let at = input.at();
        let flight = FLIGHTS
            .get(usize::from(input.u8()?))
            .copied()
            .ok_or(input.invalid("saber flight", at))?;
        let mut values = [0.0f32; 6];
        for value in &mut values {
            *value = input.f32()?;
        }
        Ok(Thrown {
            flight,
            at: [values[0], values[1], values[2]],
            velocity: [values[3], values[4], values[5]],
            since: input.u64()?,
            aim_at: input.u64()?,
            hit_until: input.u64()?,
            level: input.u8()?,
        })
    }
}

#[inline]
pub fn by_power(command: &crate::input::Command) -> bool {
    command.buttons & crate::input::buttons::FORCE_POWER != 0 && is_throw(command.force)
}

#[inline]
pub fn is_throw(row: u16) -> bool {
    use crate::combat::spells::{
        FORCE_POWER_LIGHT_SABER_THROW, FORCE_POWER_LIGHT_SABER_THROW_ADVANCED,
    };
    matches!(
        row,
        FORCE_POWER_LIGHT_SABER_THROW | FORCE_POWER_LIGHT_SABER_THROW_ADVANCED
    )
}

#[inline]
pub fn level<const N: usize>(powers: &crate::combat::sheet::Rows<N>) -> Option<(u8, u16)> {
    if powers.has(4) {
        Some((2, 4))
    } else if powers.has(49) {
        Some((1, 49))
    } else {
        None
    }
}

#[inline]
pub fn blocked_down(defence: u8, level: u8, roll_1_10: i32) -> bool {
    blocked_down_with_rules(defence, level, roll_1_10, &rules::DEFAULTS)
}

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
