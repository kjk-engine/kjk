//! Shared leaf grapple helpers re-exported from `sim_world`.
//!
//! The `Stage::CombatGrapples` system and mode-switch cleanup live in
//! `combat_action::grapples`.

pub(crate) use sim_world::combat::grab::keyed_finisher;
pub(super) use sim_world::combat::grab::{behind, blade_ready, health_vs};
#[cfg(feature = "probes")]
pub(crate) use sim_world::combat::grab::{gap_units, level_within};
