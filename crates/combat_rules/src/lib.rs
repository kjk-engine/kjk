//! Shared KOTOR combat rules used by both real-time combat (`sim`) and Classic
//! combat (`combat_rtwp`).
//!
//! Where both modes compute the same rule, one implementation lives here.
//! Where Classic combat and real-time combat differ, both versions live side
//! by side with explicit names so each caller preserves its exact behaviour.

pub mod combat_feats;
pub mod deflect;
pub mod forms;
pub mod rows;
pub mod sneak;
