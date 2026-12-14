//! Active simulation mode state and specifications shared between `sim` and
//! extracted combat mode plugins.

use std::collections::BTreeSet;

use bevy_ecs::prelude::Resource;
use combat_api::ModeCaps;

/// Specification of one simulation mode replacing built-in engine stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SimModeSpec {
    /// Position of the mode in the simulation mode table.
    pub mod_index: u16,
    /// Capabilities that this mode replaces or provides.
    pub caps: ModeCaps,
    /// Whether characters move on the ground only while this mode is active.
    pub ground_nav: bool,
    /// Whether a player can toggle this mode during play.
    pub switchable: bool,
}

impl SimModeSpec {
    /// Whether this mode replaces real-time combat actions.
    #[inline]
    pub fn combat_action(&self) -> bool {
        self.caps.contains(ModeCaps::COMBAT_ACTION)
    }

    /// Whether this mode replaces built-in combat AI targeting and pacing.
    #[inline]
    pub fn combat_ai(&self) -> bool {
        self.caps.contains(ModeCaps::COMBAT_AI)
    }

    /// Whether this mode and `other` share at least one capability flag.
    #[inline]
    pub fn overlaps(&self, other: &SimModeSpec) -> bool {
        !self.caps.common(other.caps).is_empty()
    }
}

/// Mode switch deferred while a blocking state is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingModeSwitch {
    pub mod_index: u16,
    pub active: bool,
}

/// Locomotion style active for characters in the current mode set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LocomotionMode {
    /// Jedi Academy locomotion with jumps, crouches, and combat buttons.
    #[default]
    JaDefault,
    /// Ground-only locomotion with no jumps, crouches, or real-time combat buttons.
    GroundNav,
}

impl LocomotionMode {
    /// Navigation mesh profile matching this locomotion style.
    #[inline]
    pub fn walk_profile(self) -> collision::nav::NavProfile {
        match self {
            LocomotionMode::JaDefault => collision::nav::NavProfile::JaBox,
            LocomotionMode::GroundNav => collision::nav::NavProfile::Walkmesh,
        }
    }
}

/// One mode activation or deactivation recorded during `Stage::ModModeSwitch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeTransition {
    pub mod_index: u16,
    pub is_active: bool,
    pub is_initial: bool,
    pub paused: bool,
}

/// Active switchable modes and aggregated capability flags for the world.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct ActiveSimModes {
    /// Active switchable mode indices in ascending order without duplicates.
    pub active: Vec<u16>,
    /// Monotonic counter incremented on every completed mode switch.
    pub epoch: u32,
    /// Deferred mode switch waiting for a blocking state to end.
    pub pending: Option<PendingModeSwitch>,
    /// Aggregated capabilities replaced or provided by active modes.
    pub caps: ModeCaps,
    pub ground_nav: bool,
    /// Mode indices already notified of activation in this world lifetime.
    pub notified_active: BTreeSet<u16>,
    /// Transitions produced by `Stage::ModModeSwitch` in the current step.
    pub transitions: Vec<ModeTransition>,
}

impl ActiveSimModes {
    /// Creates mode state at tick 0 from snapshot active indices and `specs`.
    pub fn new(active: Vec<u16>, specs: &[SimModeSpec]) -> Self {
        Self::new_at_tick(active, specs, 0)
    }

    /// Creates mode state at `tick`, seeding `notified_active` when `tick > 0`.
    pub fn new_at_tick(active: Vec<u16>, specs: &[SimModeSpec], tick: u64) -> Self {
        Self::from_snapshot(active, 0, None, specs, tick)
    }

    /// Reconstructs mode state from snapshot fields.
    pub fn from_snapshot(
        active: Vec<u16>,
        epoch: u32,
        pending: Option<PendingModeSwitch>,
        specs: &[SimModeSpec],
        tick: u64,
    ) -> Self {
        let mut modes = ActiveSimModes {
            active,
            epoch,
            pending,
            ..ActiveSimModes::default()
        };
        modes.refresh(specs);
        if tick > 0 {
            modes.seed_notified(specs);
        }
        modes
    }

    /// Current mode switch epoch counter.
    #[inline]
    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    /// Pending mode switch waiting for a blocking state to end.
    #[inline]
    pub fn pending(&self) -> Option<PendingModeSwitch> {
        self.pending
    }

