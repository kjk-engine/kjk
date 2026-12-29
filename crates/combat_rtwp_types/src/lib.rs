//! Shared identity, component row layouts, and action encodings for Classic
//! KOTOR combat.
//!
//! Both `combat_rtwp` and `game` depend on this crate so edits to Classic
//! combat rules do not rebuild `game`. This crate depends only on `sim_core`.

pub mod actions;
pub mod rows;

pub use actions::{
    CLICK_MOVE_LEN, ClassicAction, QUEUE_PUSH_LEN, QueuePush, SET_TARGET_LEN, USE_CONSUMABLE_LEN,
    USE_FEAT_LEN, USE_POWER_LEN, UseConsumable, UseFeat, UsePower, tag, use_consumable_flags,
    view_tag,
};
pub use rows::{
    ACTOR_BYTES, ACTOR_BYTES_V1, ACTOR_BYTES_V3, ACTOR_BYTES_V4, ActorRowBytes, ActorState, Blow,
    COMP_ACTOR, COMP_ACTOR_ID, COMP_HUD, COMP_HUD_ID, COMP_PARTY, COMP_PARTY_ID, HUD_BYTES,
    HudSync, MOST_BLOWS, PARTY_BYTES, PartyMemory, PendingItem, QUEUE_SLOTS, Slot, blow_bits,
    flags, hud_flags, kind, rebase_actor_row, slot_flags, to_dm,
};

/// Stable mode identifier for Classic KOTOR combat.
pub const MOD_ID: &str = "kjk.kotor.classic_rtwp";

/// First index in the reserved built-in combat mode range at the top of `u16`.
///
/// Built-in modes occupy `0xFF00..=0xFFFE` so they never collide with profile
/// mod indices starting at 0, while `u16::MAX` remains the sentinel for no
/// simulation mod index.
pub const BUILTIN_INDEX_BASE: u16 = 0xFF00;

/// Reserved mode index for the built-in Classic KOTOR combat mode.
pub const MOD_INDEX: u16 = BUILTIN_INDEX_BASE;
