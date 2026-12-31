//! Narrow public surface of `game` for client HUD crates
//! (`game_rtwp_hud` and `game_action_hud`).

use std::collections::BTreeMap;

use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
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

pub use crate::active_scenes::{
    ActiveFrameResolver, CellRootXform, RenderOrigin, to_bevy_world, to_game_world,
};
pub use crate::cast::{Cast, body_sheet};
pub use crate::combat_modes::{
    ActiveCombatModes, ActiveModeCapabilities, ClassicTarget, CombatModeIds, ModeGeneration,
    ModesPublished,
};
pub use crate::dialogue_view::ReplyInput;
pub use crate::form_view::known as known_forms;
pub use crate::head_look::hostile_to_party;
pub use crate::hud::{HudShown, hud_installed};
pub use crate::lifecycle_view::{OverlayCamera, SceneCamera};
pub use crate::loot::{Outgoing, new_items};
pub use crate::movie_view::Showing as MovieShowing;
pub use crate::odyssey_anim::AnimationRigMode;
pub use crate::pad::{ModActions, PadPresses};
pub use crate::photo_mode::{PhotoMode, off as photo_mode_off};
pub use crate::play_view::View as PlayView;
pub use crate::profile::{ActiveRules, LoadedProfile};
pub use crate::report::register_report_part;
pub use crate::scene::Headless;
pub use crate::scripted_input::ScriptedPointer;
pub use crate::session_flow::{SessionGen, SessionLifecycle, SessionTransition};
pub use crate::settings::{ActiveModInputs, ModKeyMap, ModPadMap};
pub use crate::sim_host::{OwnSeat, OwnView, PresentedSnapshot, SceneSwap};
pub use crate::target_view::{
    Acted, ClassicTargetContext, ClassicTargetKind, DrawnTargets, TargetViewProjected,
    TargetViewUpdated, Targeted,
};
pub use crate::ui_sounds::{Heard as UiSoundsHeard, UiSoundsPlayed};
pub use crate::ui_view::{
    Floated as UiFloated, HudEventsDispatched, Stepped as UiStepped, Ui, register_builtin_ui_layer,
};
pub use crate::view_mods::{
    FrameWorld, FrameWorldArgs, HudEvents, IncomingModNotices, LastSceneCamera, ModCursor,
    ViewInputTracker, ViewModRuntime, ViewModsBaseStepped, ViewModsStepped, active_native_hud_mod,
    build_frame_world, pointer_state, resolve_targeted_object, sample_held_view_inputs,
    view_camera_of,
};

// --- game_action_hud ---

