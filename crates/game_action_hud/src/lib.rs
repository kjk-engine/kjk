//! Real-time action combat views and HUD plugins for `kjk`.
//!
//! `game` never depends on this crate. `launcher` adds [`ActionHudPlugin`] when
//! the `combat-action` Cargo feature is enabled.

use bevy::prelude::*;

pub mod aim_fx;
pub mod block_reticle_view;
pub mod block_verdict;
pub mod duel_view;
pub mod hitmarker_view;
pub mod reticle_view;

/// Registers the real-time combat HUD and visual plugins for a play session.
pub struct ActionHudPlugin;

impl Plugin for ActionHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            aim_fx::AimFxPlugin,
            duel_view::DuelViewPlugin,
            hitmarker_view::HitmarkerViewPlugin,
            block_reticle_view::BlockReticlePlugin,
            reticle_view::ReticleViewPlugin,
        ));
    }
}
