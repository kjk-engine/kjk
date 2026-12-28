//! Shared leaf strike helpers re-exported from `sim_world`.
//!
//! The `Stage::CombatStrikes` system lives in `combat_action::strikes`.

pub(super) use sim_world::combat::strikes::punch_reach_with_rules;
pub(crate) use sim_world::combat::strikes::strike_reach_with_rules;
pub use sim_world::combat::strikes::{
    BatonSwing, baton_swing, finisher_timing, player_punch_apart_m, player_punch_reach_m,
};
pub(crate) use sim_world::{humanoid_space, humanoid_space_with_rules};
