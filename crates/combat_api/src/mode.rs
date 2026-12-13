//! The `CombatMode` trait and its static `ModeDescription`.

use mod_abi::ActionCtx;
use mod_abi::sim_v7::{CombatStepCtx, ModeChangeCtx};

use crate::{CombatWorld, ModeCaps};

/// Static identity and capability metadata for a native combat mode.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModeDescription {
    /// Stable mode identifier, such as `"example.turn_based"`.
    pub id: String,
    /// Mode version string, such as `"0.2.0"`.
    pub version: String,
    /// Engine stages the mode replaces and client parts it provides.
    pub caps: ModeCaps,
    /// Whether characters move on the ground only while this mode is active.
    pub ground_nav: bool,
    /// Whether a player can turn this mode on and off during play.
    pub switchable: bool,
}

impl ModeDescription {
    /// Creates a mode description with the given identifier and version.
    pub fn new(id: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            caps: ModeCaps::NONE,
            ground_nav: false,
            switchable: true,
        }
    }

    /// Sets the capabilities this mode replaces or provides.
    pub fn with_caps(mut self, caps: ModeCaps) -> Self {
        self.caps = caps;
        self
    }

    /// Sets whether characters move on the ground only while this mode is
    /// active.
    pub fn with_ground_nav(mut self, ground_nav: bool) -> Self {
        self.ground_nav = ground_nav;
        self
    }

    /// Sets whether a player can switch this mode on and off during play.
    pub fn with_switchable(mut self, switchable: bool) -> Self {
        self.switchable = switchable;
        self
    }
}

/// A native combat mode run by the simulation.
///
/// Each world created in a level gets its own instance from the level's
/// [`crate::CombatModeRegistry`]. State that must survive saves, replays, and
/// rollbacks lives in the mode's component rows accessed through
/// [`CombatWorld`].
pub trait CombatMode: Send + Sync {
    /// Returns the mode's static identity and capabilities.
    fn description(&self) -> ModeDescription;

    /// Runs once per authority tick in the `combat.mod` stage while this mode
    /// is active.
    fn tick(&mut self, ctx: &CombatStepCtx, world: &mut dyn CombatWorld);

    /// Handles one player action directed at this mode, including pause-safe
    /// actions during zero-time steps.
    fn on_action(&mut self, _ctx: &ActionCtx, _payload: &[u8], _world: &mut dyn CombatWorld) {}

    /// Runs on the authority when this mode turns on or off.
    fn on_mode_change(
        &mut self,
        _ctx: &ModeChangeCtx,
        _is_active: bool,
        _world: &mut dyn CombatWorld,
    ) {
    }
}
