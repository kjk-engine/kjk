//! Narrow public surface of `game` for client HUD crates.
//!
//! Each HUD crate has its own re-export block below so parallel branches
//! merge cleanly.

use std::collections::BTreeMap;

use bevy::prelude::*;
use record::HudSlotKind;

// --- game_rtwp_hud ---

/// Marker resource inserted by `game_rtwp_hud::RtwpPlugin` when the native
/// Classic HUD plugin is active in the app.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct NativeKotorHudRegistered;

/// Pending commands for the Classic RTwP diagnostic overlay (`rtwp debug`).
#[derive(Resource, Default, Debug)]
pub struct RtwpDebugRequests(pub Vec<String>);

/// Whether the Classic RTwP diagnostic overlay is currently visible.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct RtwpDebugOverlayActive(pub bool);

/// Per-mod `[client].hud_slots` layouts extracted from built-in combat modes
/// and the loaded profile.
#[derive(Resource, Clone, Debug, Default)]
pub struct KotorHudLayouts {
    pub profile: BTreeMap<String, Vec<HudSlotKind>>,
    pub builtin: BTreeMap<String, (Vec<HudSlotKind>, Vec<HudSlotKind>)>,
}

fn hud_slot_from_mode(slot: sim::hooks::ModeHudSlot) -> HudSlotKind {
    match slot {
        sim::hooks::ModeHudSlot::ForcePowers => HudSlotKind::ForcePowers,
        sim::hooks::ModeHudSlot::Medpacs => HudSlotKind::Medpacs,
        sim::hooks::ModeHudSlot::Stims => HudSlotKind::Stims,
        sim::hooks::ModeHudSlot::Shields => HudSlotKind::Shields,
        sim::hooks::ModeHudSlot::StimsAndShields => HudSlotKind::StimsAndShields,
        sim::hooks::ModeHudSlot::Grenades => HudSlotKind::Grenades,
        sim::hooks::ModeHudSlot::Mines => HudSlotKind::Mines,
        sim::hooks::ModeHudSlot::GrenadesAndMines => HudSlotKind::GrenadesAndMines,
        sim::hooks::ModeHudSlot::Forms => HudSlotKind::Forms,
    }
}

impl KotorHudLayouts {
    /// Default slot layout for K1 (4 slots) or TSL (6 slots).
    pub fn default_layout(tsl: bool) -> Vec<HudSlotKind> {
        if tsl {
            HudSlotKind::TSL_DEFAULT.to_vec()
        } else {
            HudSlotKind::K1_DEFAULT.to_vec()
        }
    }

    pub fn of_profile(profile: Option<&crate::profile::LoadedProfile>) -> Self {
        Self::of(profile, &sim::CombatModeRegistry::new())
    }

    pub fn of(
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Self {
        let mut builtin = BTreeMap::new();
        for entry in combat_modes.entries() {
            let desc = entry.description();
            if !desc.hud_slots_k1.is_empty() || !desc.hud_slots_tsl.is_empty() {
                builtin.insert(
                    desc.id.to_ascii_lowercase(),
                    (
                        desc.hud_slots_k1
                            .iter()
                            .copied()
                            .map(hud_slot_from_mode)
                            .collect(),
                        desc.hud_slots_tsl
                            .iter()
                            .copied()
                            .map(hud_slot_from_mode)
                            .collect(),
                    ),
                );
            }
        }
        let mut map = BTreeMap::new();
        if let Some(loaded) = profile {
            for solved in &loaded.solved_mods {
                if !solved.manifest.client_hud_slots.is_empty() {
                    map.insert(
                        solved.manifest.id.to_ascii_lowercase(),
                        solved.manifest.client_hud_slots.clone(),
                    );
                }
            }
        }
        Self {
            profile: map,
            builtin,
        }
    }

    pub fn for_mod(&self, hud_mod: Option<&str>, tsl: bool) -> Vec<HudSlotKind> {
        if let Some(mod_id) = hud_mod {
            let key = mod_id.to_ascii_lowercase();
            if let Some((k1, tsl_slots)) = self.builtin.get(&key) {
                let chosen = if tsl { tsl_slots } else { k1 };
                if !chosen.is_empty() {
                    return chosen.clone();
                }
            }
            if let Some(layout) = self.profile.get(&key)
                && !layout.is_empty()
            {
                return layout.clone();
            }
        }
        Self::default_layout(tsl)
    }
}

/// Updates the crash breadcrumb slot for Classic RTwP diagnostics.
pub fn set_crash_rtwp(text: Option<String>) {
    crate::crash::note(|c| c.rtwp = text);
}

pub use crate::cast::{Cast, body_sheet};
pub use crate::combat_modes::{
    ActiveCombatModes, ActiveModeCapabilities, ClassicTarget, CombatModeIds, ModeGeneration,
    ModesPublished,
};
pub use crate::dialogue_view::ReplyInput;
pub use crate::form_view::known as known_forms;
pub use crate::hud::{HudShown, hud_installed};
pub use crate::lifecycle_view::{OverlayCamera, SceneCamera};
pub use crate::loot::Outgoing;
pub use crate::movie_view::Showing as MovieShowing;
pub use crate::odyssey_anim::AnimationRigMode;
pub use crate::pad::{ModActions, PadPresses};
pub use crate::photo_mode::{PhotoMode, off as photo_mode_off};
pub use crate::play_view::View as PlayView;
pub use crate::profile::LoadedProfile;
pub use crate::report::{ExtraReportParts, register_report_part};
pub use crate::scene::Headless;
pub use crate::scripted_input::ScriptedPointer;
pub use crate::settings::{ActiveModInputs, ModKeyMap, ModPadMap};
pub use crate::sim_host::{OwnSeat, PresentedSnapshot, SceneSwap};
pub use crate::target_view::{
    Acted, ClassicTargetChoice, ClassicTargetContext, ClassicTargetKind, DrawnTargets,
    TargetViewProjected, TargetViewUpdated, Targeted,
};
pub use crate::ui_sounds::{Heard as UiSoundsHeard, UiSoundsPlayed};
pub use crate::ui_view::{
    BuiltinUiLayers, Floated as UiFloated, Stepped as UiStepped, Ui, register_builtin_ui_layer,
};
pub use crate::view_mods::{
    FrameWorld, FrameWorldArgs, HudEvents, IncomingModNotices, LastSceneCamera, ModCursor,
    ViewInputTracker, ViewModRuntime, ViewModsBaseStepped, ViewModsStepped, active_native_hud_mod,
    build_frame_world, pointer_state, resolve_targeted_object, sample_held_view_inputs,
    view_camera_of,
};
