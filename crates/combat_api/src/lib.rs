//! Contract between the simulation (`sim`) and native combat modes such as
//! `combat_rtwp`.
//!
//! `combat_api` depends only on `sim_core`, `rules`, and `mod_abi`, so neither
//! the simulation nor a native combat mode depends on the other.

mod caps;
mod mode;
mod registry;
mod world;

pub use caps::ModeCaps;
pub use mod_abi::ActionCtx;
pub use mod_abi::sim_v7::{
    CombatSheetView, CombatStepCtx, CombatantEntry, ConsumableEntry, ModeChangeCtx,
    RoundAnimResult, ScriptQueueHead, SimActorSummary,
};
pub use mode::{
    BUILTIN_INDEX_BASE, BUILTIN_INDEX_MAX, CombatMode, ModeAnimDriver, ModeComponentSpec,
    ModeDescription, ModeHudSlot, ModeInputKind, ModeInputSpec, ModeSettingKind, ModeSettingSpec,
    UseItemRequest, is_builtin_index,
};
pub use registry::{CombatModeRegistry, CombatModeRegistryBuilder, RegisteredMode};
pub use sim_core::ComponentRow;
pub use sim_core::hooks::{
    ComponentLifetime, ComponentSize, ComponentSync, HookKey, SimSettingValue, ValidatedSimCmd,
};
pub use world::{CombatWorld, CombatWorldExt};