    /// Marks every currently active spec in `specs` as already notified.
    pub fn seed_notified(&mut self, specs: &[SimModeSpec]) {
        self.notified_active.clear();
        for spec in specs {
            if !spec.switchable || self.active.binary_search(&spec.mod_index).is_ok() {
                self.notified_active.insert(spec.mod_index);
            }
        }
    }

    /// Recomputes aggregated capabilities and `ground_nav` from `specs`.
    pub fn refresh(&mut self, specs: &[SimModeSpec]) {
        let (mut caps, mut ground_nav) = (ModeCaps::NONE, false);
        for spec in specs.iter().filter(|spec| self.spec_active(spec)) {
            caps |= spec.caps;
            ground_nav |= spec.ground_nav;
        }
        self.caps = caps;
        self.ground_nav = ground_nav;
    }

    /// Whether `spec` is active.
    #[inline]
    pub fn spec_active(&self, spec: &SimModeSpec) -> bool {
        !spec.switchable || self.active.binary_search(&spec.mod_index).is_ok()
    }

    /// Active switchable mode indices in ascending order.
    #[inline]
    pub fn active(&self) -> &[u16] {
        &self.active
    }

    /// Whether switchable mode `mod_index` is turned on.
    #[inline]
    pub fn is_mode_active(&self, mod_index: u16) -> bool {
        self.active.binary_search(&mod_index).is_ok()
    }

    /// Whether `spec` is active (always true when not switchable).
    #[inline]
    pub fn is_spec_active(&self, spec: &SimModeSpec) -> bool {
        self.spec_active(spec)
    }

    /// Whether an active mode replaces the named stage.
    #[inline]
    pub fn stage_replaced(&self, stage: &str) -> bool {
        ModeCaps::named(stage).is_some_and(|caps| self.caps.contains(caps))
    }

    /// Whether an active mode replaces or provides `capability`.
    #[inline]
    pub fn replaced(&self, capability: ModeCaps) -> bool {
        self.caps.contains(capability)
    }

    /// Whether an active mode replaces `capability` when `held` indicates a
    /// world-holding conversation.
    #[inline]
    pub fn replaced_now(&self, capability: ModeCaps, held: bool) -> bool {
        self.replaced(capability) && !held
    }

    /// Whether an active mode replaces real-time combat actions.
    #[inline]
    pub fn combat_action_replaced(&self) -> bool {
        self.replaced(ModeCaps::COMBAT_ACTION)
    }

    /// Whether an active mode replaces built-in combat AI.
    #[inline]
    pub fn combat_ai_replaced(&self) -> bool {
        self.replaced(ModeCaps::COMBAT_AI)
    }

    /// Whether an active mode replaces real-time combat actions while `held` is false.
    #[inline]
    pub fn combat_action_replaced_now(&self, held: bool) -> bool {
        self.replaced_now(ModeCaps::COMBAT_ACTION, held)
    }

    /// Whether an active mode replaces built-in combat AI while `held` is false.
    #[inline]
    pub fn combat_ai_replaced_now(&self, held: bool) -> bool {
        self.replaced_now(ModeCaps::COMBAT_AI, held)
    }

    /// Active locomotion style.
    #[inline]
    pub fn locomotion_mode(&self) -> LocomotionMode {
        if self.ground_nav {
            LocomotionMode::GroundNav
        } else {
            LocomotionMode::JaDefault
        }
    }

    /// Whether ground-only navigation is active.
    #[inline]
    pub fn ground_nav(&self) -> bool {
        self.ground_nav
    }

    /// Toggles `spec` on or off, disabling any overlapping switchable modes.
    pub fn set(&mut self, spec: &SimModeSpec, on: bool, specs: &[SimModeSpec]) {
        if on {
            self.active.retain(|&index| {
                index == spec.mod_index
                    || !specs.iter().any(|other| {
                        other.mod_index == index && other.switchable && other.overlaps(spec)
                    })
            });
            if let Err(at) = self.active.binary_search(&spec.mod_index) {
                self.active.insert(at, spec.mod_index);
            }
        } else if let Ok(at) = self.active.binary_search(&spec.mod_index) {
            self.active.remove(at);
        }
    }
}
