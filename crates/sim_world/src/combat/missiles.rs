//! Bolts in flight (`Missile`, `Held`) and the [`Bolt`] ECS component.

use bevy_ecs::prelude::*;
use sim_core::SimId;
use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::combat::grenades::Lob;
use crate::combat::sheet::Weapon;

/// A bolt or lobbed grenade in flight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Missile {
    pub owner: SimId,
    pub weapon: Weapon,
    pub cadence_ms: u32,
    pub share: u16,
    pub base: [f32; 3],
    pub from_ms: u64,
    pub velocity: [f32; 3],
    pub half_size: f32,
    pub blockable: bool,
    pub until_ms: u64,
    pub lob: Option<Lob>,
    pub held: Option<Held>,
    pub scripted: bool,
    pub power: bool,
}

/// ECS component wrapping a [`Missile`] in flight.
#[derive(Component, Clone, Copy)]
pub struct Bolt(pub Missile);

/// A bolt held for its target's grace.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    pub target: SimId,
    pub tick: u64,
    pub wait: u8,
}

impl Held {
    pub const BLANK: Held = Held {
        target: SimId(0),
        tick: 0,
        wait: 0,
    };

    #[inline]
    pub fn until(&self) -> u64 {
        self.tick + u64::from(self.wait)
    }

    #[inline]
    pub fn restamped(self, tick: u64) -> Held {
        Held {
            tick: self.tick.min(tick),
            ..self
        }
    }

    pub fn encode(&self, out: &mut Writer) {
        out.u32(self.target.0);
        out.u64(self.tick);
        out.u8(self.wait);
    }

    pub fn decode(input: &mut ByteReader) -> Result<Held, DecodeError> {
        Ok(Held {
            target: SimId(input.u32()?),
            tick: input.u64()?,
            wait: input.u8()?,
        })
    }
}

impl Missile {
    #[inline]
    pub fn at(&self, ms: u64) -> [f32; 3] {
        if self.held.is_some() {
            return self.base;
        }
        let seconds = ms.saturating_sub(self.from_ms) as f32 / 1000.0;
        let mut at: [f32; 3] =
            std::array::from_fn(|axis| self.base[axis] + self.velocity[axis] * seconds);
        match self.lob {
            Some(lob) if lob.resting => return self.base,
            Some(lob) if !crate::combat::grenades::homing(lob.row) => {
                at[2] -= 0.5 * crate::motion::GRAVITY * seconds * seconds;
            }
            Some(_) => {}
            None => {}
        }
        at
    }

    #[inline]
    pub fn velocity_at(&self, ms: u64) -> [f32; 3] {
        let mut velocity = self.velocity;
        if self
            .lob
            .is_some_and(|lob| !lob.resting && !crate::combat::grenades::homing(lob.row))
        {
            let seconds = ms.saturating_sub(self.from_ms) as f32 / 1000.0;
            velocity[2] -= crate::motion::GRAVITY * seconds;
        }
        velocity
    }

    /// From `now_ms` on it flies `more` faster, in units per second. One that
    /// lies still stays where it is.
    pub fn speed_up(&mut self, more: [f32; 3], now_ms: u64) {
        if self.lob.is_some_and(|lob| lob.resting) {
            return;
        }
        let (at, velocity) = (self.at(now_ms), self.velocity_at(now_ms));
        self.base = at;
        self.velocity = std::array::from_fn(|axis| velocity[axis] + more[axis]);
        self.from_ms = now_ms;
    }
}
