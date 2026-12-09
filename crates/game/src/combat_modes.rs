//! The switchable combat modes in play (PR 5.3).
//!
//! A mod with a switchable `[sim]` section adds a combat mode that the
//! player can turn on and off during play. This module does four things.
//!
//! - It keeps which switchable modes the active profile has, by their sim
//!   mod index (`CombatModeIds`), from the session's profile.
//! - Each frame it reads which of them the simulation has turned on
//!   (`Snapshot::active_sim_modes`). It publishes them on the UI data bus
//!   as `core.mode.active` and `core.mode.<mod_id>.active`, and keeps them
//!   in `ActiveCombatModes` for the crosshair, the cursor and the camera.
//! - The first seat sends `Action::SetModMode` when the Options page's
//!   Combat Mode changes, and once when a session starts, so the game plays
//!   in the mode the player chose. Other seats never send it.
//! - The Switch Combat Mode key (`settings::Action::SwitchCombatMode`)
//!   turns the active mode off, or turns the chosen mode on while none is.
//!
//! - It sends the actions of KOTOR's own HUD buttons, which the HUD shows
//!   while a mode is on (`@hud:pause`, `@hud:solo` and
//!   `@hud:swap_weapons`).
//!
//! It also builds the Options page's list of modes and mod options
//! (`combat_options_view`).

use std::collections::BTreeMap;

use bevy::prelude::*;
use sim::Seat;
use ui::screens::combat_options::{
    CombatChoice, combat_choice, controls_preset, parse_mod_settings,
};

use crate::loot::Outgoing;
use crate::sim_host::{OwnSeat, PresentedSnapshot};
use crate::ui_view::Ui;

/// Each switchable `[sim]` mode of the session's profile: its mod id, by
/// its sim mod index.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct CombatModeIds(pub BTreeMap<u16, String>);

impl CombatModeIds {
    /// The switchable modes of `profile`.
    pub fn of_profile(profile: Option<&crate::profile::LoadedProfile>) -> Self {
        let Some(loaded) = profile else {
            return Self::default();
        };
        let ids = (loaded.sim_mod_indices.iter())
            .filter_map(|&(sim_index, pos)| {
                let solved = loaded.solved_mods.get(pos)?;
                let switchable = solved
                    .manifest
                    .sim
                    .as_ref()
                    .is_some_and(|sim| sim.switchable);
                let index = u16::try_from(sim_index).ok()?;
                switchable.then(|| (index, solved.manifest.id.to_ascii_lowercase()))
            })
            .collect();
        Self(ids)
    }

    /// The sim mod index of the mode `mod_id`.
    pub fn index_of(&self, mod_id: &str) -> Option<u16> {
        (self.0.iter())
            .find(|(_, id)| id.eq_ignore_ascii_case(mod_id))
            .map(|(index, _)| *index)
    }
}

/// The mod ids of the switchable modes the simulation has turned on, as
/// last presented. Empty outside a session.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct ActiveCombatModes(pub Vec<String>);

impl ActiveCombatModes {
    /// Whether any switchable mode is on.
    pub fn any(&self) -> bool {
        !self.0.is_empty()
    }

    /// Whether the mode of `mod_id` is on.
    pub fn has(&self, mod_id: &str) -> bool {
        self.0.iter().any(|id| id.eq_ignore_ascii_case(mod_id))
    }
}

/// The game's own camera rig while a combat mode is on
/// (`session::view_rig::CameraRig`). It orbits the controlled character
/// while the right mouse button is held and a view mod's cursor allows it,
/// and the mouse wheel zooms it. With the Classic KOTOR controls preset, the
/// keys that step left and right turn it instead (`classic_turn`). It follows the character smoothly and steps
/// by real time, so it moves while the game is paused. A view mod's own rig
/// shot (`view_mods::ModRigCamera`) takes its place. `play_view` places it.
#[derive(Resource, Debug, Clone, Default)]
pub struct HostCameraRig {
    rig: Option<session::view_rig::CameraRig>,
    input: session::view_rig::RigInput,
    /// The turn asked by the Classic KOTOR preset's keys this frame: -1
    /// turns left, 1 turns right, and 0 does not turn.
    pan: f32,
    real_dt: f32,
    active: bool,
    last_feet: Option<[f32; 3]>,
}

