//! Metadata contract between the simulation (`sim`) and combat modes such as
//! `combat_rtwp`.
//!
//! `combat_api` depends only on `sim_core` and `rules`. It contains static mode
//! descriptions, capabilities, component schemas, inputs, settings, and the
//! immutable [`CombatModeRegistry`].

mod caps;
mod mode;
mod registry;

pub use caps::ModeCaps;
pub use mode::{
    BUILTIN_INDEX_BASE, BUILTIN_INDEX_MAX, ModeAnimDriver, ModeComponentSpec, ModeDescription,
    ModeHudSlot, ModeInputKind, ModeInputSpec, ModeSettingKind, ModeSettingSpec, is_builtin_index,
};
pub use registry::{CombatModeRegistry, CombatModeRegistryBuilder, RegisteredMode};
pub use sim_core::ComponentRow;
pub use sim_core::hooks::{
    ComponentLifetime, ComponentPlaces, ComponentSize, ComponentSync, HookKey, SimSettingValue,
};
