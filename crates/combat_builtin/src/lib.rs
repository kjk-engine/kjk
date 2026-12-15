//! The single list of built-in stage plugins and native combat modes compiled
//! into this build.
//!
//! `launcher`, `approved_tests`, Studio, and the save editor call
//! [`stage_plugins`] and [`combat_modes`] instead of listing combat crates
//! directly. This crate depends only on `combat_api`, `sim_world`, and the
//! optional combat crates (`combat_action`, `combat_rtwp`).

use std::sync::{Arc, OnceLock};

use combat_api::CombatModeRegistry;
use sim_world::StagePlugin;

/// Built-in mode identifier recorded in co-op credentials and replays when
/// real-time combat (`combat-action`) is compiled in.
#[cfg(feature = "combat-action")]
pub const ACTION_MODE_ID: &str = "combat-action";

/// Built-in mode version recorded alongside [`ACTION_MODE_ID`].
#[cfg(feature = "combat-action")]
pub const ACTION_MODE_VERSION: &str = "1.0.0";

/// Built-in marker identifier recorded in co-op credentials and replays when
/// Classic mode is built without real-time combat (`combat-action` off), so a
/// default build refuses a fixed-Classic recording or peer cleanly.
#[cfg(all(not(feature = "combat-action"), feature = "combat-rtwp"))]
pub const CLASSIC_FIXED_MODE_ID: &str = "combat-rtwp-fixed";

/// Built-in marker version recorded alongside [`CLASSIC_FIXED_MODE_ID`].
#[cfg(all(not(feature = "combat-action"), feature = "combat-rtwp"))]
pub const CLASSIC_FIXED_MODE_VERSION: &str = "1.0.0";

/// Returns the cached list of built-in stage plugins compiled into this build.
///
/// Every call returns a clone of the same [`Arc`], avoiding repeated plugin
/// allocations across world builds.
pub fn stage_plugins() -> Arc<[Arc<dyn StagePlugin>]> {
    static PLUGINS: OnceLock<Arc<[Arc<dyn StagePlugin>]>> = OnceLock::new();
    Arc::clone(PLUGINS.get_or_init(|| {
        let plugins: Vec<Arc<dyn StagePlugin>> = vec![
            #[cfg(feature = "combat-action")]
            Arc::new(combat_action::CombatActionPlugin),
            #[cfg(feature = "combat-rtwp")]
            Arc::new(combat_rtwp::ClassicCombatPlugin),
        ];
        Arc::from(plugins)
    }))
}

/// Returns the cached registry of built-in native combat modes compiled into
/// this build.
///
/// When `combat-action` is off, the Classic mode is registered with
/// `switchable = false` so the simulation treats it as permanently active, and
/// [`CLASSIC_FIXED_MODE_ID`] is recorded alongside it for replay and co-op
/// handshake checks.
pub fn combat_modes() -> CombatModeRegistry {
    static MODES: OnceLock<CombatModeRegistry> = OnceLock::new();
    MODES
        .get_or_init(|| {
            #[allow(unused_mut)]
            let mut builder = CombatModeRegistry::builder();
            #[cfg(feature = "combat-action")]
            {
                builder.record_builtin_version(ACTION_MODE_ID, ACTION_MODE_VERSION);
            }
            #[cfg(all(not(feature = "combat-action"), feature = "combat-rtwp"))]
            {
                builder.record_builtin_version(CLASSIC_FIXED_MODE_ID, CLASSIC_FIXED_MODE_VERSION);
            }
            #[cfg(feature = "combat-rtwp")]
            {
                let desc =
                    combat_rtwp::description().with_switchable(cfg!(feature = "combat-action"));
                let _ = builder.register_builtin(combat_rtwp::MOD_INDEX, desc);
            }
            builder.build()
        })
        .clone()
}