#[cfg(feature = "probes")]
pub use crate::aim_assist_tune::{
    ADS_KEYS, APPLIES, DEFAULTS, FORCE_LEVEL, FRICTION, HEAD_BIAS, HIP_KEYS, HIP_RANGE, INNER_CONE,
    ON, OUTER_CONE, ROTATIONAL, SNAP_RANGE, SNAP_STRENGTH, TUNING_KEYS, Tier, in_preset,
    preset_named, preset_values,
};
pub use crate::aim_assist_tune::{AimAssistApply, AimAssistTune, AimLock, AimLockTarget};
pub use crate::battle_music::{Body, bodies_and_blows, hostility};
pub use crate::blaster_view::{BlasterShots, Held as HeldBlasterFx, feat_row as blaster_feat_row};
pub use crate::camera_tune::{Orbit, Steered as CameraSteered};
pub use crate::cast::{
    BodyHeads, BodyHeights, BodyRoots, Guns, HEAD_M, me, sheet, weapon, worn_sheet,
};
pub use crate::character::described_row;
pub use crate::dangly::SWAY;
#[cfg(feature = "probes")]
pub use crate::discover;
pub use crate::fight_effects::{FightDrawn, gun_muzzle};
pub use crate::first_person::{Eyes, FLASH_SCALE};
pub use crate::fp_hands::{pistol_grip, set_pistol_grip};
pub use crate::hatches::Hatch;
#[cfg(feature = "probes")]
pub use crate::hud::Gauges;
pub use crate::hud::{gauges, item_icon};
pub use crate::leader_view::{Busy, busy as leader_busy};
pub use crate::loot::words;
pub use crate::pad::{
    Actions, Bits, Device, PadMap, Prompts, Sampled as PadSampled, bit as pad_bit, gate_keys,
    step as pad_step, wheel_badges,
};
#[cfg(feature = "probes")]
pub use crate::pad::{Taken, open_keys};
pub use crate::play_view::{Aim, CameraTaken, Drawn as PlayViewDrawn, Hands};
#[cfg(feature = "probes")]
pub use crate::rulebook_text::game_bytes;
pub use crate::scene::game_to_bevy;
pub use crate::scripted_input::ScriptedPlayInput;
#[cfg(feature = "probes")]
pub use crate::settings::KeyMap;
pub use crate::settings::{
    Action as KeyAction, Applied as SettingsApplied, BAR, DuelOptions, MouseFeel, PAD_BAR,
};
pub use crate::shots::{OwnFire, ReticleInput};
#[cfg(feature = "probes")]
pub use crate::sim_host::{Controls, Look, player_command};
pub use crate::sim_host::{InHand, PresentedDoors, view_ms};
pub use crate::space_view::{Jumping, jumping};
pub use crate::target_view::{LookTurn, Turning, camera_turn, turn_ms};
pub use crate::ui_view::UiIntents;
pub use crate::vehicle_screen::{SCREEN_KEY, is_at_workshop, place_name};
pub use crate::vehicle_shots::{DrawnShot, DrawnShots, ShotKey};
pub use crate::vehicle_use::{
    AIM_KEY, Chase, Cockpit, CraftsWithModel, DrawnCraft, DrawnCrafts, EJECT_KEY, HELM_KEYS,
    OBJECT_KEY, PART_KEYS, POWER_KEYS, Repair, SeatLook, Seated, TRIP_KEYS, VehicleCamera,
    VehicleCameraPlugin, VehicleUse, WING_KEYS, known, nearby, seat_camera, text_of,
};
pub use crate::weapons::armed as weapon_armed;
pub use session::view_vehicles::{Known, is_enemy as is_enemy_craft, is_jammed, lock_of};

/// Runs when `scripted_input::apply_scripted_play` applies scripted play keys
/// and `LookTurn` easing inside [`Picked`].
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScriptedPlayApplied;

/// Runs when item keys and scripted play keys are settled in `Actions`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Picked;

/// Runs when the real-time action bar and always-on bar inputs have written [`BarUse`].
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct BarUsed;

/// Runs inside [`BarUsed`] when always-on mod action keys have written to `Outgoing`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModActionsDispatched;

/// Runs inside [`BarUsed`] when `game_action_hud::bar_view::use_bar` has run.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ActionBarUsed;

/// Runs when `wheel_view::let_go` has queued power-wheel actions.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct WheelReleased;

/// The real-time duel stamina bar for the player's own HUD, written by
/// `game_action_hud::duel_view` before [`HudShown`] and read by `hud::show`.
#[derive(Resource, Debug, Default, Clone)]
pub struct ActionDuelBar(pub Option<ui::vm::DuelBars>);

/// What the real-time action bar asks of this frame's commands.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub struct BarUse {
    /// The power the force button uses (`Command::force`, a `spells.2da` row),
    /// while a slot with that power is held.
    pub force: Option<u16>,
    /// The button bits the slot in use holds down (`sim::input::buttons`).
    pub buttons: u16,
    /// The hold bits the slot in use holds down (`sim::holds`).
    pub holds: u16,
    /// The actions the slot in use sends this frame.
    pub actions: Vec<sim::action::Action>,
    /// The slot in use, from 0, whether or not the character can use what
    /// it holds now. The HUD shows it pressed.
    pub held: Option<usize>,
    /// A mine is being laid; movement keys stay clear until released.
    pub still: bool,
}

/// Merges `added` into `into` without dropping a previously set force power,
/// buttons, or holds.
pub fn merge_bar_use(into: &mut BarUse, added: BarUse, slot: Option<usize>, still: bool) {
    if let Some(slot) = slot {
        into.held = Some(slot);
    }
    into.still = still || into.still || added.still;
    if into.force.is_none() {
        into.force = added.force;
    }
    into.buttons |= added.buttons;
    into.holds |= added.holds;
}

/// Public power-wheel state shared between `game_action_hud::wheel_view` and
/// `game` (`camera_tune`, `pad`, `sim_host`, `target_view`, `ui_view`).
#[derive(Resource, Debug, Default)]
pub struct ActionWheelState {
    pub open: bool,
    pub scripted_commands: Vec<Vec<String>>,
}