/// How far the controlled character's feet move in one frame, in metres,
/// before the rig counts the character as moving.
const MOVING_M: f32 = 0.02;

impl HostCameraRig {
    /// The rig's shot this frame for a character whose feet stand at
    /// `feet_m` (game space, metres) and who faces `leader_yaw` degrees, or
    /// none while no combat mode is on. A rig starts behind the character
    /// each time a mode turns on.
    pub fn shot(
        &mut self,
        feet_m: [f32; 3],
        leader_yaw: f32,
        fov: f32,
        wall_trace: impl FnOnce([f32; 3], [f32; 3]) -> [f32; 3],
    ) -> Option<session::mod_hooks::CameraShot> {
        if !self.active {
            self.rig = None;
            self.last_feet = None;
            return None;
        }
        let moving = self.last_feet.is_some_and(|was| {
            let apart: [f32; 3] = std::array::from_fn(|i| feet_m[i] - was[i]);
            sim::math::dot(apart, apart) > MOVING_M * MOVING_M
        });
        self.last_feet = Some(feet_m);
        let rig = (self.rig).get_or_insert_with(|| session::view_rig::CameraRig::new(leader_yaw));
        let input = session::view_rig::RigInput {
            leader_yaw,
            leader_moving: moving,
            ..self.input
        };
        rig.step(input, feet_m, self.real_dt);
        rig.shot(fov, wall_trace)
    }
}

/// The Options page's combat modes and mod options for `profile`.
/// `ja_missing` is true when Jedi Academy's files are not found.
pub fn combat_options_view(
    profile: Option<&crate::profile::LoadedProfile>,
    ja_missing: bool,
) -> ui::vm::CombatOptionsView {
    let mods = profile.map_or(&[][..], |loaded| loaded.solved_mods.as_slice());
    let modes = (mods.iter())
        .filter(|solved| {
            solved
                .manifest
                .sim
                .as_ref()
                .is_some_and(|sim| sim.switchable)
        })
        .map(|solved| ui::vm::CombatModeView {
            mod_id: solved.manifest.id.to_ascii_lowercase(),
            title: (solved.manifest.sim.as_ref())
                .and_then(|sim| sim.mode_title.clone())
                .unwrap_or_else(|| solved.manifest.name.clone()),
        })
        .collect();
    let mod_settings = (mods.iter())
        .filter_map(|solved| {
            let path = solved.root.join("mod.toml");
            let text = std::fs::read_to_string(&path).ok()?;
            let settings = parse_mod_settings(&text)
                .inspect_err(|why| {
                    warn!(target: "mods", mod_id = %solved.manifest.id, "the mod's options are not shown: {why}");
                })
                .ok()?;
            (!settings.is_empty()).then(|| ui::vm::ModSettingsView {
                mod_id: solved.manifest.id.to_ascii_lowercase(),
                title: solved.manifest.name.clone(),
                settings,
            })
        })
        .collect();
    ui::vm::CombatOptionsView {
        ja_missing,
        modes,
        mod_settings,
    }
}

/// Whether Jedi Academy's files are found on this machine.
pub fn ja_missing() -> bool {
    crate::discover().get(vfs::Game::JediAcademy).is_none()
}

/// The systems that publish which modes are on. The view mods step after
/// them, so a view mod reads `MODE_ACTIVE` on the frame its mode turns on.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModesPublished;

pub struct CombatModesPlugin;

