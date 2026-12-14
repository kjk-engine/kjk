//! Built-in Classic KOTOR combat HUD layout patches and design tokens
//! compiled into `game_rtwp_hud` when the `combat-rtwp` feature is enabled.
//!
//! Handed to `ui::assets::GuiAssets` whenever the running build registers the
//! Classic combat mode, so the Classic HUD works without a profile overlay while
//! leaving the real-time HUD unchanged.

use ui::assets::BuiltinUiLayer;

/// KOTOR 1 `mipc28x6` layout patch (4-slot action bar, no weapon swap button).
pub const MIPC28X6_K1_TOML: &str = include_str!("ui_data/mipc28x6_k1.toml");

/// KOTOR 2 (TSL) `mipc28x6` layout patch (6-slot action bar and weapon swap).
pub const MIPC28X6_TSL_TOML: &str = include_str!("ui_data/mipc28x6_tsl.toml");

/// Classic HUD design tokens (`color.rtwp.round`, `color.rtwp.hostile`).
pub const TOKENS_JSON: &str = include_str!("ui_data/tokens.json");

/// Builds the [`BuiltinUiLayer`] for Classic KOTOR combat.
pub fn builtin_ui_layer() -> BuiltinUiLayer {
    BuiltinUiLayer {
        mod_id: combat_rtwp_types::MOD_ID.to_string(),
        tokens_json: Some(TOKENS_JSON),
        layout_patches: vec![("mipc28x6", MIPC28X6_K1_TOML, MIPC28X6_TSL_TOML)],
    }
}
