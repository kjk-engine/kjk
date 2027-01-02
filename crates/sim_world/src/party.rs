//! Party pause and exit ready-check resources shared between `sim` and
//! extracted combat crates.

use bevy_ecs::prelude::Resource;
use sim_core::SimId;
use sim_core::campaign::PauseRule;
use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::input::Seat;

/// Party-wide exit ready check stored in snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyCheck {
    pub module: String,
    pub tag: String,
    pub via: SimId,
    pub asked_by: Seat,
    pub ready: u64,
    pub since_ms: u64,
}

impl ReadyCheck {
    pub fn encode(&self, out: &mut Writer) {
        out.string(&self.module);
        out.string(&self.tag);
        out.u32(self.via.0);
        out.u8(self.asked_by.0);
        out.u64(self.ready);
        out.u64(self.since_ms);
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<ReadyCheck, DecodeError> {
        Ok(ReadyCheck {
            module: input.string()?,
            tag: input.string()?,
            via: SimId(input.u32()?),
            asked_by: Seat(input.u8()?),
            ready: input.u64()?,
            since_ms: input.u64()?,
        })
    }
}

/// Who can pause the game, as the project decides. The server asks before a player's pause
/// reaches the simulation, so only the pauses of mods look here.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pauses(pub PauseRule);

impl Pauses {
    /// Whether a mod can pause the game. A mod pauses it in the name of the host.
    pub fn of_mods(self) -> bool {
        self.0 != PauseRule::Nobody
    }
}

/// Active pause seat, exit ready check, and zero-time step marker.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct PartyState {
    pub paused_by: Option<Seat>,
    pub ready: Option<ReadyCheck>,
    /// True during a zero-time step executed while the party is paused.
    pub zero_dt: bool,
}