impl Plugin for CombatModesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CombatModeIds>()
            .init_resource::<ActiveCombatModes>()
            .init_resource::<HostCameraRig>()
            .add_systems(
                PreUpdate,
                classic_turn
                    .in_set(crate::pad::Sampled)
                    .after(crate::photo_mode::take_keys),
            )
            .add_systems(
                Update,
                (
                    publish_modes
                        .in_set(ModesPublished)
                        .before(crate::ui_view::Stepped),
                    send_mode_switches.after(crate::ui_view::Stepped),
                    send_hud_actions.after(crate::ui_view::Stepped),
                    read_rig_input.after(crate::ui_view::Stepped),
                ),
            );
    }
}

/// Reads which switchable modes are on and publishes them on the UI data
/// bus and in `ActiveCombatModes`.
fn publish_modes(
    presented: Option<Res<PresentedSnapshot>>,
    inputs: Option<Res<crate::settings::ActiveModInputs>>,
    ids: Res<CombatModeIds>,
    mut active: ResMut<ActiveCombatModes>,
    ui: Option<ResMut<Ui>>,
) {
    let now: Vec<String> = match (presented.as_deref(), inputs.as_deref()) {
        (Some(presented), Some(inputs)) => {
            let on = &presented.0.current().active_sim_modes;
            (ids.0.iter())
                .filter(|(index, _)| {
                    session::combat_mode::mode_active(**index, &inputs.0.sim_modes, on)
                })
                .map(|(_, id)| id.clone())
                .collect()
        }
        _ => Vec::new(),
    };
    if active.0 != now {
        active.0 = now;
    }
    if let Some(mut ui) = ui {
        let known = ids.0.values().map(String::as_str);
        ui.vm
            .bus
            .populate_modes(known, active.0.iter().map(String::as_str));
    }
}

/// The first seat's `SetModMode` actions: the Combat Mode option's choice
/// when a session starts or the option changes, and the Switch Combat Mode
/// key.
#[allow(clippy::too_many_arguments)]
fn send_mode_switches(
    actions: Option<Res<crate::pad::Actions>>,
    taken: crate::leader_view::Busy,
    (presented, own): (Option<Res<PresentedSnapshot>>, Option<Res<OwnSeat>>),
    inputs: Option<Res<crate::settings::ActiveModInputs>>,
    ids: Res<CombatModeIds>,
    mut outgoing: Option<ResMut<Outgoing>>,
    mut applied: Local<Option<String>>,
) {
    let (Some(presented), Some(own), Some(inputs)) = (presented, own, inputs) else {
        *applied = None;
        return;
    };
    if own.0 != Seat(0) || ids.0.is_empty() {
        return;
    }
    let Some(choice) = taken.0.as_deref().map(|ui| combat_choice(&ui.vm)) else {
        return;
    };
    let pressed = actions
        .as_deref()
        .is_some_and(|actions| actions.pressed(crate::settings::Action::SwitchCombatMode));
    let busy = crate::leader_view::busy(taken);
    let preferred = match &choice {
        CombatChoice::Mod(mod_id) => ids.index_of(mod_id),
        CombatChoice::JediAcademy | CombatChoice::Advanced => None,
    };
    let specs = &inputs.0.sim_modes;
    let on = &presented.0.current().active_sim_modes;
    let mut sent = Vec::new();
    if applied.as_deref() != Some(choice.value()) {
        *applied = Some(choice.value().to_string());
        sent = session::combat_mode::set_mode_actions(preferred, specs, on);
    } else if pressed && !busy {
        sent = session::combat_mode::switch_mode_actions(preferred, specs, on);
    }
    if sent.is_empty() {
        return;
    }
    info!(target: "mods", "combat mode: {sent:?}");
    if let Some(outgoing) = outgoing.as_deref_mut() {
        outgoing.0.extend(sent);
    }
}

