//! Narrow public plugin surface exposed by `game` for the external HUD crates
//! (`game_action_hud` and `game_rtwp_hud`).
//!
//! Each HUD crate keeps its re-exports and bridge resources in its own
//! labelled block below so independent branches merge without conflicts.

// === game_action_hud ===

use bevy::prelude::*;

pub use crate::battle_music::{Body, bodies_and_blows, hostility};
pub use crate::blaster_view::{BlasterShots, Held as HeldBlasterFx, feat_row as blaster_feat_row};
pub use crate::cast::{
    BodyHeads, BodyHeights, BodyRoots, Guns, HEAD_M, body_sheet, me, sheet, weapon, worn_sheet,
};
pub use crate::combat_fx::{FightDrawn, gun_muzzle};
pub use crate::combat_modes::{ActiveModeCapabilities, ModeGeneration};
pub use crate::dangly::SWAY;
pub use crate::first_person::{Eyes, FLASH_SCALE};
pub use crate::hud::{Gauges, gauges};
pub use crate::lifecycle_view::SceneCamera;
pub use crate::photo_mode::off as photo_mode_off;
pub use crate::play_view::{CameraTaken, Drawn as PlayViewDrawn};
pub use crate::scene::game_to_bevy;
pub use crate::settings::DuelOptions;
pub use crate::shell::{
    Bodies as ShellBodies, PUSH_M as SHELL_PUSH_M, ShellMaterial, ShellMeshes, ShellParams,
    follow as follow_shells,
};
pub use crate::shots::OwnFire;
pub use crate::sim_host::{OwnSeat, PresentedDoors, PresentedSnapshot, SceneSwap, view_ms};
pub use crate::target_view::Targeted;
pub use crate::ui_view::{Floated as UiFloated, Stepped as UiStepped, Ui};

/// Runs when `hud::show` updates the HUD view-model and 3D HUD bars.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct HudShown;

/// Runs when `target_view::target` updates targeting and crosshair state.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct TargetUpdated;

/// The real-time duel stamina bar for the player's own HUD, written by
/// `game_action_hud::duel_view` before [`HudShown`] and read by `hud::show`.
#[derive(Resource, Debug, Default, Clone)]
pub struct ActionDuelBar(pub Option<ui::vm::DuelBars>);
