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

/// Returns the cached list of built-in stage plugins compiled into this build.
///
/// Every call returns a clone of the same [`Arc`], so `Level::same_stage_plugins`
/// treats repeated registrations as identical.
pub fn stage_plugins() -> Arc<[Arc<dyn StagePlugin>]> {
    static PLUGINS: OnceLock<Arc<[Arc<dyn StagePlugin>]>> = OnceLock::new();
    Arc::clone(PLUGINS.get_or_init(|| {
        #[allow(unused_mut)]
        let mut plugins: Vec<Arc<dyn StagePlugin>> = Vec::new();
        #[cfg(feature = "combat-action")]
        plugins.push(Arc::new(combat_action::CombatActionPlugin));
        Arc::from(plugins)
    }))
}

/// Returns the cached registry of built-in native combat modes compiled into
/// this build.
///
/// When `combat-action` is off, the Classic mode is registered with
/// `switchable = false` so the simulation treats it as permanently active.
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
            #[cfg(feature = "combat-rtwp")]
            {
                let switchable = cfg!(feature = "combat-action");
                let _ = builder.register_builtin_with_rules(combat_rtwp::MOD_INDEX, move |book| {
                    Box::new(
                        combat_rtwp::ClassicMode::from_rule_book(book).with_switchable(switchable),
                    )
                });
            }
            builder.build()
        })
        .clone()
}
