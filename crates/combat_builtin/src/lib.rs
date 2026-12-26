//! The single list of built-in stage plugins and native combat modes compiled
//! into this build.
//!
//! `kjk` adds them to its engine with [`register`]. `approved_tests`, Studio, and
//! the save editor call [`stage_plugins`] and [`combat_modes`] instead of listing
//! combat crates directly. This crate depends only on `combat_api`, `sim_world`, and the
//! optional combat crates (`combat_action`, `combat_rtwp`).

use std::sync::{Arc, OnceLock};

use combat_api::CombatModeRegistry;
use sim_world::{Engine, EngineBuilder, EngineError, NativePlugin, SimPlugin};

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

/// The name of this crate in an engine.
pub const OWNER: &str = "kjk.combat";

/// Adds the combat of kjk to an engine: the stage plugins and the combat modes
/// compiled into this build.
///
/// When `combat-action` is off, the Classic mode is registered with
/// `switchable = false` so the simulation treats it as permanently active, and
/// `CLASSIC_FIXED_MODE_ID` is recorded alongside it for replay and co-op
/// handshake checks.
pub fn register(engine: &mut EngineBuilder) -> Result<(), EngineError> {
    engine.plugin(NativePlugin {
        id: OWNER,
        version: "1.0.0",
        several_cells: true,
    })?;
    #[cfg(feature = "combat-action")]
    {
        engine.stages(Arc::new(combat_action::CombatActionPlugin));
        engine.combat_version(ACTION_MODE_ID, ACTION_MODE_VERSION);
    }
    #[cfg(all(not(feature = "combat-action"), feature = "combat-rtwp"))]
    engine.combat_version(CLASSIC_FIXED_MODE_ID, CLASSIC_FIXED_MODE_VERSION);
    #[cfg(feature = "combat-rtwp")]
    {
        engine.stages(Arc::new(combat_rtwp::ClassicCombatPlugin));
        let mode = combat_rtwp::description().with_switchable(cfg!(feature = "combat-action"));
        engine.combat_mode(combat_rtwp::MOD_INDEX, mode)?;
    }
    Ok(())
}

/// An engine with nothing but the combat of kjk, made once.
fn combat_only() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut engine = EngineBuilder::new();
        // An empty engine has nothing of the same name yet.
        let _ = register(&mut engine);
        engine.build()
    })
}

/// Returns the built-in stage plugins compiled into this build. Every call
/// returns a clone of the same [`Arc`].
pub fn stage_plugins() -> Arc<[Arc<dyn SimPlugin>]> {
    combat_only().stages()
}

/// Returns the registry of built-in native combat modes compiled into this
/// build.
pub fn combat_modes() -> CombatModeRegistry {
    combat_only().combat_modes().clone()
}