/// The clock's speed while the power wheel is `open` in a session of `seats`
/// seats (`rules::controls::bar::WHEEL_SLOW` in solo play, 1.0 otherwise).
#[inline]
pub fn wheel_time_scale(open: bool, seats: u8) -> f32 {
    if open && seats == 1 {
        rules::controls::bar::WHEEL_SLOW
    } else {
        1.0
    }
}

/// Public item-picker state shared between `game_action_hud::pick_view` and
/// `game` (`pad`, `target_view`).
#[derive(Resource, Debug, Default)]
pub struct ActionPickState {
    pub holding: bool,
    pub choosing: Option<crate::settings::Action>,
}

/// A trackpad's pixels to a wheel's notch.
const NOTCH_PIXELS: f32 = 40.0;

/// How far the mouse wheel turned this frame, in notches up.
#[inline]
pub fn wheel_turned(wheel: &mut MessageReader<MouseWheel>) -> f32 {
    wheel
        .read()
        .map(|event| match event.unit {
            MouseScrollUnit::Line => event.y,
            MouseScrollUnit::Pixel => event.y / NOTCH_PIXELS,
        })
        .sum()
}

/// Whether a screen, a conversation, or a movie currently takes the keys.
#[inline]
pub fn input_busy(
    ui: Option<&Ui>,
    replies: Option<&ReplyInput>,
    showing: Option<&MovieShowing>,
) -> bool {
    ui.is_some_and(|ui| ui.stack.is_open())
        || replies.is_some_and(|replies| replies.active)
        || showing.is_some_and(|showing| showing.0)
}

/// Public lock-on state written each frame by `game_action_hud::lock_on` and
/// read by `camera_tune`, `play_view`, `sim_host`, and `target_view`.
#[derive(Resource, Debug, Default, Clone)]
pub struct ActionLockState {
    pub on: bool,
    pub recentring: bool,
    pub orbit: Option<f32>,
    pub camera_yaw: Option<f32>,
    pub point: Option<[f32; 3]>,
    pub object: Option<u32>,
    pub aim: Option<Vec2>,
    pub swaps: u32,
}

/// How long the Dot style's lock-on ring takes to swell out after a swap (ms).
pub const LOCK_PULSE_OUT_MS: f32 = 70.0;

/// How long the Dot style's lock-on ring pulse lasts (ms).
pub const LOCK_PULSE_MS: f32 = 260.0;

/// How far the Dot style's ring has swollen `ms` after a lock-on swap (0 to 1).
#[inline]
pub fn lock_swap_pulse(ms: f32) -> f32 {
    if !(0.0..LOCK_PULSE_MS).contains(&ms) {
        return 0.0;
    }
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    if ms < LOCK_PULSE_OUT_MS {
        smooth(ms / LOCK_PULSE_OUT_MS)
    } else {
        1.0 - smooth((ms - LOCK_PULSE_OUT_MS) / (LOCK_PULSE_MS - LOCK_PULSE_OUT_MS))
    }
}

/// The middle of a creature's torso (game space, metres).
#[inline]
pub fn lock_torso(candidate: &sim::target::Candidate) -> [f32; 3] {
    candidate.up(0.6)
}

/// Pitch dead-zone (degrees) for `lock_follow`.
pub const LOCK_GIVE_PITCH_DEG: f32 = 2.0;

/// The turn (degrees: x to the right, y down) that brings `view` toward `aim`
/// while locked on.
#[inline]
pub fn lock_follow(view: Vec2, aim: Vec2, seconds: f32) -> Vec2 {
    const YAW_RATE: f32 = 12.0;
    const CATCH_RATE: f32 = 7.0;
    const DRIFT_RATE: f32 = 0.6;
    let eased = |rate: f32| 1.0 - (-rate * seconds).exp();
    let along = |off: f32, give: f32| {
        let past = off.signum() * (off.abs() - give).max(0.0);
        past * eased(CATCH_RATE) + (off - past) * eased(DRIFT_RATE)
    };
    let yaw = sim::combat::mind::turn(aim.y, view.y);
    let pitch = aim.x - view.x;
    Vec2::new(-yaw * eased(YAW_RATE), along(pitch, LOCK_GIVE_PITCH_DEG))
}
