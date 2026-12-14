//! Shared leaf strike helpers re-exported from `sim_world`.
//!
//! The `Stage::CombatStrikes` system lives in `combat_action::strikes`.

pub(super) use sim_world::combat::strikes::punch_reach_with_rules;
pub use sim_world::combat::strikes::{
    BatonSwing, baton_swing, baton_swing_with_rules, finisher_timing, player_punch_apart_m,
    player_punch_reach_m,
};
#[cfg(feature = "probes")]
pub(super) use sim_world::combat::strikes::{beast_in_arc_with_rules, strike_reach};
pub(crate) use sim_world::combat::strikes::{punch_timing_of, strike_reach_with_rules};
pub(crate) use sim_world::{humanoid_space, humanoid_space_with_rules};

#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
pub use probes::{
    baton_probes, blade_taken_probes, bystander_probes, dual_wield_baton_probes, fist_probes,
    hold_probes, probes, sheath_probes,
};
