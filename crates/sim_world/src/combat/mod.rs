//! Shared combat data types and deterministic leaf helpers below `sim`.

pub mod bar;
pub mod damage;
pub mod gear;
pub mod grenades;
pub mod hits;
pub mod items;
pub mod missiles;
pub mod passive;
pub mod picks;
pub mod sheet;
pub mod specials;
pub mod spells;

pub use damage::{
    Assessed, Blow, FriendlyFire, Outcome, PreResolved, Relation, Resolved, Second, Source, Taken,
    Visual,
};
pub use hits::{Bash, Battering, Hit, Hits, Struck};
pub use missiles::{Bolt, Held, Missile};
pub use sheet::{Delivery, PlayerSheet, Sheet, Weapon};

/// KOTOR's combat round (ms): a creature's attacks, its AI's turn
/// (`OnEndCombatRound`) and a scene's blow (`CutsceneAttack`, landing at its
/// half) all keep it.
pub const ROUND_MS: u64 = rules::combat::timing::ROUND_MS;

/// How long a character counts as in combat after it attacks or is hit
/// (ms): reone's deactivation delay after its last round.
pub const COMBAT_MS: u64 = rules::combat::timing::COMBAT_MS;

/// What a player's weapon swap takes of a fight (ms).
pub const SWAP_MS: i32 = rules::combat::timing::SWAP_MS;

/// A d20 roll against a DC as KOTOR's d20 rules make it: a natural 20 always
/// succeeds, a natural 1 always fails, else `d20` + `bonus` >= `dc`.
#[inline]
pub fn check(d20: i32, bonus: i32, dc: i32) -> bool {
    match d20 {
        20 => true,
        1 => false,
        _ => d20 + bonus >= dc,
    }
}
