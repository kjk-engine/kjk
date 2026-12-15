//! Shared saber-throw state types (`Thrown`, `Flight`) and power predicates
//! (`is_throw`, `level`). Real-time flight physics live in `combat_action::sabers::throw`.

use rules::saber_throw::hits;
use rules::saber_throw::out;
use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::math::Vec3;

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
pub const HOLD_MS: u64 = out::HOLD_MS;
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
