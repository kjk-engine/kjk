//! What a living area's residents (`crates/living`) say to players and are
//! told by them. No script knows a resident, but the conversation it begins
//! runs its own scripts for it, so that a player can pay it or talk it round.

use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use sim_core::SimId;

/// A resident begins the conversation `dialog` with a player's character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hail {
    pub by: SimId,
    pub whom: SimId,
    pub dialog: String,
}

/// A resident says one entry of the conversation `dialog` in passing, over
/// its head and with its own voice if that is recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Say {
    pub by: SimId,
    pub dialog: String,
    pub entry: u32,
}

/// Every level that residents live in has one (`sim`'s `residents::await_all`).
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct Parley {
    /// Those who begin a conversation in the next step of the scripts.
    pub hails: Vec<Hail>,
    /// Those who say something in passing in it.
    pub says: Vec<Say>,
    /// What came of each resident's last conversation: the local booleans
    /// that its scripts set on it (`a_local_set`), one bit each.
    pub answers: BTreeMap<u32, u64>,
}