/// The actions of the HUD's built-in buttons clicked this frame. The pause
/// button calls or ends a break as the pause key does. The solo button
/// turns solo mode on or off, for the first seat only. The swap button
/// swaps the weapon sets. The stealth button does nothing yet, because
/// stealth is a held button of the player's command and not an action.
fn send_hud_actions(
    mut events: ResMut<crate::view_mods::HudEvents>,
    (presented, own): (Option<Res<PresentedSnapshot>>, Option<Res<OwnSeat>>),
    mut outgoing: Option<ResMut<Outgoing>>,
) {
    if events.hud.is_empty() {
        return;
    }
    let asked = std::mem::take(&mut events.hud);
    let (Some(presented), Some(own), Some(outgoing)) = (presented, own, outgoing.as_deref_mut())
    else {
        return;
    };
    let snapshot = presented.0.current();
    for action in asked {
        let sent = match action {
            ui::bus::HudAction::Pause => Some(crate::party_calls::break_call(snapshot)),
            ui::bus::HudAction::Solo if own.0 == Seat(0) => {
                Some(sim::action::Action::Solo(!snapshot.solo))
            }
            ui::bus::HudAction::SwapWeapons => Some(sim::action::Action::SwitchWeapons),
            other => {
                debug!(target: "ui", "the HUD button {other:?} sends nothing");
                None
            }
        };
        outgoing.0.extend(sent);
    }
}

/// The Classic KOTOR controls preset while a combat mode is on and no
/// screen is open. The keys that step left and right (A and D by default)
/// turn the camera rig around the controlled character, and the character
/// does not step sideways. The Modern preset leaves those keys as they are.
fn classic_turn(
    modes: Res<ActiveCombatModes>,
    ui: Option<Res<Ui>>,
    actions: Option<ResMut<crate::pad::Actions>>,
    mut rig: ResMut<HostCameraRig>,
) {
    rig.pan = 0.0;
    let classic = ui
        .as_deref()
        .is_some_and(|ui| !ui.stack.is_open() && controls_preset(&ui.vm) == "classic");
    let Some(mut actions) = actions.filter(|_| classic && modes.any()) else {
        return;
    };
    let held = |action| f32::from(u8::from(actions.held(action)));
    rig.pan = held(crate::settings::Action::Right) - held(crate::settings::Action::Left);
    for side in [
        crate::settings::Action::Left,
        crate::settings::Action::Right,
    ] {
        actions.set_held(side, false);
    }
}

/// The camera rig's input this frame, by real time. The wheel zooms unless
/// a screen is open or a HUD control under the pointer takes the wheel. The
/// mouse orbits the rig while the right button is held and a view mod's
/// cursor is in `FREE_RMB_ORBIT` mode (`session::view_rig::rmb_orbits`).
#[allow(clippy::type_complexity)]
fn read_rig_input(
    modes: Res<ActiveCombatModes>,
    mut rig: ResMut<HostCameraRig>,
    time: Res<Time<Real>>,
    (scroll, motion, buttons): (
        Option<Res<bevy::input::mouse::AccumulatedMouseScroll>>,
        Option<Res<bevy::input::mouse::AccumulatedMouseMotion>>,
        Option<Res<ButtonInput<MouseButton>>>,
    ),
    (mod_cursor, hud_events, ui): (
        Option<Res<crate::view_mods::ModCursor>>,
        Res<crate::view_mods::HudEvents>,
        Option<Res<Ui>>,
    ),
) {
    rig.active = modes.any();
    rig.real_dt = time.delta_secs();
    if !rig.active {
        rig.input = Default::default();
        return;
    }
    let ui_open = ui.is_some_and(|ui| ui.stack.is_open());
    let context = session::view_rig::CursorContext {
        ui_open,
        mod_mode: mod_cursor.and_then(|cursor| cursor.mode),
        rmb_held: buttons.is_some_and(|buttons| buttons.pressed(MouseButton::Right)),
        ..Default::default()
    };
    let wheel = scroll
        .filter(|_| !ui_open && !hud_events.captured)
        .map_or(0.0, |scroll| crate::view_mods::wheel_notches(&scroll).y);
    let orbit = motion
        .filter(|_| session::view_rig::rmb_orbits(context))
        .map_or([0.0; 2], |motion| [motion.delta.x, motion.delta.y]);
    rig.input = session::view_rig::RigInput {
        wheel,
        pan: rig.pan,
        orbit,
        ..Default::default()
    };
}
