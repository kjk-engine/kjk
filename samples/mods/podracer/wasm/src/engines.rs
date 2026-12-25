//! The two engines of the racer. What they are doing is all that the racer keeps from one tick to
//! the next.

use mod_abi::vehicle::HANDLING_STATE_BYTES;

use crate::math::clamp;

/// How much more power the outer engine gets in a turn, and how much less the inner one.
pub const TRIM: f32 = 0.35;
/// An engine that went out starts again at this share of its heat.
const COLD_ENOUGH: f32 = 0.5;
/// How much faster the outer engine gets hot in a turn.
const HOT_TURN: f32 = 0.5;

/// What an engine does now.
#[derive(Clone, Copy, Default)]
pub struct Engine {
    /// From 0 to 1.
    pub power: f32,
    /// From 0 to 1. At 1 the engine goes out.
    pub heat: f32,
    /// It was too hot and has not cooled down yet.
    pub is_out: bool,
}

/// The left engine and the right one.
#[derive(Clone, Copy, Default)]
pub struct Engines(pub [Engine; 2]);

/// What the pilot wants, and the numbers of the engines.
pub struct Order {
    /// From 0 to 1.
    pub throttle: f32,
    /// From -1 for a turn to the right to 1 for a turn to the left.
    pub steer: f32,
    pub is_boosting: bool,
    pub spool_s: f32,
    pub heat_s: f32,
    pub cool_s: f32,
}

/// The bytes of one engine: its power, its heat, and whether it is out.
const BYTES: usize = 12;

impl Engines {
    /// Reads what [`Engines::write`] wrote. A new racer has only zeros there, and its engines are
    /// cold and stand still.
    pub fn read(state: &[u8; HANDLING_STATE_BYTES]) -> Self {
        let number = |at: usize| {
            f32::from_le_bytes([state[at], state[at + 1], state[at + 2], state[at + 3]])
        };
        Self([0, BYTES].map(|at| Engine {
            power: number(at),
            heat: number(at + 4),
            is_out: state[at + 8] != 0,
        }))
    }

    pub fn write(&self) -> [u8; HANDLING_STATE_BYTES] {
        let mut state = [0; HANDLING_STATE_BYTES];
        for (bytes, engine) in state.chunks_exact_mut(BYTES).zip(&self.0) {
            bytes[..4].copy_from_slice(&engine.power.to_le_bytes());
            bytes[4..8].copy_from_slice(&engine.heat.to_le_bytes());
            bytes[8] = u8::from(engine.is_out);
        }
        state
    }

    /// Goes on for `dt` seconds.
    pub fn run(&mut self, order: &Order, dt: f32) {
        // The right engine is the outer one in a turn to the left.
        for (engine, outer) in self.0.iter_mut().zip([-order.steer, order.steer]) {
            let heating = if order.is_boosting && !engine.is_out {
                engine.power * (1.0 + HOT_TURN * clamp(outer, 0.0, 1.0)) / order.heat_s
            } else {
                -1.0 / order.cool_s
            };
            engine.heat = clamp(engine.heat + heating * dt, 0.0, 1.0);
            engine.is_out = if engine.is_out {
                engine.heat > COLD_ENOUGH
            } else {
                engine.heat >= 1.0
            };
            let wanted = if engine.is_out {
                0.0
            } else {
                clamp(order.throttle + TRIM * outer, 0.0, 1.0)
            };
            let step = dt / order.spool_s;
            engine.power += clamp(wanted - engine.power, -step, step);
        }
    }

    /// The power of both engines together, from 0 to 1.
    pub fn power(&self) -> f32 {
        (self.0[0].power + self.0[1].power) * 0.5
    }

    /// How hard the engines turn the racer, from -1 for the right to 1 for the left. With one
    /// engine out the racer pulls to its side, and the pilot can only just hold against it.
    pub fn turn(&self, steer: f32) -> f32 {
        let [left, right] = &self.0;
        match (left.is_out, right.is_out) {
            (true, false) => clamp(0.6 * steer + 0.4, -1.0, 1.0),
            (false, true) => clamp(0.6 * steer - 0.4, -1.0, 1.0),
            _ => clamp((right.power - left.power) / TRIM, -1.0, 1.0),
        }
    }
}
