//! Narrow public plugin surface exposed by `game` for the external HUD crates
//! (`game_action_hud` and `game_rtwp_hud`).
//!
//! Each HUD crate keeps its re-exports and bridge resources in its own
//! labelled block below so independent branches merge without conflicts.

// === game_action_hud ===

use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;

pub use crate::aim_assist_tune::{
    ADS_KEYS, ADS_OUTER_CONE, ADS_RANGE, APPLIES, AimAssistApply, AimAssistTune, AimLock,
    AimLockTarget, DEBUG, DEFAULTS, FORCE_LEVEL, FRICTION, HEAD_BIAS, HIP_FRICTION, HIP_KEYS,
    HIP_RANGE, HIP_ROTATIONAL, INNER_CONE, ON, OUTER_CONE, PRESET, ROTATIONAL, SNAP, SNAP_RANGE,
    SNAP_STRENGTH, TUNING_KEYS, Tier, in_preset, preset_named, preset_values,
};
pub use crate::battle_music::{Body, bodies_and_blows, hostility};
pub use crate::blaster_view::{BlasterShots, Held as HeldBlasterFx, feat_row as blaster_feat_row};
pub use crate::camera_tune::{Orbit, Steered as CameraSteered};
pub use crate::cast::{
    BodyHeads, BodyHeights, BodyRoots, Guns, HEAD_M, body_sheet, me, sheet, weapon, worn_sheet,
};
pub use crate::character::described_row;
pub use crate::combat_fx::{FightDrawn, gun_muzzle};
pub use crate::combat_modes::{ActiveModeCapabilities, ModeGeneration};
pub use crate::dangly::SWAY;
pub use crate::dialogue_view::ReplyInput;
pub use crate::discover;
pub use crate::first_person::{Eyes, FLASH_SCALE};
pub use crate::fp_hands::{pistol_grip, set_pistol_grip};
pub use crate::hud::{Gauges, gauges, item_icon};
pub use crate::leader_view::{Busy, busy as leader_busy};
pub use crate::lifecycle_view::SceneCamera;
pub use crate::loot::{Outgoing, words};
pub use crate::movie_view::Showing;
pub use crate::pad::{
    Actions, Bits, Device, ModActions, PadMap, Prompts, Sampled as PadSampled, Taken,
    bit as pad_bit, gate_keys, open_keys, step as pad_step, wheel_badges,
};
pub use crate::photo_mode::{PhotoMode, off as photo_mode_off};
pub use crate::play_view::{Aim, CameraTaken, Drawn as PlayViewDrawn, Hands, View};
pub use crate::rulebook_text::game_bytes;
pub use crate::scene::game_to_bevy;
pub use crate::scripted_input::ScriptedPlayInput;
pub use crate::settings::{
    Action as KeyAction, Applied as SettingsApplied, BAR, DuelOptions, KeyMap, ModKeyMap,
    MouseFeel, PAD_BAR,
};
pub use crate::shell::{
    Bodies as ShellBodies, PUSH_M as SHELL_PUSH_M, ShellMaterial, ShellMeshes, ShellParams,
    follow as follow_shells,
};
pub use crate::shots::OwnFire;
pub use crate::sim_host::{
    Controls, InHand, Look, OwnSeat, PresentedDoors, PresentedSnapshot, SceneSwap, player_command,
    view_ms,
};
pub use crate::target_view::{LookTurn, Targeted, Turning, camera_turn, turn_ms};
pub use crate::ui_view::{Floated as UiFloated, Stepped as UiStepped, Ui, UiIntents};
pub use crate::weapons::armed as weapon_armed;

/// Runs when `hud::show` updates the HUD view-model and 3D HUD bars.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct HudShown;

/// Runs when `target_view::target` updates targeting and crosshair state.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct TargetUpdated;

/// Runs when `scripted_input::apply_scripted_play` applies scripted play keys
/// and `LookTurn` easing inside [`Picked`].
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScriptedPlayApplied;

/// Runs when item keys and scripted play keys are settled in `Actions`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Picked;

/// Runs when the real-time action bar has written [`BarUse`].
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct BarUsed;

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
    showing: Option<&Showing>,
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
/// while locked on, matching `game_action_hud::lock_on::follow`.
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
