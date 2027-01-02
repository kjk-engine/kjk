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
//!   in `ActiveCombatModes`. It keeps what the active modes replace or
//!   provide in `ActiveModeCapabilities`, for the HUD, the controls, the
//!   crosshair, the cursor and the camera. The bus says the same with
//!   `core.mode.kotor_hud`, `core.mode.kotor_controls`, `core.mode.hud_mod`
//!   and `core.mode.in_combat`.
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
    COMBAT_MODE_KEY, CombatChoice, MODE_ADVANCED, combat_choice, combat_choice_settings,
    controls_preset,
};
use ui::screens::options::SABER_RULES_KEY;

use sim::hooks::{ModeCaps, SimModeSpec};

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
        Self::of(profile, &sim::CombatModeRegistry::new())
    }

    /// The switchable modes of `profile` and every built-in mode in
    /// `combat_modes` (including non-switchable built-in modes).
    /// Built-in modes take precedence when a profile contains a legacy stub
    /// with the same mode id.
    pub fn of(
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Self {
        let mut ids = BTreeMap::new();
        for entry in combat_modes.entries() {
            let desc = entry.description();
            if let Some(index) = entry.mod_index_u16() {
                ids.insert(index, desc.id.to_ascii_lowercase());
            }
        }
        if let Some(loaded) = profile {
            for &(sim_index, pos) in &loaded.sim_mod_indices {
                let Some(solved) = loaded.solved_mods.get(pos) else {
                    continue;
                };
                let switchable = solved
                    .manifest
                    .sim
                    .as_ref()
                    .is_some_and(|sim| sim.switchable);
                if !switchable {
                    continue;
                }
                let id = solved.manifest.id.to_ascii_lowercase();
                if ids.values().any(|existing| existing == &id) {
                    continue;
                }
                if let Ok(index) = u16::try_from(sim_index) {
                    ids.insert(index, id);
                }
            }
        }
        Self(ids)
    }

    /// The id of the first switchable mode of `profile` that provides
    /// KOTOR's HUD (`ui.kotor_hud`), such as the Classic mode. The mode may
    /// be on or off.
    pub fn hud_mode_of(profile: Option<&crate::profile::LoadedProfile>) -> Option<String> {
        Self::hud_mode_of_with_modes(profile, &sim::CombatModeRegistry::new())
    }

    /// The id of the first mode in `combat_modes` (switchable or fixed) or
    /// switchable mode in `profile` that provides KOTOR's HUD (`ui.kotor_hud`).
    pub fn hud_mode_of_with_modes(
        profile: Option<&crate::profile::LoadedProfile>,
        combat_modes: &sim::CombatModeRegistry,
    ) -> Option<String> {
        if let Some(entry) = combat_modes
            .entries()
            .iter()
            .find(|entry| entry.description().caps.contains(ModeCaps::KOTOR_HUD))
        {
            return Some(entry.description().id.to_ascii_lowercase());
        }
        let loaded = profile?;
        (loaded.sim_mod_indices.iter()).find_map(|&(_, pos)| {
            let manifest = &loaded.solved_mods.get(pos)?.manifest;
            let switchable = manifest.sim.as_ref().is_some_and(|sim| sim.switchable);
            let hud = (manifest.client_provides).contains(&record::ClientCapability::KotorHud);
            (switchable && hud).then(|| manifest.id.to_ascii_lowercase())
        })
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
    /// Whether the mode of `mod_id` is on.
    pub fn has(&self, mod_id: &str) -> bool {
        self.0.iter().any(|id| id.eq_ignore_ascii_case(mod_id))
    }
}

/// The capabilities that the active mode mods replace or provide
/// (`sim::hooks::ModeCaps`), and the switchable mode that provides each one.
/// The engine checks these, and never a mod's id, to know which of its own
/// parts to turn off while a mode is on.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct ActiveModeCapabilities {
    /// Every capability of every active mod.
    caps: ModeCaps,
    /// The id and the capabilities of each switchable mode that is on.
    providers: Vec<(String, ModeCaps)>,
}

impl ActiveModeCapabilities {
    /// The capabilities of the mods of `specs` that are active, while the
    /// snapshot lists the switchable modes `on`. A mod that is not
    /// switchable is always active. `ids` maps sim mod indices to mod ids for
    /// switchable modes and built-in modes.
    pub fn of(specs: &[SimModeSpec], on: &[u16], ids: &CombatModeIds) -> Self {
        let mut active = Self::default();
        for spec in specs {
            if spec.switchable && !session::combat_mode::mode_active(spec.mod_index, specs, on) {
                continue;
            }
            active.caps |= spec.caps;
            if let Some(mod_id) = ids.0.get(&spec.mod_index) {
                active.providers.push((mod_id.clone(), spec.caps));
            }
        }
        active
    }

    /// Whether an active mod replaces or provides `caps`.
    pub fn has(&self, caps: ModeCaps) -> bool {
        self.caps.contains(caps)
    }

    /// The id of the active mode (switchable or built-in) that provides `caps`.
    pub fn provider(&self, caps: ModeCaps) -> Option<&str> {
        (self.providers.iter())
            .find(|(_, of)| of.contains(caps))
            .map(|(mod_id, _)| mod_id.as_str())
    }
}

/// Whether a mod's declared inputs (`[inputs.*]`) should fire on the current
/// frame: non-switchable mods are always active, whereas a switchable combat
/// mode's inputs only fire while that mode is active in the simulation.
pub fn mod_input_active(
    mod_id: &str,
    mode_ids: Option<&CombatModeIds>,
    active_modes: Option<&ActiveCombatModes>,
) -> bool {
    if mode_ids.is_some_and(|modes| modes.index_of(mod_id).is_some()) {
        active_modes.is_some_and(|active| active.has(mod_id))
    } else {
        true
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
    styles: session::view_rig::AreaCameraStyles,
    area_name: Option<String>,
    in_combat: bool,
    input: session::view_rig::RigInput,
    /// The turn asked by the Classic KOTOR preset's keys this frame: -1
    /// turns left, 1 turns right, and 0 does not turn.
    pan: f32,
    /// Damped keyboard pan velocity (fraction of style rotation rate) so A/D
    /// turns accelerate and settle smoothly like KOTOR's damped camera stick.
    pan_smoothed: f32,
    real_dt: f32,
    active: bool,
    /// True while the player is in first-person view (`CameraMode::First`)
    /// during Classic mode so `sim_host` / `net_join` release look control to
    /// first-person right-stick and mouse turning.
    first_person: bool,
    /// Live `[pitch, yaw, roll]` angles while looking around in first person
    /// during tactical pause, when the snapshot's `at.view` is frozen.
    paused_first_person_view: Option<[f32; 3]>,
    last_feet: Option<[f32; 3]>,
}

/// Maximum steady keyboard (`A`/`D`) orbit speed in Classic KOTOR mode
/// (degrees/sec), matching KOTOR's damped `90 deg/s` camera stick rather than
/// raw `camerastyle.2da` `180–280 deg/s` snaps.
const CLASSIC_PAN_MAX_DEG_PER_SEC: f32 = 95.0;
const CLASSIC_PAN_ACCEL_RATE: f32 = 11.0;
const CLASSIC_PAN_DECEL_RATE: f32 = 16.0;
/// Gamepad `LB + Right Stick Y` zoom speed in Classic mode (wheel notches/sec).
const PAD_CLASSIC_ZOOM_NOTCHES_PER_SEC: f32 = 6.0;

/// How far the controlled character's feet move in one frame, in metres,
/// before the rig counts the character as moving.
const MOVING_M: f32 = 0.02;

impl HostCameraRig {
    /// Active camera yaw (degrees) while the third-person rig owns the camera,
    /// used by `sim_host` / `net_join` to keep `WASD` / `Z`/`C` / left-stick
    /// movement aligned with the third-person camera and to hand off yaw
    /// seamlessly on `F7`. Returns `None` in first person so the player can
    /// turn freely with the right stick or mouse.
    pub fn yaw_deg(&self) -> Option<f32> {
        (self.active && !self.first_person)
            .then(|| self.rig.as_ref().map(|rig| rig.yaw_deg))
            .flatten()
    }

    /// True while Classic mode's camera rig is active and the player is in
    /// first-person view.
    pub fn is_first_person(&self) -> bool {
        self.active && self.first_person
    }

    /// Records whether first-person view is active, clearing paused look state
    /// on exit.
    pub fn set_first_person(&mut self, first_person: bool) {
        self.first_person = first_person;
        if !first_person {
            self.paused_first_person_view = None;
        }
    }

    /// Keeps the third-person rig's yaw synchronized with first-person view so
    /// leaving first person resumes smoothly behind where the player was
    /// looking.
    pub fn sync_first_person(&mut self, first_person: bool, yaw_deg: f32) {
        self.set_first_person(first_person);
        if first_person && let Some(rig) = &mut self.rig {
            rig.sync_yaw(yaw_deg);
        }
    }

    /// Stores the live first-person view angles while tactically paused.
    pub fn set_paused_first_person_view(&mut self, view: Option<[f32; 3]>) {
        self.paused_first_person_view = if self.active && self.first_person {
            view
        } else {
            None
        };
    }

    /// Live first-person view angles while tactically paused, if any.
    pub fn paused_first_person_view(&self) -> Option<[f32; 3]> {
        (self.active && self.first_person)
            .then_some(self.paused_first_person_view)
            .flatten()
    }

    /// Resets the camera rig on a mode or scene change so the next frame
    /// rebuilds the rig cleanly for `active` (`ModeCaps::KOTOR_RIG`).
    pub fn reset(&mut self, active: bool) {
        self.rig = None;
        self.input = Default::default();
        self.pan = 0.0;
        self.pan_smoothed = 0.0;
        self.first_person = false;
        self.paused_first_person_view = None;
        self.last_feet = None;
        self.active = active;
    }

    /// Updates the area's `camerastyle.2da` exploration/combat styles and
    /// combat state. Snaps immediately when entering a new area, and smoothly
    /// transitions between exploration and combat styles within the same area.
    pub fn sync_area(
        &mut self,
        area_name: Option<&str>,
        styles: session::view_rig::AreaCameraStyles,
        in_combat: bool,
    ) {
        let area_changed = area_name != self.area_name.as_deref() || styles != self.styles;
        let combat_changed = in_combat != self.in_combat;
        self.styles = styles;
        self.in_combat = in_combat;
        if area_changed {
            self.area_name = area_name.map(str::to_owned);
        }
        if area_changed || combat_changed {
            let wanted = if in_combat {
                styles.combat
            } else {
                styles.exploration
            };
            if let Some(rig) = &mut self.rig {
                rig.set_style(wanted, area_changed);
            }
        }
    }

    /// The rig's shot this frame for a character whose feet stand at
    /// `feet_m` (game space, metres), whose head stands `head_height_m` above
    /// its soles, and who faces `leader_yaw` degrees, or none while no combat
    /// mode is on. A rig starts behind the character each time a mode turns on.
    pub fn shot(
        &mut self,
        feet_m: [f32; 3],
        head_height_m: f32,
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
        let initial_style = if self.in_combat {
            self.styles.combat
        } else {
            self.styles.exploration
        };
        let rig = (self.rig).get_or_insert_with(|| {
            session::view_rig::CameraRig::with_style(leader_yaw, initial_style)
        });
        let input = session::view_rig::RigInput {
            leader_yaw,
            leader_moving: moving,
            head_height_m,
            ..self.input
        };
        rig.step(input, feet_m, self.real_dt);
        rig.shot(fov, wall_trace)
    }
}

/// Converts PR 5.2's validated manifest `[settings.<key>]` declarations
/// (`record::ModSettingSpec`) into Options page rows (`ui::vm::ModSettingView`).
pub fn mod_setting_views(specs: &[record::ModSettingSpec]) -> Vec<ui::vm::ModSettingView> {
    specs
        .iter()
        .map(|spec| {
            let kind = match (&spec.kind, &spec.default) {
                (record::ModSettingKind::Bool, record::ModSettingValue::Bool(default)) => {
                    ui::vm::ModSettingKind::Bool { default: *default }
                }
                (record::ModSettingKind::Choice, record::ModSettingValue::Choice(default)) => {
                    ui::vm::ModSettingKind::Enum {
                        values: spec
                            .choices
                            .iter()
                            .map(|c| (c.clone(), c.clone()))
                            .collect(),
                        default: default.clone(),
                    }
                }
                (record::ModSettingKind::Int, record::ModSettingValue::Int(default)) => {
                    ui::vm::ModSettingKind::Int {
                        min: i64::from(i32::MIN),
                        max: i64::from(i32::MAX),
                        step: 1,
                        default: i64::from(*default),
                    }
                }
                (record::ModSettingKind::Float, value) => ui::vm::ModSettingKind::Float {
                    default: value.as_f32().unwrap_or(0.0),
                    step: 0.25,
                },
                (record::ModSettingKind::String, record::ModSettingValue::String(default)) => {
                    ui::vm::ModSettingKind::Text {
                        default: default.clone(),
                    }
                }
                _ => ui::vm::ModSettingKind::Bool { default: false },
            };
            ui::vm::ModSettingView {
                key: spec.key.clone(),
                title: if spec.label.is_empty() {
                    spec.key.clone()
                } else {
                    spec.label.clone()
                },
                help: spec.description.clone(),
                kind,
            }
        })
        .collect()
}

/// Converts a native combat mode's declared settings
/// (`sim::hooks::ModeSettingSpec`) into Options page rows (`ui::vm::ModSettingView`).
pub fn mode_setting_views(specs: &[sim::hooks::ModeSettingSpec]) -> Vec<ui::vm::ModSettingView> {
    specs
        .iter()
        .map(|spec| {
            let kind = match (&spec.kind, &spec.default) {
                (sim::hooks::ModeSettingKind::Bool, sim::hooks::SimSettingValue::Bool(default)) => {
                    ui::vm::ModSettingKind::Bool { default: *default }
                }
                (
                    sim::hooks::ModeSettingKind::Choice(choices),
                    sim::hooks::SimSettingValue::Choice { value, .. },
                ) => ui::vm::ModSettingKind::Enum {
                    values: choices.iter().map(|c| (c.clone(), c.clone())).collect(),
                    default: value.clone(),
                },
                (sim::hooks::ModeSettingKind::Int, sim::hooks::SimSettingValue::Int(default)) => {
                    ui::vm::ModSettingKind::Int {
                        min: i64::from(i32::MIN),
                        max: i64::from(i32::MAX),
                        step: 1,
                        default: i64::from(*default),
                    }
                }
                (sim::hooks::ModeSettingKind::Float, value) => ui::vm::ModSettingKind::Float {
                    default: value.as_f32().unwrap_or(0.0),
                    step: 0.25,
                },
                (
                    sim::hooks::ModeSettingKind::String,
                    sim::hooks::SimSettingValue::String(default),
                ) => ui::vm::ModSettingKind::Text {
                    default: default.clone(),
                },
                _ => ui::vm::ModSettingKind::Bool { default: false },
            };
            ui::vm::ModSettingView {
                key: spec.key.clone(),
                title: if spec.label.is_empty() {
                    spec.key.clone()
                } else {
                    spec.label.clone()
                },
                help: spec.description.clone(),
                kind,
            }
        })
        .collect()
}

/// The Options page's combat modes and mod options for `profile`.
/// `ja_missing` is true when Jedi Academy's files are not found.
pub fn combat_options_view(
    profile: Option<&crate::profile::LoadedProfile>,
    ja_missing: bool,
) -> ui::vm::CombatOptionsView {
    combat_options_view_with_modes(profile, &sim::CombatModeRegistry::new(), ja_missing)
}

/// The Options page's combat modes and mod options for `profile` and built-in
/// `combat_modes`. Built-in modes appear first and take precedence over a
/// legacy profile entry with the same mode id.
pub fn combat_options_view_with_modes(
    profile: Option<&crate::profile::LoadedProfile>,
    combat_modes: &sim::CombatModeRegistry,
    ja_missing: bool,
) -> ui::vm::CombatOptionsView {
    let mut modes = Vec::new();
    let mut mod_settings = Vec::new();
    let mut fixed_combat = false;
    for entry in combat_modes.entries() {
        if !entry
            .mod_index_u16()
            .is_some_and(sim::hooks::is_builtin_index)
        {
            continue;
        }
        let desc = entry.description();
        let mod_id = desc.id.to_ascii_lowercase();
        if desc.switchable {
            modes.push(ui::vm::CombatModeView {
                mod_id: mod_id.clone(),
                title: if desc.title.is_empty() {
                    desc.name.clone()
                } else {
                    desc.title.clone()
                },
            });
        } else if desc.caps.contains(ModeCaps::COMBAT_ACTION) {
            fixed_combat = true;
        }
        let settings = mode_setting_views(&desc.settings);
        if !settings.is_empty() {
            mod_settings.push(ui::vm::ModSettingsView {
                mod_id,
                title: desc.name.clone(),
                settings,
            });
        }
    }
    let profile_mods = profile.map_or(&[][..], |loaded| loaded.solved_mods.as_slice());
    for solved in profile_mods {
        let mod_id = solved.manifest.id.to_ascii_lowercase();
        if solved
            .manifest
            .sim
            .as_ref()
            .is_some_and(|sim| sim.switchable)
            && !modes.iter().any(|existing| existing.mod_id == mod_id)
        {
            modes.push(ui::vm::CombatModeView {
                mod_id: mod_id.clone(),
                title: (solved.manifest.sim.as_ref())
                    .and_then(|sim| sim.mode_title.clone())
                    .unwrap_or_else(|| solved.manifest.name.clone()),
            });
        }
        if !mod_settings
            .iter()
            .any(|existing| existing.mod_id == mod_id)
        {
            let settings = mod_setting_views(&solved.manifest.settings);
            if !settings.is_empty() {
                mod_settings.push(ui::vm::ModSettingsView {
                    mod_id,
                    title: solved.manifest.name.clone(),
                    settings,
                });
            }
        }
    }
    let action_combat_missing = fixed_combat
        || (combat_modes.has_builtin_modes()
            && !combat_modes
                .mode_versions()
                .iter()
                .any(|(id, _)| id == "combat-action"));
    ui::vm::CombatOptionsView {
        ja_missing,
        ja_off: false,
        action_combat_missing,
        combat_mode_fixed: fixed_combat && modes.is_empty(),
        modes,
        mod_settings,
    }
}

/// The Options page's combat modes and mod options for `profile` on this
/// machine, whose games are `discovery`. Real-time combat is greyed when kjk
/// cannot find Jedi Academy, and when `profile` turns it off.
pub fn combat_options_here(
    profile: Option<&crate::profile::LoadedProfile>,
    combat_modes: &sim::CombatModeRegistry,
    discovery: &vfs::Discovery,
) -> ui::vm::CombatOptionsView {
    let here = crate::jedi_academy_here(discovery);
    let state = profile.map_or(here, |loaded| loaded.asked.jedi_academy(here));
    ui::vm::CombatOptionsView {
        ja_off: state == vfs::profile::JediAcademy::Off,
        ..combat_options_view_with_modes(profile, combat_modes, !state.is_on())
    }
}

/// The systems that publish which modes are on. The view mods step after
/// them, so a view mod reads `MODE_ACTIVE` on the frame its mode turns on.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModesPublished;

/// Tracks the last seen `(scene_generation, session_generation, mode_epoch)`
/// tuple from `SceneSwap` and `PresentedSnapshot`. `scene_changed`,
/// `session_changed`, and `mode_changed` stay set for the single frame on which
/// their respective value changes.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModeGeneration {
    pub scene_generation: u32,
    pub session_generation: u32,
    pub mode_epoch: u32,
    pub scene_changed: bool,
    pub session_changed: bool,
    pub mode_changed: bool,
    initialized: bool,
}

/// Edge-generating stealth toggle latch resource triggered by clicking the
/// HUD's `TB_STEALTH` button (`@hud:stealth`). Delegates to
/// [`session::combat_mode::StealthToggleLatch`].
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StealthToggleLatch(pub session::combat_mode::StealthToggleLatch);

impl StealthToggleLatch {
    pub fn request_toggle(&mut self) {
        self.0.request_toggle();
    }

    pub fn next_bit(&mut self, key_held: bool) -> bool {
        self.0.next_bit(key_held)
    }

    /// Applies the stealth latch to `buttons`. While `paused`, a pending HUD
    /// click stays armed until the first running step so a paused step never
    /// drops the pulse (edge case 14c).
    pub fn apply_to_command(&mut self, buttons: &mut u16, paused: bool) {
        if paused {
            return;
        }
        let key_stealth = *buttons & sim::buttons::STEALTH != 0;
        if self.next_bit(key_stealth) {
            *buttons |= sim::buttons::STEALTH;
        } else {
            *buttons &= !sim::buttons::STEALTH;
        }
    }

    pub fn reset(&mut self) {
        self.0.reset();
    }
}

/// Hostile target selected via Classic KOTOR `Q`/`E` cycling while a
/// switchable combat mode is active. Cleared when the combat mode ends or the
/// target dies/vanishes.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ClassicTarget {
    pub entity_id: Option<u32>,
    pub pending_cycle: i8,
}

pub struct CombatModesPlugin;

impl Plugin for CombatModesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CombatModeIds>()
            .init_resource::<ActiveCombatModes>()
            .init_resource::<ActiveModeCapabilities>()
            .init_resource::<ModeGeneration>()
            .init_resource::<HostCameraRig>()
            .init_resource::<ClassicTarget>()
            .init_resource::<StealthToggleLatch>()
            .init_resource::<crate::hud_api::BarUse>()
            .configure_sets(
                PreUpdate,
                (
                    crate::hud_api::ModActionsDispatched
                        .in_set(crate::hud_api::BarUsed)
                        .after(crate::hud_api::Picked)
                        .after(crate::pad::Sampled),
                    crate::hud_api::ActionBarUsed
                        .in_set(crate::hud_api::BarUsed)
                        .after(crate::hud_api::ModActionsDispatched),
                ),
            )
            .add_systems(
                PreUpdate,
                (
                    classic_controls
                        .in_set(crate::pad::Sampled)
                        .after(crate::photo_mode::take_keys),
                    dispatch_mod_actions.in_set(crate::hud_api::ModActionsDispatched),
                    remote_droid_stim
                        .in_set(crate::hud_api::BarUsed)
                        .after(crate::hud_api::ActionBarUsed),
                ),
            )
            .add_systems(
                Update,
                (
                    (
                        track_mode_generation,
                        publish_modes,
                        reset_mode_client_state,
                    )
                        .chain()
                        .in_set(ModesPublished)
                        .before(crate::ui_view::Stepped),
                    cycle_classic_target
                        .after(ModesPublished)
                        .before(crate::view_mods::ViewModsStepped),
                    send_mode_switches.after(crate::ui_view::HudEventsDispatched),
                    send_hud_actions.after(crate::ui_view::HudEventsDispatched),
                    read_rig_input.after(crate::ui_view::Stepped),
                ),
            );
    }
}

/// Dispatches pressed mod action inputs (`ResolvedModInputKind::Action`) to
/// `Outgoing` while play has keyboard focus and the power wheel is closed.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn dispatch_mod_actions(
    actions: Option<Res<crate::pad::Actions>>,
    (mod_actions, mod_keys): (
        Option<Res<crate::pad::ModActions>>,
        Option<Res<crate::settings::ModKeyMap>>,
    ),
    (ui, replies, showing, wheel): (
        Option<Res<Ui>>,
        Option<Res<crate::dialogue_view::ReplyInput>>,
        Option<Res<crate::movie_view::Showing>>,
        Option<Res<crate::hud_api::ActionWheelState>>,
    ),
    presented: Option<Res<PresentedSnapshot>>,
    mut outgoing: Option<ResMut<Outgoing>>,
) {
    if actions.is_none() {
        return;
    }
    let busy = crate::hud_api::input_busy(ui.as_deref(), replies.as_deref(), showing.as_deref());
    let closed = busy || wheel.as_ref().is_some_and(|wheel| wheel.open);
    if closed {
        return;
    }
    let (Some(mod_actions), Some(mod_keys), Some(outgoing)) = (
        mod_actions.as_deref(),
        mod_keys.as_deref(),
        outgoing.as_deref_mut(),
    ) else {
        return;
    };
    let paused = presented
        .as_ref()
        .is_some_and(|presented| presented.0.current().paused_by.is_some());
    for &idx in &mod_actions.pressed {
        if let Some((entry, _)) = mod_keys.entries.get(idx)
            && let session::mod_hooks::ResolvedModInputKind::Action { tag, pause_policy } =
                entry.kind
        {
            outgoing.0.extend(session::mod_hooks::mod_input_actions(
                (entry.mod_index, tag, pause_policy),
                Vec::new(),
                paused,
            ));
        }
    }
}

/// Fires the remote droid's Stim Dart (`sim::buttons::MEDPAC`) from slot 1
/// (`BAR[0]`) when the seat has no living body and flies a remote droid.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn remote_droid_stim(
    actions: Option<Res<crate::pad::Actions>>,
    (ui, replies, showing, wheel): (
        Option<Res<Ui>>,
        Option<Res<crate::dialogue_view::ReplyInput>>,
        Option<Res<crate::movie_view::Showing>>,
        Option<Res<crate::hud_api::ActionWheelState>>,
    ),
    (presented, own): (Option<Res<PresentedSnapshot>>, Option<Res<OwnSeat>>),
    mut bar_use: ResMut<crate::hud_api::BarUse>,
    (mut kept, mut fired): (Local<crate::pad::Bits>, Local<bool>),
) {
    let Some(actions) = actions else {
        if *fired {
            bar_use.buttons &= !sim::buttons::MEDPAC;
            if bar_use.held == Some(0) {
                bar_use.held = None;
            }
            *fired = false;
        }
        return;
    };
    let busy = crate::hud_api::input_busy(ui.as_deref(), replies.as_deref(), showing.as_deref());
    let closed = busy || wheel.as_ref().is_some_and(|wheel| wheel.open);
    let slot0 = crate::settings::BAR[0];
    let bit = crate::pad::bit(slot0);
    let held_in = if actions.held(slot0) { bit } else { 0 };
    let pressed_in = if actions.pressed(slot0) { bit } else { 0 };
    let (held, _) = crate::pad::gate_keys(closed.then_some(0), &mut kept, held_in, pressed_in);
    let is_remote = presented
        .as_ref()
        .zip(own.as_ref())
        .is_some_and(|(presented, own)| {
            let snapshot = presented.0.current();
            snapshot.body(own.0).is_none() && snapshot.remote(own.0).is_some()
        });
    let want_stim = is_remote && held != 0 && bar_use.held.is_none_or(|slot| slot == 0);
    if want_stim {
        bar_use.held = Some(0);
        bar_use.buttons |= sim::buttons::MEDPAC;
        *fired = true;
    } else if *fired {
        bar_use.buttons &= !sim::buttons::MEDPAC;
        if bar_use.held == Some(0) {
            bar_use.held = None;
        }
        *fired = false;
    }
}

/// Compares the current `(SceneSwap.generation, SceneSwap.session_generation,
/// Snapshot.mode_epoch)` tuple with the last seen values and updates
/// [`ModeGeneration`] for this frame.
pub fn track_mode_generation(
    presented: Option<Res<PresentedSnapshot>>,
    swap: Option<Res<crate::sim_host::SceneSwap>>,
    mut mode_gen: ResMut<ModeGeneration>,
) {
    let Some(presented) = presented else {
        *mode_gen = ModeGeneration::default();
        return;
    };
    let scene_gen = swap.as_deref().map_or(0, |s| s.generation);
    let session_gen = swap.as_deref().map_or(0, |s| s.session_generation);
    let mode_epoch = presented.0.current().mode_epoch;
    if !mode_gen.initialized {
        mode_gen.scene_generation = scene_gen;
        mode_gen.session_generation = session_gen;
        mode_gen.mode_epoch = mode_epoch;
        mode_gen.scene_changed = false;
        mode_gen.session_changed = false;
        mode_gen.mode_changed = false;
        mode_gen.initialized = true;
        return;
    }
    mode_gen.scene_changed = scene_gen != mode_gen.scene_generation;
    mode_gen.session_changed = session_gen != mode_gen.session_generation;
    mode_gen.mode_changed = mode_epoch != mode_gen.mode_epoch;
    mode_gen.scene_generation = scene_gen;
    mode_gen.session_generation = session_gen;
    mode_gen.mode_epoch = mode_epoch;
}

/// Resets mode-scoped client resources whenever [`ModeGeneration`] reports a
/// scene change or mode switch. Runs right after `publish_modes` and before
/// HUD, UI, input, view-mod and camera systems.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn reset_mode_client_state(
    mode_gen: Res<ModeGeneration>,
    caps: Res<ActiveModeCapabilities>,
    (mut classic_selection, mut classic_target): (
        Option<ResMut<crate::target_view::ClassicSelection>>,
        ResMut<ClassicTarget>,
    ),
    (mut stealth_latch, mut hud_events, mut mod_cursor): (
        ResMut<StealthToggleLatch>,
        Option<ResMut<crate::view_mods::HudEvents>>,
        Option<ResMut<crate::view_mods::ModCursor>>,
    ),
    (mut wheel, mut picking, mut rig, mut view_runtime): (
        Option<ResMut<crate::hud_api::ActionWheelState>>,
        Option<ResMut<crate::hud_api::ActionPickState>>,
        ResMut<HostCameraRig>,
        Option<ResMut<crate::view_mods::ViewModRuntime>>,
    ),
) {
    if !mode_gen.scene_changed && !mode_gen.session_changed && !mode_gen.mode_changed {
        return;
    }
    if let Some(sel) = classic_selection.as_deref_mut() {
        *sel = Default::default();
    }
    *classic_target = ClassicTarget::default();
    stealth_latch.reset();
    if let Some(events) = hud_events.as_deref_mut() {
        events.view.clear();
        events.hud.clear();
        events.captured = false;
    }
    if let Some(cursor) = mod_cursor.as_deref_mut() {
        *cursor = Default::default();
    }
    if let Some(wheel) = wheel.as_deref_mut() {
        *wheel = Default::default();
    }
    if let Some(picking) = picking.as_deref_mut() {
        *picking = Default::default();
    }
    rig.reset(caps.has(ModeCaps::KOTOR_RIG));
    // Only reset WASM view-mod session circuit breakers on a true session reset
    // (new game, save reload, menu return). Ordinary module transitions are
    // handled by `view_mods::step_view_mods` via `on_scene_swap`, which keeps
    // `disabled_for_session` intact across areas.
    if mode_gen.session_changed
        && let Some(runtime) = view_runtime.as_deref_mut()
    {
        runtime.reset_session();
    }
}

/// The id of Jedi Academy's set of controls (`ui::vm::PadSet`), which
/// Advanced's rules share.
pub const PAD_SET_JA: &str = "ja";
/// The id of the built-in Classic KOTOR mode's set: its mod ID.
pub const PAD_SET_CLASSIC: &str = mod_manager::bus::CLASSIC_MODE;

/// What KOTOR's controls bind by default that Jedi Academy's do not, on the
/// buttons they leave free (`ui::vm::PadSet::defaults`): the pause and the own
/// eyes where the original games have them, and the pages. Switch combat mode is
/// where Jedi Academy's controls have it, so that the same buttons switch back.
const KOTOR_BINDS: [(&str, &str); 5] = [
    ("break", "RightTrigger"),
    ("view", "RightThumb"),
    ("inventory", crate::settings::UNBOUND),
    // KOTOR 2's lightsaber forms; no page of K1's shows it.
    ("next_form", crate::settings::UNBOUND),
    ("previous_form", crate::settings::UNBOUND),
];

/// What a mode giving KOTOR's controls has on the pad besides its own inputs
/// (`combat_rtwp`'s `classic_inputs`): what it binds by default (`KOTOR_BINDS`)
/// and what no binding says.
fn kotor_pad_set() -> ui::vm::PadSet {
    ui::vm::PadSet {
        about: [
            "Based on the original KOTOR controls: choose actions with the D-pad and use them with {a}, so you can pause and plan every move.",
            "Based on the original KOTOR controls: choose actions with the D-pad, and pause to plan every move.",
            "Based on the original controls: pause and plan every move.",
        ]
        .map(String::from)
        .to_vec(),
        sections: (KOTOR_SECTIONS.iter())
            .map(|(name, controls)| {
                let controls = controls.iter().map(|id| id.to_string()).collect();
                (name.to_string(), controls)
            })
            .collect(),
        defaults: KOTOR_BINDS
            .map(|(action, chord)| (action.to_string(), chord.to_string()))
            .to_vec(),
        always: ["break", "view", "switch_combat_mode"]
            .map(String::from)
            .to_vec(),
        notes: vec![
            // `X` queues the target menu's action as `A` does, wherever Use is
            // (the HUD's `navigate_kotor_hud`).
            ui::vm::PadNote {
                on: format!("{}use", ui::vm::PAD_NOTE_ACTION),
                words: "Enemy: Act on target".to_string(),
                chorded: false,
            },
            // The rig's zoom (`feed_rig`).
            ui::vm::PadNote {
                on: "RightThumb".to_string(),
                words: "With {with}, stick up/down: Zoom".to_string(),
                chorded: true,
            },
        ],
        ..Default::default()
    }
}

/// What a mode giving KOTOR's controls makes of the keyboard's bindings:
/// `off`, what the pad leaves out, does nothing on a key either, and of the
/// mode's own `inputs` the pad's alone are left out. With the original games'
/// keys (`classic`, `session::view_rig::resolve_controls`) A and D turn the
/// camera; without them the mode's keys for that (`ORIGINAL_KEYS`) do nothing.
fn kotor_key_set(
    off: &[String],
    inputs: &[&session::mod_hooks::ResolvedModInput],
    classic: bool,
) -> ui::vm::KeySet {
    let idle = inputs.iter().filter(|entry| {
        if entry.input_id.starts_with(KEYS_ALONE) {
            entry.default_key.is_none() || (!classic && ORIGINAL_KEYS.contains(&&*entry.input_id))
        } else {
            entry.default_key.is_none()
        }
    });
    let mut keys = ui::vm::KeySet {
        // The game's Pause beside the mode's own would be a second, and does
        // nothing (`pad::sample`).
        off: (off.iter().cloned())
            .chain(
                (inputs.iter().any(|entry| entry.input_id == PAUSE_KEY))
                    .then(|| "break".to_string()),
            )
            .chain(idle.map(|entry| entry.setting_key.clone()))
            .collect(),
        ..Default::default()
    };
    if classic {
        // Every key as in the other modes but the two whose keys (E and Q)
        // change the target here: Use has none, as R does all of it, and
        // Solo mode has the original games' V (their `keymap.2da`).
        keys.defaults = [("use", crate::settings::UNBOUND), ("solo", "KeyV")]
            .map(|(action, key)| (action.to_string(), key.to_string()))
            .to_vec();
        keys.named = [("left", "Turn camera left"), ("right", "Turn camera right")]
            .map(|(action, name)| (action.to_string(), name.to_string()))
            .to_vec();
    }
    keys
}

/// The sections of the controls of a mode giving KOTOR's
/// (`ui::vm::PadSet::sections`), the pad's and the keyboard's: a fight's, then
/// the two pieces of the original games' interface, and what goes in the
/// game's own sections.
const KOTOR_SECTIONS: [(&str, &[&str]); 6] = [
    (
        "Combat",
        &[
            "target_use",
            "key_target_use",
            "pad_target_prev",
            "pad_target_next",
            "key_target_prev",
            "key_target_next",
            "pad_cancel",
            "queue_cancel",
            "queue_clear",
        ],
    ),
    (
        "Target menu",
        &[
            "key_target_1",
            "key_target_2",
            "key_target_3",
            "target_up",
            "target_down",
            "target_left",
            "target_right",
        ],
    ),
    (
        "Action bar",
        &[
            "key_bar_1",
            "key_bar_2",
            "key_bar_3",
            "key_bar_4",
            "key_bar_5",
            "key_bar_6",
            "use_medpac",
            "bar_use",
            "bar_up",
            "bar_down",
            "bar_left",
            "bar_right",
        ],
    ),
    (
        "Movement",
        &[
            "forward",
            "backward",
            "left",
            "right",
            "key_strafe_left",
            "key_strafe_right",
        ],
    ),
    ("Weapons", &["swap_weapons"]),
    ("Game", &[PAUSE_KEY]),
];

/// A mode's inputs with one of the pad's own that does the same (`pad_cancel`).
const SAME_ON_PAD: [&str; 1] = ["queue_cancel"];

/// The keyboard's pause of a mode giving KOTOR's controls, in place of the
/// game's own (`Action::Break`), which is the pad's alone there.
pub(crate) const PAUSE_KEY: &str = "key_pause";

/// The built-in preset of a mode giving KOTOR's controls for those used to
/// Jedi Academy's. The target menu's three actions are on its attack, its
/// alternate attack and its kick, and the action bar's first four slots on
/// its own, the chord modifier with the face buttons, as the original games'
/// number keys have the seven: each held, the D-pad's up and down choose what
/// it has (`pad::picks_with`). Use stays where it is there too, the jump's
/// button pauses, and the targets are on the triggers as in the mode's
/// Default, with the chord modifier. The D-pad chooses in the target menu and
/// the bar as the mode's does, for those who play it so, and does nothing
/// else, held or not. The Forms are on the bar, as in the mode's Default.
const LIKE_JA: [(&str, &str); 1] = [("break", "South")];
/// Its buttons for the mode's own inputs. Those a game has not (KOTOR 2's
/// weapon sets, its bar's fifth slot) do nothing in it (`Settings::mod_pads`).
const LIKE_JA_OWN: [(&str, &str); 14] = [
    ("key_target_1", "RightTrigger2"),
    ("key_target_2", "LeftTrigger2"),
    ("key_target_3", "RightTrigger"),
    ("key_bar_1", "LB+South"),
    ("key_bar_2", "LB+East"),
    ("key_bar_3", "LB+West"),
    ("key_bar_4", "LB+North"),
    ("key_bar_5", "LB+RightThumb"),
    ("pad_target_prev", "LB+LeftTrigger2"),
    ("pad_target_next", "LB+RightTrigger2"),
    ("bar_use", "LB+RightTrigger"),
    ("queue_clear", "East:Hold"),
    // With LB, View's tap: its long hold there is Switch combat mode, and
    // Co-op ready has the tap while a ready check waits.
    ("swap_weapons", "LB+Select"),
    // Use's button acts on the target as it does.
    ("target_use", crate::settings::UNBOUND),
];

/// `LIKE_JA` for the mode of the inputs `own`.
fn like_ja(own: &[&session::mod_hooks::ResolvedModInput]) -> ui::vm::SetPreset {
    let inputs = LIKE_JA_OWN.iter().filter_map(|(id, chord)| {
        let entry = own.iter().find(|entry| entry.input_id == *id)?;
        Some((
            crate::settings::mod_pad_setting_key(entry),
            chord.to_string(),
        ))
    });
    ui::vm::SetPreset {
        from: String::new(),
        title: "Action Style".to_string(),
        about: [
            "Classic combat with more active controls: attack with {rt}, {lt} and {rb}, and use the action bar with {lb} + {a}, {b}, {x} and {y}.",
            "Classic combat with more active controls: attack with {rt}, {lt} and {rb}, and use the action bar with {lb}.",
            "Classic combat with more active controls: attack with {rt}, {lt} and {rb}.",
            "More active controls: attack with {rt}, {lt} and {rb}.",
        ]
        .map(String::from)
        .to_vec(),
        binds: (LIKE_JA.iter())
            .map(|(name, chord)| (name.to_string(), chord.to_string()))
            .chain(inputs)
            .collect(),
    }
}

/// The starts of the ids of those the original games have on their number
/// keys, which a button may have too, though none does by default: a column
/// of the target menu and a slot of the bar, used at once.
pub(crate) const NUMBERED: [&str; 4] = ["key_target_1", "key_target_2", "key_target_3", "key_bar_"];

/// What a combat mode's controls from scratch (`leaves_out = "all"`) still
/// have of the game's: the way out of the mode and of a conversation, a co-op
/// session's answers, who a watcher follows, and the tools.
const KEPT: [crate::settings::Action; 10] = {
    use crate::settings::Action;
    [
        Action::SwitchCombatMode,
        Action::LeaveTalk,
        Action::AcceptCall,
        Action::EndCall,
        Action::Ready,
        Action::Follow,
        Action::FollowPrevious,
        Action::Report,
        Action::Screenshot,
        Action::Console,
    ]
};

/// The start of the ids of a mode's inputs that are the keyboard's alone.
const KEYS_ALONE: &str = "key_";

/// The sets of controls the controller menu shows (`ui::vm::PadSet`): Jedi
/// Academy's, then each switchable combat mode's that changes the controls
/// (one giving KOTOR's turns off what `pad::classic_mode_suppressed` names;
/// one with controls of its own shows them on its page alone), then each
/// mod's own (`[controls]`), a combat mode's named by it. `modes` names the
/// combat modes (`[sim].mode_title`), and `classic_keys` says that KOTOR's
/// controls have the original games' keys (`combat_options::controls_preset`).
pub fn pad_sets(
    inputs: Option<&crate::settings::ActiveModInputs>,
    ids: &CombatModeIds,
    modes: &[ui::vm::CombatModeView],
    classic_keys: bool,
) -> Vec<ui::vm::PadSet> {
    let Some(inputs) = inputs else {
        return Vec::new();
    };
    let names = |off: &record::LeavesOut| match off {
        record::LeavesOut::Unsaid => (false, Vec::new()),
        record::LeavesOut::All => (true, Vec::new()),
        record::LeavesOut::These(names) => (false, names.clone()),
    };
    let has_controls = |id: &str| (inputs.0.entries.iter()).any(|entry| entry.mod_id == id);
    let mut sets = vec![ui::vm::PadSet {
        id: PAD_SET_JA.to_string(),
        name: ui::strings::SABER_RULES_JA.to_string(),
        binds: true,
        ..Default::default()
    }];
    for spec in inputs.0.sim_modes.iter().filter(|spec| spec.switchable) {
        let Some(id) = ids.0.get(&spec.mod_index) else {
            continue;
        };
        let off: Vec<String> = if spec.caps.contains(ModeCaps::KOTOR_CONTROLS) {
            (crate::settings::ACTIONS.iter())
                .filter(|(action, ..)| crate::pad::classic_mode_suppressed(*action))
                .map(|(_, name, ..)| name.to_string())
                .collect()
        } else {
            Vec::new()
        };
        if off.is_empty() && !has_controls(id) {
            continue;
        }
        let mut off = off;
        if spec.caps.contains(ModeCaps::KOTOR_CONTROLS) {
            off.extend(
                (crate::settings::ACTIONS.iter())
                    .filter(|(action, ..)| crate::pad::classic_mode_inert(*action))
                    .map(|(_, name, ..)| name.to_string()),
            );
        }
        // Under KOTOR's camera (`ModeCaps::KOTOR_RIG`) the camera's zoom
        // and its shoulder do nothing (`camera_tune`).
        if spec.caps.contains(ModeCaps::KOTOR_RIG) {
            use crate::settings::Action;
            let inert = [Action::ZoomIn, Action::ZoomOut, Action::SwapShoulder];
            off.extend(
                (crate::settings::ACTIONS.iter())
                    .filter(|(action, ..)| inert.contains(action))
                    .map(|(_, name, ..)| name.to_string()),
            );
        }
        let own: Vec<_> = (inputs.0.entries.iter())
            .filter(|entry| entry.mod_id == *id)
            .collect();
        // K1 has no lightsaber forms. Its weapon set has no key either, which
        // tells the two games' inputs apart.
        let two_sets = (own.iter())
            .any(|entry| entry.input_id == "swap_weapons" && entry.default_key.is_some());
        if spec.caps.contains(ModeCaps::KOTOR_CONTROLS) && !two_sets {
            off.extend(["next_form", "previous_form"].map(String::from));
        }
        // A mode giving KOTOR's controls has actions the game sends itself
        // with what they act on (Move to point, Use item, its autopauses'
        // signals): with no binding by default, a button could send none
        // of that, and the menu leaves them out. So are the keyboard's alone.
        if spec.caps.contains(ModeCaps::KOTOR_CONTROLS) {
            off.extend(
                (own.iter())
                    .filter(|entry| {
                        (entry.input_id.starts_with(KEYS_ALONE)
                            && !(NUMBERED.iter().any(|id| entry.input_id.starts_with(id))
                                && entry.default_key.is_some()))
                            || SAME_ON_PAD.contains(&&*entry.input_id)
                            || (entry.default_key.is_none()
                                && entry.default_gamepad.is_none()
                                && matches!(
                                    entry.kind,
                                    session::mod_hooks::ResolvedModInputKind::Action { .. }
                                ))
                    })
                    .copied()
                    .map(crate::settings::mod_pad_setting_key),
            );
        }
        let kotor = spec.caps.contains(ModeCaps::KOTOR_CONTROLS);
        sets.push(ui::vm::PadSet {
            keys: if kotor {
                kotor_key_set(&off, &own, classic_keys)
            } else {
                ui::vm::KeySet::default()
            },
            id: id.clone(),
            // Shorter here, in a box beside the title: one with KOTOR's controls
            // need not say so ("Classic (RTwP)").
            name: (modes.iter().find(|mode| mode.mod_id == *id)).map_or_else(
                || id.clone(),
                |mode| match kotor {
                    true => mode.title.replace(" KOTOR", ""),
                    false => mode.title.clone(),
                },
            ),
            off,
            all_off: false,
            own: (own.iter())
                .flat_map(|entry| {
                    let key = crate::settings::mod_pad_setting_key(entry);
                    let named = |chord: &Option<String>| {
                        chord
                            .clone()
                            .unwrap_or_else(|| crate::settings::UNBOUND.to_string())
                    };
                    let guns = format!("{}{key}", crate::settings::PAD_GUN_PREFIX);
                    [
                        (key, named(&entry.default_gamepad)),
                        (guns, named(&entry.default_gamepad_guns)),
                    ]
                })
                .collect(),
            picks: (own.iter())
                .filter(|entry| kotor && NUMBERED.iter().any(|id| entry.input_id.starts_with(id)))
                .map(|entry| crate::settings::mod_pad_setting_key(entry))
                .collect(),
            pick_steps: ["target_up", "target_down"].map(|id| {
                (own.iter().find(|entry| entry.input_id == id)).map_or_else(String::new, |entry| {
                    crate::settings::mod_pad_setting_key(entry)
                })
            }),
            presets: kotor.then(|| like_ja(&own)).into_iter().collect(),
            binds: true,
            mods: vec![id.clone()],
            ..if kotor {
                kotor_pad_set()
            } else {
                ui::vm::PadSet::default()
            }
        });
    }
    for own in &inputs.0.control_sets {
        let (all_off, mut off) = names(&own.leaves_out);
        for name in (off.iter()).filter(|name| {
            !crate::settings::ACTIONS
                .iter()
                .any(|(_, own, ..)| own == name)
        }) {
            warn!(
                "{}: `[controls].leaves_out` names {name:?}, no control of the game's",
                own.mod_id
            );
        }
        // A combat mode's from scratch: none but those it gives a button or a key,
        // and what no player can do without (`KEPT`).
        if all_off && sets.iter().any(|set| set.id == own.mod_id) {
            let given = |name: &str| {
                (own.gamepad.iter().chain(&own.keys).chain(&own.gamepad_guns))
                    .any(|(of, bound)| of == name && bound != crate::settings::UNBOUND)
            };
            off = (crate::settings::ACTIONS.iter())
                .filter(|(action, name, ..)| !KEPT.contains(action) && !given(name))
                .map(|(_, name, ..)| name.to_string())
                .collect();
        }
        // With no power wheel, nothing opens what acts only in it.
        let named = |of: crate::settings::Action| {
            (crate::settings::ACTIONS.iter())
                .filter(move |(action, ..)| *action == of)
                .map(|(_, name, ..)| name.to_string())
        };
        if named(crate::settings::Action::Wheel).any(|wheel| off.contains(&wheel)) {
            for step in crate::pad::WHEEL_ONLY.into_iter().flat_map(named) {
                if !off.contains(&step) {
                    off.push(step);
                }
            }
        }
        let inputs_of = |id: &str| {
            (inputs.0.entries.iter())
                .any(|entry| entry.mod_id == own.mod_id && entry.input_id == id)
        };
        let notes = own_notes(own, inputs_of);
        let sections = own_sections(own, inputs_of);
        let title = (inputs.0.entries.iter())
            .find(|entry| entry.mod_id == own.mod_id)
            .map_or("", |entry| entry.mod_name.as_str());
        let shorter = own_shorter(own, title);
        match sets.iter_mut().find(|set| set.id == own.mod_id) {
            Some(set) => {
                set.guns = own.guns;
                // Its own movement has the stick and the keys, whatever it shows.
                let walks = |name: &str| {
                    (crate::settings::ACTIONS.iter())
                        .any(|(of, own, ..)| *own == name && crate::settings::STICK.contains(of))
                };
                set.stops = (off.iter())
                    .filter(|name| !(own.moves && walks(name)))
                    .cloned()
                    .collect();
                set.still = ["forward", "backward", "left", "right"]
                    .iter()
                    .all(|way| set.stops.iter().any(|stop| stop == way));
                over(&mut set.defaults, own_defaults(own, false));
                over(
                    &mut set.defaults,
                    own_guns(&own.mod_id, &own.gamepad_guns, inputs_of),
                );
                set.weapons = record::CONTROL_WEAPON_NAMES.map(|of| {
                    (own.names.iter().find(|(name, _)| name == of))
                        .map_or_else(String::new, |(_, words)| words.clone())
                });
                set.names = (own.names.iter())
                    .filter(|(name, _)| !record::CONTROL_WEAPON_NAMES.contains(&name.as_str()))
                    .cloned()
                    .collect();
                for (name, _) in &set.names {
                    if !(crate::settings::ACTIONS.iter()).any(|(_, own, ..)| own == name) {
                        warn!(
                            "{}: `[controls.names]` has {name:?}, no control of the game's",
                            own.mod_id
                        );
                    }
                }
                over(&mut set.keys.defaults, own_defaults(own, true));
                set.notes.extend(notes);
                set.sections.extend(sections);
                set.presets.extend(own_presets(
                    &own.mod_id,
                    &own.mod_id,
                    &own.presets,
                    inputs_of,
                ));
                if !own.about.is_empty() {
                    set.about.clone_from(&own.about);
                }
                for name in &off {
                    if !set.keys.off.contains(name) {
                        set.keys.off.push(name.clone());
                    }
                }
                set.name = own.name.clone();
                set.shorter = shorter;
                for name in off {
                    if !set.off.contains(&name) {
                        set.off.push(name);
                    }
                }
            }
            None => sets.push(ui::vm::PadSet {
                id: own.mod_id.clone(),
                name: own.name.clone(),
                keys: ui::vm::KeySet {
                    off: off.clone(),
                    ..Default::default()
                },
                off,
                all_off,
                notes,
                sections,
                shorter,
                mods: vec![own.mod_id.clone()],
                ..Default::default()
            }),
        }
    }
    for own in &inputs.0.mode_presets {
        let id = control_mode_id(&own.preset.mode);
        let Some(set) = sets.iter_mut().find(|set| set.binds && set.id == id) else {
            warn!(
                "{}: `[[controls.presets]]` {:?} is for {:?}, no combat mode there is",
                own.mod_id, own.preset.name, own.preset.mode
            );
            continue;
        };
        let inputs_of = |input: &str| {
            (inputs.0.entries.iter()).any(|entry| entry.mod_id == id && entry.input_id == input)
        };
        let made = own_presets(
            &own.mod_id,
            id,
            std::slice::from_ref(&own.preset),
            inputs_of,
        );
        set.presets
            .extend(made.into_iter().map(|preset| ui::vm::SetPreset {
                from: own.mod_name.clone(),
                ..preset
            }));
        if !own.shorter.is_empty() && !set.shorter.iter().any(|(name, _)| *name == own.preset.name)
        {
            (set.shorter).push((own.preset.name.clone(), own.shorter.clone()));
        }
    }
    sets
}

/// The set of controls (`ui::vm::PadSet::id`) that a preset's `mode` names
/// (`record::ControlPreset::mode`).
pub(crate) fn control_mode_id(mode: &str) -> &str {
    match mode {
        record::CONTROL_MODE_JA => PAD_SET_JA,
        record::CONTROL_MODE_CLASSIC => PAD_SET_CLASSIC,
        id => id,
    }
}

/// The `mode` that names the set of controls `id` (`control_mode_id`).
pub(crate) fn control_mode_name(id: &str) -> &str {
    match id {
        PAD_SET_JA => record::CONTROL_MODE_JA,
        PAD_SET_CLASSIC => record::CONTROL_MODE_CLASSIC,
        id => id,
    }
}

/// The shorter wordings of the names of the set `own`, by the name in full: as
/// the mod says, and what the menu names after the set as the set is, "Starship
/// Default" as "Ship Default". The section of its controls that are in none is
/// named after the mod (`title`): as the set, where that is shorter.
fn own_shorter(
    own: &session::mod_hooks::ResolvedControlSet,
    title: &str,
) -> Vec<(String, Vec<String>)> {
    let mut all = own.shorter.clone();
    let of_set = (all.iter())
        .find(|(name, _)| *name == own.name)
        .map_or_else(Vec::new, |(_, forms)| forms.clone());
    if !of_set.is_empty() {
        for last in ui::screens::control_sets::NAMED_AFTER {
            all.push((
                format!("{} {last}", own.name),
                of_set.iter().map(|form| format!("{form} {last}")).collect(),
            ));
        }
    }
    let shorter: Vec<String> = (std::iter::once(&own.name).chain(&of_set))
        .filter(|name| name.chars().count() < title.chars().count())
        .cloned()
        .collect();
    if !shorter.is_empty() && !all.iter().any(|(name, _)| name == title) {
        all.push((title.to_string(), shorter));
    }
    all
}

/// `defaults` with `own` in place of what they say of the same actions.
fn over(defaults: &mut Vec<(String, String)>, own: Vec<(String, String)>) {
    defaults.retain(|(name, _)| !own.iter().any(|(own, _)| own == name));
    defaults.extend(own);
}

/// The buttons, or with `keys` the keys, the set `own` gives the game's own
/// controls by default (`[controls.gamepad]`, `[controls.keys]`), as the
/// settings name them. One that is no control of the game's, or no button or
/// key, is left out, and the log says so.
fn own_defaults(own: &session::mod_hooks::ResolvedControlSet, keys: bool) -> Vec<(String, String)> {
    let (table, given) = if keys {
        ("keys", &own.keys)
    } else {
        ("gamepad", &own.gamepad)
    };
    (given.iter())
        .filter_map(|(name, bound)| {
            let known = (crate::settings::ACTIONS.iter()).any(|(_, own, ..)| own == name);
            let named = if bound == crate::settings::UNBOUND {
                Some(bound.clone())
            } else if keys {
                crate::settings::mod_key_binding(bound).map(|binding| binding.name())
            } else {
                named_chords(bound)
            };
            let found = named.filter(|_| known);
            if found.is_none() {
                warn!(
                    "{}: `[controls.{table}]` has {name} = {bound:?}, no control of the game's or no binding",
                    own.mod_id
                );
            }
            Some((name.clone(), found?))
        })
        .collect()
}

/// The control that `name` is in the tables of the set of controls `set`, as
/// the settings name it: one of the game's, or one of the set's `inputs`
/// (`settings::own_input`).
fn named_control(set: &str, name: &str, inputs: impl Fn(&str) -> bool) -> Option<String> {
    if crate::settings::games_control(name) {
        return Some(name.to_string());
    }
    crate::settings::own_input(name, inputs)
        .map(|id| format!("{}{set}.{id}", ui::screens::control_sets::MOD_PAD))
}

/// The buttons the mod `id` gives the game's own controls with a gun
/// (`gamepad_guns`), as the settings name them; `none` for its button with any
/// weapon alone. One that is no control or no button is left out, and the log
/// says so.
fn own_guns(
    id: &str,
    given: &[(String, String)],
    inputs: impl Fn(&str) -> bool,
) -> Vec<(String, String)> {
    (given.iter())
        .filter_map(|(name, bound)| {
            let own = named_control(id, name, &inputs);
            let chord = if bound == crate::settings::UNBOUND {
                Some(crate::settings::GUN_SAME.to_string())
            } else {
                named_chords(bound)
            };
            let found = own.zip(chord);
            if found.is_none() {
                warn!("{id}: `gamepad_guns` has {name} = {bound:?}, no control or no button");
            }
            let (own, chord) = found?;
            Some((format!("{}{own}", crate::settings::PAD_GUN_PREFIX), chord))
        })
        .collect()
}

/// The mod `id`'s `presets` (`[[controls.presets]]`) for the set of controls
/// `set`, of the game's own controls, the chord modifier and the set's `inputs`.
/// A name or a button that is neither is left out, and the log says so.
fn own_presets(
    id: &str,
    set: &str,
    presets: &[record::ControlPreset],
    inputs: impl Fn(&str) -> bool,
) -> Vec<ui::vm::SetPreset> {
    let bind = |(name, bound): &(String, String)| {
        if name == record::CONTROL_MODIFIER {
            let found = crate::settings::preset_modifier(bound);
            if found.is_none() {
                warn!("{id}: `[[controls.presets]]` has {name} = {bound:?}, no button");
            }
            return found;
        }
        let key = named_control(set, name, &inputs);
        let chord = if bound == crate::settings::UNBOUND {
            Some(bound.clone())
        } else {
            named_chords(bound)
        };
        let found = key.zip(chord);
        if found.is_none() {
            warn!("{id}: `[[controls.presets]]` has {name} = {bound:?}, no control or no button");
        }
        found
    };
    (presets.iter())
        .map(|preset| ui::vm::SetPreset {
            title: preset.name.clone(),
            from: String::new(),
            about: preset.about.clone(),
            binds: (preset.gamepad.iter().filter_map(bind))
                .chain(own_guns(set, &preset.gamepad_guns, &inputs))
                .collect(),
        })
        .collect()
}

/// The sections the set `own` lists its controls in (`[[controls.sections]]`),
/// of the game's own controls and the mod's `inputs`. A name that is neither is
/// left out, and the log says so.
fn own_sections(
    own: &session::mod_hooks::ResolvedControlSet,
    inputs: impl Fn(&str) -> bool,
) -> Vec<(String, Vec<String>)> {
    let known = |name: &&String| {
        let known =
            inputs(name) || (crate::settings::ACTIONS.iter()).any(|(_, own, ..)| own == name);
        if !known {
            warn!(
                "{}: `[[controls.sections]]` names {name:?}, no control",
                own.mod_id
            );
        }
        known
    };
    (own.sections.iter())
        .map(|section| {
            let controls = section.controls.iter().filter(known).cloned().collect();
            (section.name.clone(), controls)
        })
        .collect()
}

/// The buttons `raw` names (`RT, LB+Y:Hold`), as the settings do.
fn named_chords(raw: &str) -> Option<String> {
    crate::settings::mod_pad_chords(raw).map(|chords| crate::settings::chords_name(&chords))
}

/// The lines the set `own` adds to buttons (`[[controls.notes]]`): on a
/// control of the game's, on one of the mod's `inputs`, or on a button, alone
/// or with the chord modifier. One on none of these is left out, and the log
/// says so.
fn own_notes(
    own: &session::mod_hooks::ResolvedControlSet,
    inputs: impl Fn(&str) -> bool,
) -> Vec<ui::vm::PadNote> {
    let note = |on: String, words: &str| ui::vm::PadNote {
        on,
        words: words.to_string(),
        chorded: false,
    };
    (own.notes.iter())
        .filter_map(|given| {
            let action = ui::vm::PAD_NOTE_ACTION;
            if (crate::settings::ACTIONS.iter()).any(|(_, own, ..)| *own == given.on) {
                return Some(note(format!("{action}{}", given.on), &given.text));
            }
            if inputs(&given.on) {
                let on = format!(
                    "{action}{}{}.{}",
                    ui::screens::control_sets::MOD_PAD,
                    own.mod_id,
                    given.on
                );
                return Some(note(on, &given.text));
            }
            let chord = crate::settings::mod_pad_chord(&given.on).filter(|chord| {
                !chord.held
                    && chord
                        .modifier
                        .is_none_or(|with| with == crate::pad::DEFAULT_MODIFIER)
            });
            let Some(chord) = chord else {
                warn!(
                    "{}: `[[controls.notes]]` is on {:?}, no control or button",
                    own.mod_id, given.on
                );
                return None;
            };
            let button = crate::pad::button_name(chord.button).to_string();
            Some(if chord.modifier.is_some() {
                ui::vm::PadNote {
                    chorded: true,
                    ..note(button, &format!("With {{with}}: {}", given.text))
                }
            } else {
                note(button, &given.text)
            })
        })
        .collect()
}

/// The sets of controls of the built-in combat modes among `inputs`, named by
/// `modes`, for a test of the menu with no game round it.
pub fn builtin_pad_sets(
    inputs: &session::mod_hooks::ModInputs,
    modes: &[ui::vm::CombatModeView],
) -> Vec<ui::vm::PadSet> {
    let ids = CombatModeIds(
        (inputs.entries.iter())
            .map(|entry| (entry.mod_index, entry.mod_id.clone()))
            .collect(),
    );
    pad_sets(
        Some(&crate::settings::ActiveModInputs(inputs.clone())),
        &ids,
        modes,
        true,
    )
}

/// The controls of the built-in combat `modes` and those modes' ids, for the
/// main menu: with no session, its pages of controls have each mode's set
/// (`pad_sets`). `tsl` says that the menu shows KOTOR 2.
pub(crate) fn menu_controls(
    modes: &sim::CombatModeRegistry,
    tsl: bool,
) -> (crate::settings::ActiveModInputs, CombatModeIds) {
    let mut inputs = session::mod_hooks::ModInputs::default();
    inputs.merge_combat_modes(modes, tsl);
    (
        crate::settings::ActiveModInputs(inputs),
        CombatModeIds::of(None, modes),
    )
}

/// Reads which switchable and built-in modes are active and publishes them on
/// the UI data bus, in `ActiveCombatModes` and in `ActiveModeCapabilities`.
/// The bus says whether an active mode provides KOTOR's HUD and KOTOR's
/// controls, and which mod provides the HUD
/// (`ui::bus::UiDataBus::populate_mode_parts`).
fn publish_modes(
    presented: Option<Res<PresentedSnapshot>>,
    inputs: Option<Res<crate::settings::ActiveModInputs>>,
    ids: Res<CombatModeIds>,
    (mut active, mut caps): (ResMut<ActiveCombatModes>, ResMut<ActiveModeCapabilities>),
    ui: Option<ResMut<Ui>>,
    mut base_fixed: Local<Option<bool>>,
    mut sets_of: Local<Option<(Vec<ui::vm::CombatModeView>, bool)>>,
) {
    let (now, caps_now) = match (presented.as_deref(), inputs.as_deref()) {
        (Some(presented), Some(inputs)) => {
            let on = &presented.0.current().active_sim_modes;
            let specs = &inputs.0.sim_modes;
            let now = (ids.0.iter())
                .filter(|(index, _)| {
                    specs.iter().any(|spec| {
                        spec.mod_index == **index
                            && (!spec.switchable
                                || session::combat_mode::mode_active(**index, specs, on))
                    })
                })
                .map(|(_, id)| id.clone())
                .collect();
            (now, ActiveModeCapabilities::of(specs, on, &ids))
        }
        _ => (Vec::new(), ActiveModeCapabilities::default()),
    };
    if active.0 != now {
        info!(target: "session", modes = ?now, "the combat modes in use changed");
        active.0 = now;
    }
    if *caps != caps_now {
        *caps = caps_now;
    }
    if let Some(mut ui) = ui {
        let base = *base_fixed.get_or_insert(ui.vm.combat.combat_mode_fixed);
        let session_fixed = inputs.as_deref().is_some_and(|inputs| {
            inputs
                .0
                .sim_modes
                .iter()
                .any(|spec| !spec.switchable && spec.caps.contains(ModeCaps::COMBAT_ACTION))
                && !inputs.0.sim_modes.iter().any(|spec| spec.switchable)
        });
        let fixed = base || session_fixed;
        if ui.vm.combat.combat_mode_fixed != fixed {
            ui.vm.combat.combat_mode_fixed = fixed;
        }
        let known = ids.0.values().map(String::as_str);
        let bus = &mut ui.vm.bus;
        bus.populate_modes(known, active.0.iter().map(String::as_str));
        bus.populate_mode_parts(
            caps.provider(ModeCaps::KOTOR_HUD),
            caps.has(ModeCaps::KOTOR_CONTROLS),
        );
        // The controller menu's sets of controls, made again only when what
        // they are made of changes, and the one in force. With no game on
        // (the main menu), the Combat Mode setting's.
        let classic_keys = session::view_rig::ControlsPreset::parse(controls_preset(&ui.vm))
            == session::view_rig::ControlsPreset::Classic;
        if inputs.as_ref().is_some_and(|inputs| inputs.is_changed())
            || ids.is_changed()
            || ui.vm.pad_sets.is_empty()
            || !(sets_of.as_ref())
                .is_some_and(|(modes, keys)| *modes == ui.vm.combat.modes && *keys == classic_keys)
        {
            let sets = pad_sets(inputs.as_deref(), &ids, &ui.vm.combat.modes, classic_keys);
            ui.vm.pad_sets = sets;
            *sets_of = Some((ui.vm.combat.modes.clone(), classic_keys));
        }
        // Jedi Academy's and the Advanced rules share their controls, named
        // by the rules chosen.
        let rules = pad_set_rules(&ui.vm);
        if ui.vm.pad_sets.first().is_some_and(|set| set.name != rules) {
            ui.vm.pad_sets[0].name = rules.to_string();
        }
        let chosen = match (presented.is_none(), combat_choice(&ui.vm)) {
            (true, CombatChoice::Mod(mod_id)) => vec![mod_id],
            (true, _) => Vec::new(),
            (false, _) => active.0.clone(),
        };
        let set = (chosen.into_iter())
            .find(|id| ui.vm.pad_sets.iter().any(|set| set.id == *id))
            .unwrap_or_else(|| PAD_SET_JA.to_string());
        if ui.vm.pad_set != set {
            ui.vm.pad_set = set;
        }
    }
}

/// The name of the controls Jedi Academy's rules and the Advanced rules
/// share: the rules' of the session, else of the setting.
fn pad_set_rules(vm: &ui::vm::ViewModel) -> &'static str {
    let rules =
        (vm.session_rules.as_deref()).or(vm.settings.get(SABER_RULES_KEY).map(String::as_str));
    if rules == Some(MODE_ADVANCED) {
        ui::strings::SABER_RULES_ADVANCED
    } else {
        ui::strings::SABER_RULES_JA
    }
}

/// The Jedi Academy or Advanced choice that the saber rules in force name:
/// the session's own rules, else the saber rules setting. Switch Combat Mode
/// goes back to this choice when it turns a mod's mode off.
///
/// None while the run holds saber rules from the command line
/// (`settings::SABER_RULES_HELD`). Those rules hold for this run only, so
/// the key then saves no combat mode at all (`switch_writes`).
fn rules_choice(vm: &ui::vm::ViewModel) -> Option<CombatChoice> {
    let held = vm.settings.get(crate::settings::SABER_RULES_HELD);
    if held.is_some_and(|held| held == "true") {
        return None;
    }
    let rules =
        (vm.session_rules.as_deref()).or(vm.settings.get(SABER_RULES_KEY).map(String::as_str));
    Some(if rules == Some(MODE_ADVANCED) {
        CombatChoice::Advanced
    } else {
        CombatChoice::JediAcademy
    })
}

/// The Combat Mode setting's new value after the Switch Combat Mode key sent
/// `sent`. The key turns on one mod's mode, which becomes the choice, or
/// turns every mode off, which makes the saber rules' choice (`off`) the
/// choice. None when the key sent nothing.
fn switched_choice(
    sent: &[sim::action::Action],
    ids: &CombatModeIds,
    off: CombatChoice,
) -> Option<CombatChoice> {
    let turned_on = sent.iter().find_map(|action| match action {
        sim::action::Action::SetModMode {
            mod_index,
            active: true,
        } => ids.0.get(mod_index).cloned(),
        _ => None,
    });
    match turned_on {
        Some(mod_id) => Some(CombatChoice::Mod(mod_id)),
        None => (!sent.is_empty()).then_some(off),
    }
}

/// The new Combat Mode choice and the settings that the Switch Combat Mode
/// key writes after it sent `sent`, with the screens' view `vm`. None when
/// the key sent nothing, or while the run holds saber rules from the
/// command line (`rules_choice`).
fn switch_writes(
    vm: &ui::vm::ViewModel,
    sent: &[sim::action::Action],
    ids: &CombatModeIds,
) -> Option<(CombatChoice, Vec<(String, String)>)> {
    let off = rules_choice(vm)?;
    let next = switched_choice(sent, ids, off.clone())?;
    let settings = if next == off {
        combat_choice_settings(vm, &off)
    } else {
        vec![(COMBAT_MODE_KEY.to_string(), next.value().to_string())]
    };
    Some((next, settings))
}

/// Finding 14 of the real-time regression review. The Switch Combat Mode
/// key saves no combat mode while the run holds saber rules from the
/// command line.
///
/// In a normal run, the key that turns a mod's mode off saves the mode of
/// the saber rules, and the key that turns it on saves the mod's mode. In a
/// run started with `--saber-rules`, neither press saves anything.
#[cfg(feature = "probes")]
pub fn switch_writes_probes() -> sim::probe::Checks {
    const MODE: &str = "test.classic_mode";
    let ids = CombatModeIds([(0, MODE.to_string())].into());
    let press = |active| {
        [sim::action::Action::SetModMode {
            mod_index: 0,
            active,
        }]
    };
    let vm = |held: bool| {
        let mut vm = ui::vm::ViewModel {
            session_rules: Some(MODE_ADVANCED.to_string()),
            ..ui::vm::ViewModel::default()
        };
        vm.settings
            .insert(SABER_RULES_KEY.to_string(), "ja".to_string());
        if held {
            vm.settings.insert(
                crate::settings::SABER_RULES_HELD.to_string(),
                "true".to_string(),
            );
        }
        vm
    };
    let writes = |held: bool, active: bool| {
        switch_writes(&vm(held), &press(active), &ids).map(|(_, settings)| settings)
    };
    let saved = |value: &str| Some(vec![(COMBAT_MODE_KEY.to_string(), value.to_string())]);
    let normal = (writes(false, false), writes(false, true));
    let held = (writes(true, false), writes(true, true));
    vec![
        (
            "F7 saves the combat mode in a normal run",
            sim::probe::check(
                normal == (saved(MODE_ADVANCED), saved(MODE)),
                format!("off {:?}, on {:?}", normal.0, normal.1),
            ),
        ),
        (
            "F7 saves no combat mode in a run with --saber-rules",
            sim::probe::check(
                held == (None, None),
                format!("off {:?}, on {:?}", held.0, held.1),
            ),
        ),
    ]
}

/// The feedback line shown when a mode switch is delayed by a blocking state.
fn pending_switch_feedback(snapshot: &sim::Snapshot) -> &'static str {
    if !snapshot.talk.conversations.is_empty() {
        "The combat mode will change when the conversation ends."
    } else if snapshot.minigame.is_some() {
        "The combat mode will change when the minigame ends."
    } else if snapshot.pazaak_of(Seat(0)).is_some() {
        "The combat mode will change when the Pazaak game ends."
    } else if snapshot.transition.is_some() {
        "The combat mode will change when the area loads."
    } else {
        "The combat mode will change when the current activity ends."
    }
}

/// The first seat's `SetModMode` actions: the Combat Mode option's choice
/// when a session starts, after a scene reload, or when the option changes,
/// and the Switch Combat Mode key.
///
/// The game remembers the mode the key switches to. The key also writes the
/// new mode into the Combat Mode setting, which is saved. A load or a new
/// session then starts in the mode the player used last. A run that holds
/// saber rules from the command line saves no mode (`switch_writes`).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn send_mode_switches(
    actions: Option<Res<crate::pad::Actions>>,
    (mut ui, replies, showing): (
        Option<ResMut<Ui>>,
        Option<Res<crate::dialogue_view::ReplyInput>>,
        Option<Res<crate::movie_view::Showing>>,
    ),
    (presented, own, mode_gen): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<OwnSeat>>,
        Option<Res<ModeGeneration>>,
    ),
    inputs: Option<Res<crate::settings::ActiveModInputs>>,
    ids: Res<CombatModeIds>,
    (mut outgoing, mut intents): (
        Option<ResMut<Outgoing>>,
        Option<ResMut<crate::ui_view::UiIntents>>,
    ),
    (mut applied, mut last_pending): (Local<Option<String>>, Local<Option<sim::PendingModeSwitch>>),
) {
    let (Some(presented), Some(own), Some(inputs)) = (presented, own, inputs) else {
        *applied = None;
        *last_pending = None;
        return;
    };
    let scene_changed = mode_gen.as_deref().is_some_and(|g| g.scene_changed);
    if scene_changed {
        // Clear `applied` only on a scene change (load / reload / area swap),
        // never on an ordinary mode switch (case 16).
        *applied = None;
        *last_pending = None;
    }
    let snapshot = presented.0.current();
    let pressed = actions
        .as_deref()
        .is_some_and(|actions| actions.pressed(crate::settings::Action::SwitchCombatMode));
    let busy = crate::hud_api::input_busy(ui.as_deref(), replies.as_deref(), showing.as_deref());

    // Notify the player once whenever a pending mode switch becomes active.
    if snapshot.pending_mode_switch != *last_pending {
        *last_pending = snapshot.pending_mode_switch;
        if snapshot.pending_mode_switch.is_some()
            && let Some(ui) = ui.as_deref_mut()
        {
            ui.vm
                .feedback
                .push(pending_switch_feedback(snapshot).into());
        }
    }

    if ids.0.is_empty() || !inputs.0.sim_modes.iter().any(|spec| spec.switchable) {
        if pressed
            && !busy
            && let Some(ui) = ui.as_deref_mut()
        {
            let message = if ui.vm.combat.ja_off {
                "Jedi Academy is off in this profile. Turn it on to play real-time combat."
            } else if ui.vm.combat.ja_missing {
                "Install Jedi Academy to switch to real-time combat."
            } else {
                "This session is locked to Classic KOTOR."
            };
            ui.vm.feedback.push(message.into());
        }
        return;
    }
    // Only the host (seat 0) may switch the combat mode. A guest pressing F7
    // receives feedback and sends nothing.
    if own.0 != Seat(0) {
        if pressed
            && !busy
            && let Some(ui) = ui.as_deref_mut()
        {
            ui.vm
                .feedback
                .push("Only the host can change the combat mode.".into());
        }
        return;
    }
    let Some(mut ui) = ui else {
        return;
    };
    // Whole party dead: refuse F7 with feedback and send nothing.
    if snapshot.lost.is_some() {
        if pressed && !busy {
            ui.vm
                .feedback
                .push("The combat mode cannot change now.".into());
        }
        return;
    }
    let vm = &ui.vm;
    let choice = combat_choice(vm);
    let preferred = match &choice {
        CombatChoice::Mod(mod_id) => ids.index_of(mod_id),
        CombatChoice::JediAcademy | CombatChoice::Advanced => None,
    };
    let specs = &inputs.0.sim_modes;
    let on = &snapshot.active_sim_modes;
    let mut sent = Vec::new();
    if applied.as_deref() != Some(choice.value()) {
        *applied = Some(choice.value().to_string());
        sent = session::combat_mode::set_mode_actions(preferred, specs, on);
    } else if pressed && !busy {
        sent = session::combat_mode::switch_mode_actions(preferred, specs, on);
        // While nothing is written, the setting still names `choice`, which
        // `applied` already holds, so the unchanged setting sends nothing.
        if let Some((next, settings)) = switch_writes(vm, &sent, &ids) {
            // Mirror the setting change into `ui.vm.settings` immediately as
            // well as emitting `Intent::Setting` so the very next frame's
            // `combat_choice` sees `next` even before `UiIntents` is drained;
            // otherwise frame N+1 would see the stale setting and immediately
            // send the inverse `SetModMode`.
            *applied = Some(next.value().to_string());
            for (key, value) in settings {
                ui.vm.settings.insert(key.clone(), value.clone());
                if let Some(intents) = intents.as_deref_mut() {
                    intents.0.push(ui::intent::Intent::Setting(key, value));
                }
            }
        }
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
/// swaps the weapon sets. The stealth button (`TB_STEALTH` / `@hud:stealth`)
/// arms [`StealthToggleLatch`] so the next simulation tick emits a rising
/// edge on `sim::buttons::STEALTH`.
fn send_hud_actions(
    mut events: ResMut<crate::view_mods::HudEvents>,
    (presented, own): (Option<Res<PresentedSnapshot>>, Option<Res<OwnSeat>>),
    mut outgoing: Option<ResMut<Outgoing>>,
    mut stealth_latch: ResMut<StealthToggleLatch>,
) {
    if events.hud.is_empty() {
        return;
    }
    let asked = std::mem::take(&mut events.hud);
    let snapshot = presented.as_deref().map(|p| p.0.current());
    for action in asked {
        match action {
            ui::bus::HudAction::Stealth => {
                stealth_latch.request_toggle();
            }
            ui::bus::HudAction::Pause => {
                if let (Some(snapshot), Some(outgoing)) = (snapshot, outgoing.as_deref_mut()) {
                    outgoing.0.push(crate::party_calls::break_call(snapshot));
                }
            }
            ui::bus::HudAction::Solo => {
                if let (Some(snapshot), Some(own), Some(outgoing)) =
                    (snapshot, own.as_deref(), outgoing.as_deref_mut())
                    && own.0 == Seat(0)
                {
                    outgoing.0.push(sim::action::Action::Solo(!snapshot.solo));
                }
            }
            ui::bus::HudAction::SwapWeapons => {
                if let Some(outgoing) = outgoing.as_deref_mut() {
                    outgoing.0.push(sim::action::Action::SwitchWeapons);
                }
            }
            other => {
                debug!(target: "ui", "the HUD button {other:?} sends nothing");
            }
        }
    }
}

/// The mode's inputs that act only with the original games' keys
/// (`session::view_rig::ControlsPreset::Classic`).
const ORIGINAL_KEYS: [&str; 4] = [
    "key_target_prev",
    "key_target_next",
    "key_strafe_left",
    "key_strafe_right",
];

/// Applies the Classic KOTOR controls preset while a combat mode is on and no
/// screen or dialogue is open (`session::view_rig::resolve_controls`):
/// - `W`/`S`: move forward / backward
/// - `A`/`D`: camera pan left / right
/// - `Z`/`C`: strafe left / right
/// - `Q`/`E`: cycle hostile targets (previous / next)
/// - `LMB + RMB` hold: move forward
///
/// The Modern `WASD + RMB` preset leaves `W`/`A`/`S`/`D` untouched, and
/// switching back to Jedi Academy / Advanced restores stock JA controls cleanly.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn classic_controls(
    caps: Res<ActiveModeCapabilities>,
    ui: Option<Res<Ui>>,
    (mouse_in, pad_presses, keymap, mod_keys, mod_actions, replies, hud_events, showing, photo): (
        Option<Res<ButtonInput<MouseButton>>>,
        Option<Res<crate::pad::PadPresses>>,
        Option<Res<crate::settings::KeyMap>>,
        Option<Res<crate::settings::ModKeyMap>>,
        Option<Res<crate::pad::ModActions>>,
        Option<Res<crate::dialogue_view::ReplyInput>>,
        Option<Res<crate::view_mods::HudEvents>>,
        Option<Res<crate::movie_view::Showing>>,
        Option<Res<crate::photo_mode::PhotoMode>>,
    ),
    (presented, mut outgoing): (Option<Res<PresentedSnapshot>>, Option<ResMut<Outgoing>>),
    mut actions: Option<ResMut<crate::pad::Actions>>,
    mut rig: ResMut<HostCameraRig>,
    mut classic_target: ResMut<ClassicTarget>,
) {
    rig.pan = 0.0;
    classic_target.pending_cycle = 0;
    let in_minigame = presented
        .as_deref()
        .is_some_and(|p| p.0.current().minigame.is_some());
    if !caps.has(ModeCaps::KOTOR_CONTROLS) || in_minigame {
        classic_target.entity_id = None;
        return;
    }
    let ui_open = ui.as_deref().is_some_and(|ui| ui.stack.is_open());
    let talking = replies.is_some_and(|r| r.active);
    // The mode's own inputs (`combat_rtwp`'s `classic_inputs`), on whatever
    // key the player has them.
    let named = |on: fn(&crate::pad::ModActions) -> &Vec<usize>, id: &str| {
        (mod_keys.as_deref().zip(mod_actions.as_deref()))
            .is_some_and(|(keys, actions)| keys.any_named(on(actions), id))
    };
    let held = |id: &str| named(|actions| &actions.held, id);
    let pressed = |id: &str| named(|actions| &actions.pressed, id);
    let mouse_held = |btn| mouse_in.as_deref().is_some_and(|m| m.pressed(btn));

    // While `input.kotor_controls` is provided, its pause key (Space) sends the
    // engine's pause call (`party_calls::break_call`), which pauses or resumes.
    // The pad's pause is the game's own, on RB (`KOTOR_BINDS`).
    let pause_blocked =
        ui_open || talking || showing.is_some_and(|s| s.0) || photo.is_some_and(|p| p.is_on());
    if !pause_blocked
        && pressed("key_pause")
        && let (Some(presented), Some(outgoing)) = (presented.as_deref(), outgoing.as_deref_mut())
    {
        outgoing
            .0
            .push(crate::party_calls::break_call(presented.0.current()));
        if let Some(actions) = actions.as_deref_mut() {
            actions.clear_pressed(crate::settings::Action::Break);
        }
    }

    // Route gamepad target cycling (`pad_target_prev` / `pad_target_next`,
    // `LT`/`RT` by default) through the unified Classic target cycler so
    // triggers cycle hostiles in combat and all selectable objects out of
    // combat, updating both the floating target menu and reticle immediately.
    let mut pad_cycle: i8 = 0;
    if !pause_blocked {
        if let (Some(mod_keys), Some(mod_actions)) = (mod_keys.as_deref(), mod_actions.as_deref()) {
            for &idx in &mod_actions.pressed {
                if let Some((entry, _)) = mod_keys.entries.get(idx) {
                    if entry.input_id == "pad_target_prev" {
                        pad_cycle = -1;
                    } else if entry.input_id == "pad_target_next" {
                        pad_cycle = 1;
                    }
                }
            }
        } else if let Some(presses) = pad_presses.as_deref() {
            if presses.any(&[GamepadButton::LeftTrigger2]) {
                pad_cycle = -1;
            } else if presses.any(&[GamepadButton::RightTrigger2]) {
                pad_cycle = 1;
            }
        }
    }

    let Some(mut actions) = actions else {
        classic_target.pending_cycle = pad_cycle;
        return;
    };
    let preset = ui
        .as_deref()
        .map_or(session::view_rig::ControlsPreset::Classic, |ui| {
            session::view_rig::ControlsPreset::parse(controls_preset(&ui.vm))
        });
    let hud_captured = hud_events.is_some_and(|h| h.captured);
    let (move_left, move_right) = (
        actions.held(crate::settings::Action::Left),
        actions.held(crate::settings::Action::Right),
    );

    let out = session::view_rig::resolve_controls(session::view_rig::ClassicControlsInput {
        mode_active: true,
        preset,
        ui_open,
        talking,
        hud_captured,
        move_forward: actions.held(crate::settings::Action::Forward),
        move_backward: actions.held(crate::settings::Action::Backward),
        move_left,
        move_right,
        key_z_held: held("key_strafe_left"),
        key_c_held: held("key_strafe_right"),
        key_q_pressed: pressed("key_target_prev"),
        key_e_pressed: pressed("key_target_next"),
        lmb_held: mouse_held(MouseButton::Left),
        rmb_held: mouse_held(MouseButton::Right),
    });
    // A key the mode has is its own alone, as a button is on the pad
    // (`pad::sample`): the game's own action on it does nothing.
    let original = preset == session::view_rig::ControlsPreset::Classic;
    let keymap = keymap
        .as_deref()
        .unwrap_or_else(|| crate::settings::KeyMap::defaults());
    if let (Some(mod_keys), Some(mod_actions)) = (mod_keys.as_deref(), mod_actions.as_deref()) {
        for index in mod_actions.held.iter().chain(&mod_actions.pressed) {
            let Some((entry, Some(binding))) = mod_keys.entries.get(*index) else {
                continue;
            };
            if ORIGINAL_KEYS.contains(&&*entry.input_id) && !original {
                continue;
            }
            for (action, ..) in &crate::settings::ACTIONS {
                if keymap.binding(*action) == Some(*binding) {
                    actions.set_held(*action, false);
                    actions.clear_pressed(*action);
                }
            }
        }
    }
    rig.pan = out.camera_pan;
    classic_target.pending_cycle = if out.target_cycle != 0 {
        out.target_cycle
    } else {
        pad_cycle
    };
    if !out.classic_active {
        return;
    }
    actions.set_held(crate::settings::Action::Forward, out.forward);
    actions.set_held(crate::settings::Action::Backward, out.backward);
    actions.set_held(crate::settings::Action::Left, out.strafe_left);
    actions.set_held(crate::settings::Action::Right, out.strafe_right);
}

/// The input of a combat mode for K1's Target Changed pause. The game sends
/// it when the player presses the next or previous target key.
const TARGET_CHANGED: &str = "target_changed";

/// The actions that send the input `input_id`, with no payload, to every
/// combat mode that is on and declares that input. A mode's own automatic
/// pauses learn of the player's keys this way.
fn notify_modes(
    modes: &ActiveCombatModes,
    inputs: &crate::settings::ActiveModInputs,
    paused: bool,
    input_id: &str,
) -> Vec<sim::action::Action> {
    (modes.0.iter())
        .filter_map(|mod_id| inputs.0.resolve_action(mod_id, input_id))
        .flat_map(|resolved| session::mod_hooks::mod_input_actions(resolved, Vec::new(), paused))
        .collect()
}

/// Resolves Classic KOTOR `Q`/`E` target cycling against the current
/// presented snapshot (rule S3): in combat, cycles only through hostile
/// creatures in sight; outside combat, cycles through every selectable object
/// in the passive selection list using the game's S1 ranges.
#[allow(clippy::type_complexity)]
fn cycle_classic_target(
    (modes, caps): (Res<ActiveCombatModes>, Res<ActiveModeCapabilities>),
    (presented, own, swap): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<OwnSeat>>,
        Option<Res<crate::sim_host::SceneSwap>>,
    ),
    mut classic_target: ResMut<ClassicTarget>,
    mut targeted: Option<ResMut<crate::target_view::Targeted>>,
    host_rig: Option<Res<HostCameraRig>>,
    (inputs, mut outgoing): (
        Option<Res<crate::settings::ActiveModInputs>>,
        Option<ResMut<Outgoing>>,
    ),
) {
    if !caps.has(ModeCaps::KOTOR_CONTROLS) {
        classic_target.entity_id = None;
        classic_target.pending_cycle = 0;
        return;
    }
    let step = std::mem::take(&mut classic_target.pending_cycle);
    let (Some(presented), Some(own)) = (presented, own) else {
        return;
    };
    let snapshot = presented.0.current();
    // K1's Target Changed pause fires on the key press itself, whether or
    // not another target is found.
    if step != 0
        && let (Some(inputs), Some(outgoing)) = (inputs.as_deref(), outgoing.as_deref_mut())
    {
        let paused = snapshot.paused_by.is_some();
        outgoing
            .0
            .extend(notify_modes(&modes, inputs, paused, TARGET_CHANGED));
    }
    let Some(me) = snapshot.standing(own.0).or_else(|| snapshot.body(own.0)) else {
        classic_target.entity_id = None;
        return;
    };
    if step == 0 {
        return;
    }
    let level = swap.as_deref().map(|s| &s.level);
    let tsl = level.is_some_and(|lvl| lvl.module().is_some_and(|m| m.game == "tsl"));
    let instances = level.map(|lvl| sim::Instances::in_snapshot(lvl, snapshot));
    let standing = level.and_then(|lvl| lvl.module().map(|m| snapshot.standings(m)));
    let full_ff = level.is_some_and(|lvl| lvl.friendly_fire() == sim::combat::FriendlyFire::Full);
    let own_side = sim::module::Side {
        id: me.id.0,
        faction: sim::combat::sheet::factions::PLAYER,
        party: true,
    };
    let sees_invisible = me
        .fighter
        .is_some_and(|f| f.effects.sees_invisible(snapshot.time_ms))
        || me
            .sheet
            .is_some_and(|s| s.gear.has(sim::combat::gear::traits::TRUE_SEEING));

    let door_states = level.and_then(|lvl| lvl.states_in(snapshot));
    let sight = level.and_then(|lvl| lvl.sight_states(door_states.as_deref(), None));
    let sight_states = sight.as_deref().or(door_states.as_deref());
    let feet = session::view_rig::soles_of(me);
    let eye_m = [feet[0], feet[1], feet[2] + 1.5];
    // Use the live camera yaw (third-person rig or paused first-person look)
    // when available so target angles and front-cone checks track camera turns
    // even while the snapshot is frozen during tactical pause.
    let yaw_deg = host_rig
        .as_deref()
        .and_then(|rig| {
            rig.paused_first_person_view()
                .map(|v| v[1])
                .or_else(|| rig.yaw_deg())
        })
        .unwrap_or_else(|| me.player.map_or(0.0, |p| p.view[1]));
    let yaw = yaw_deg.to_radians();
    let facing = [yaw.cos(), yaw.sin()];

    let fighter_hostile = |e: &sim::EntityState,
                           f: &sim::combat::Fighter,
                           in_party: bool,
                           facts: Option<&sim::module::ObjectData>|
     -> bool {
        let sheet = e.sheet.or_else(|| facts.and_then(|fl| fl.sheet));
        let faction = f.faction.or_else(|| sheet.map(|s| s.faction)).unwrap_or(0);
        if full_ff && matches!(e.kind, sim::Kind::Avatar(_)) {
            true
        } else {
            let side = sim::module::Side {
                id: e.id.0,
                faction,
                party: in_party,
            };
            match standing {
                Some(st) => {
                    sim::module::relation(Some(st), side, own_side)
                        == sim::combat::Relation::Hostile
                }
                None => {
                    !in_party
                        && matches!(
                            faction,
                            sim::combat::sheet::factions::HOSTILE_1
                                | sim::combat::sheet::factions::HOSTILE_2
                        )
                }
            }
        }
    };
    let fighter_visible = |f: &sim::combat::Fighter, in_party: bool, hostile: bool| -> bool {
        mod_abi::view::view_entity_visible(
            false,
            in_party,
            hostile,
            f.hidden,
            f.effects.invisible(snapshot.time_ms).0,
            sees_invisible,
            f.covert.stealth,
        )
    };

    let mut near: Vec<session::view_rig::Selectable> = Vec::new();
    if let Some(lvl) = level {
        let candidates = sim::target::candidates(lvl, snapshot, Some(me.id));
        for candidate in &candidates {
            let Some(e) = sim::target::entity(snapshot, candidate.index) else {
                continue;
            };
            let facts = instances.as_ref().and_then(|inst| inst.of_entity(e));
            let open_door = matches!(e.kind, sim::Kind::Object(sim::module::ObjectKind::Door, _))
                && e.object.is_some_and(|o| o.state != 0 || o.opening_ms > 0)
                && facts.is_none_or(|fl| fl.exit().is_none());
            if open_door {
                continue;
            }
            let (marked_hostile, creature, mine) = match e.fighter.as_ref() {
                Some(f) => {
                    if !f.alive() {
                        continue;
                    }
                    let in_party = (!full_ff && matches!(e.kind, sim::Kind::Avatar(_)))
                        || f.mind.leader.is_some();
                    let hostile = fighter_hostile(e, f, in_party, facts);
                    if !fighter_visible(f, in_party, hostile) {
                        continue;
                    }
                    (hostile, true, false)
                }
                None => {
                    let hostile = facts.is_some_and(|fl| {
                        sim::target::hostile_placeable(
                            fl,
                            &e.object.unwrap_or(sim::ObjectState::default()),
                            standing,
                        )
                    });
                    let mine = candidate.kind == sim::module::ObjectKind::Trigger
                        && e.object.is_some_and(|o| o.trap & sim::trap::HOSTILE != 0);
                    (hostile, false, mine)
                }
            };
            let away_m = sim::math::length(sim::math::sub(candidate.feet, feet));
            if !session::view_rig::in_selection_range(tsl, marked_hostile, away_m) {
                continue;
            }
            let in_sight = [0.5, 1.0].into_iter().any(|share| {
                sim::target::in_sight_near(
                    lvl,
                    door_states.as_deref(),
                    eye_m,
                    candidate.up(share),
                    candidate.index,
                )
            });
            if !in_sight {
                continue;
            }
            near.push(session::view_rig::Selectable {
                id: e.id.0,
                angle_deg: session::view_rig::selection_angle(feet, facing, candidate.feet),
                away_m,
                in_cone: session::view_rig::in_selection_cone(feet, facing, candidate.feet),
                hostile: marked_hostile || mine,
                creature,
                mine,
            });
        }
        // Living avatars (e.g. PvP opponents or co-op allies) are not returned
        // by `sim::target::candidates`; include them when in range and sight.
        for e in &snapshot.entities {
            if !matches!(e.kind, sim::Kind::Avatar(_))
                || e.id == me.id
                || near.iter().any(|n| n.id == e.id.0)
            {
                continue;
            }
            let Some(f) = e.fighter.as_ref().filter(|f| f.alive()) else {
                continue;
            };
            let in_party = !full_ff || f.mind.leader.is_some();
            let facts = instances.as_ref().and_then(|inst| inst.of_entity(e));
            let hostile = fighter_hostile(e, f, in_party, facts);
            if !fighter_visible(f, in_party, hostile) {
                continue;
            }
            let target_feet = session::view_rig::soles_of(e);
            let away_m = sim::math::length(sim::math::sub(target_feet, feet));
            if !session::view_rig::in_selection_range(tsl, hostile, away_m) {
                continue;
            }
            let chest_m = [target_feet[0], target_feet[1], target_feet[2] + 1.1];
            let trace = lvl.line_unremembered(sight_states, eye_m, chest_m);
            if trace.fraction < 1.0 || trace.start_solid {
                continue;
            }
            near.push(session::view_rig::Selectable {
                id: e.id.0,
                angle_deg: session::view_rig::selection_angle(feet, facing, target_feet),
                away_m,
                in_cone: session::view_rig::in_selection_cone(feet, facing, target_feet),
                hostile,
                creature: true,
                mine: false,
            });
        }
    } else {
        for e in &snapshot.entities {
            let Some(f) = e.fighter.as_ref().filter(|f| f.alive()) else {
                continue;
            };
            if e.id == me.id {
                continue;
            }
            let in_party =
                (!full_ff && matches!(e.kind, sim::Kind::Avatar(_))) || f.mind.leader.is_some();
            let facts = instances.as_ref().and_then(|inst| inst.of_entity(e));
            let hostile = fighter_hostile(e, f, in_party, facts);
            if !fighter_visible(f, in_party, hostile) {
                continue;
            }
            let target_feet = session::view_rig::soles_of(e);
            let away_m = sim::math::length(sim::math::sub(target_feet, feet));
            if !session::view_rig::in_selection_range(tsl, hostile, away_m) {
                continue;
            }
            near.push(session::view_rig::Selectable {
                id: e.id.0,
                angle_deg: session::view_rig::selection_angle(feet, facing, target_feet),
                away_m,
                in_cone: session::view_rig::in_selection_cone(feet, facing, target_feet),
                hostile,
                creature: true,
                mine: false,
            });
        }
    }

    let current = classic_target.entity_id.or_else(|| {
        targeted
            .as_deref()
            .and_then(|t| t.object)
            .and_then(|n| sim::target::entity(snapshot, n))
            .map(|e| e.id.0)
    });
    let next =
        session::view_rig::cycle_classic_targets(&near, snapshot.in_combat, current, step, |_| {
            true
        });
    classic_target.entity_id = next;
    if let Some(entity_id) = next
        && let Some(targeted) = targeted.as_deref_mut()
        && let Some(entity) = snapshot.get(sim::SimId(entity_id))
        && let Some(num) = sim::target::number(entity)
    {
        targeted.object = Some(num);
        targeted.selected = 0;
    }
}

/// The camera rig's input this frame, by real time. The wheel zooms unless
/// a screen is open or a HUD control under the pointer takes the wheel. The
/// mouse orbits the rig while the right button is held and a view mod's
/// cursor is in `FREE_RMB_ORBIT` mode (`session::view_rig::rmb_orbits`).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn read_rig_input(
    caps: Res<ActiveModeCapabilities>,
    mut rig: ResMut<HostCameraRig>,
    time: Res<Time<Real>>,
    (scroll, motion, buttons, feel, actions, pad_presses): (
        Option<Res<bevy::input::mouse::AccumulatedMouseScroll>>,
        Option<Res<bevy::input::mouse::AccumulatedMouseMotion>>,
        Option<Res<ButtonInput<MouseButton>>>,
        Option<Res<crate::settings::MouseFeel>>,
        Option<Res<crate::pad::Actions>>,
        Option<Res<crate::pad::PadPresses>>,
    ),
    (mod_cursor, hud_events, ui, replies, photo, overlay, presented, scene): (
        Option<Res<crate::view_mods::ModCursor>>,
        Res<crate::view_mods::HudEvents>,
        Option<Res<Ui>>,
        Option<Res<crate::dialogue_view::ReplyInput>>,
        Option<Res<crate::photo_mode::PhotoMode>>,
        Option<Res<crate::reshade::Overlay>>,
        Option<Res<PresentedSnapshot>>,
        crate::scene::PrimaryScene,
    ),
) {
    rig.active = caps.has(ModeCaps::KOTOR_RIG);
    rig.real_dt = time.delta_secs();
    if !rig.active {
        rig.input = Default::default();
        rig.pan_smoothed = 0.0;
        rig.first_person = false;
        rig.paused_first_person_view = None;
        return;
    }
    let in_combat = presented
        .as_deref()
        .is_some_and(|p| p.0.current().in_combat);
    rig.sync_area(
        scene.get().map(|s| s.name.as_str()),
        scene
            .get()
            .map_or_else(Default::default, |s| s.camera_styles),
        in_combat,
    );
    let ui_open = ui.as_deref().is_some_and(|ui| ui.stack.is_open());
    let talking = replies.is_some_and(|r| r.active);
    let preset = ui
        .as_deref()
        .map_or(session::view_rig::ControlsPreset::Classic, |ui| {
            session::view_rig::ControlsPreset::parse(controls_preset(&ui.vm))
        });
    let context = session::view_rig::CursorContext {
        overlay: overlay.is_some_and(|o| o.0),
        ui_open,
        talking,
        photo: photo.is_some_and(|p| p.is_on()),
        minigame: presented.is_some_and(|p| p.0.current().minigame.is_some()),
        mod_mode: mod_cursor.and_then(|cursor| cursor.mode),
        rmb_held: buttons.is_some_and(|buttons| buttons.pressed(MouseButton::Right)),
    };
    let mut wheel = scroll
        .filter(|_| !ui_open && !talking && !hud_events.captured)
        .map_or(0.0, |scroll| crate::view_mods::wheel_notches(&scroll).y);
    let feel = feel.as_deref().copied().unwrap_or_else(Default::default);
    let y_sign = if feel.invert { -1.0 } else { 1.0 };
    let orbit = motion
        .filter(|_| !rig.first_person && session::view_rig::rmb_orbits(context))
        .map_or([0.0; 2], |motion| {
            [
                motion.delta.x * feel.scale,
                motion.delta.y * y_sign * feel.scale,
            ]
        });
    let pad_camera_ok = !rig.first_person
        && !context.overlay
        && !context.ui_open
        && !context.talking
        && !context.photo
        && !context.minigame;
    let modifier_held = pad_presses.as_deref().is_some_and(|p| p.modifier_held);
    let orbit_deg = if pad_camera_ok && let Some(actions) = actions.as_deref() {
        if modifier_held {
            wheel +=
                actions.aim.y * PAD_CLASSIC_ZOOM_NOTCHES_PER_SEC * rig.real_dt.clamp(0.0, 0.25);
            [actions.turn.x, 0.0]
        } else {
            [actions.turn.x, actions.turn.y]
        }
    } else {
        [0.0; 2]
    };
    let key_forward_only = preset == session::view_rig::ControlsPreset::Classic
        && actions.as_deref().is_some_and(|a| {
            a.held(crate::settings::Action::Forward)
                && !a.held(crate::settings::Action::Backward)
                && !a.held(crate::settings::Action::Left)
                && !a.held(crate::settings::Action::Right)
        });
    let stick_follow = actions.as_deref().is_some_and(|a| {
        let len = a.stick.length();
        let backing_up = a.stick.y < -0.25 && a.stick.x.abs() < -a.stick.y * 0.6;
        len > 0.25 && !backing_up
    });
    let auto_follow = key_forward_only || stick_follow;
    let style_rate = rig
        .rig
        .as_ref()
        .map(|r| r.style.rotation_deg_per_sec)
        .unwrap_or_else(|| {
            if in_combat {
                rig.styles.combat.rotation_deg_per_sec
            } else {
                rig.styles.exploration.rotation_deg_per_sec
            }
        })
        .max(1.0);
    let pan_scale = (CLASSIC_PAN_MAX_DEG_PER_SEC / style_rate).clamp(0.25, 1.0);
    let pan_target = rig.pan.clamp(-1.0, 1.0) * pan_scale;
    let pan_rate = if pan_target.abs() > rig.pan_smoothed.abs() {
        CLASSIC_PAN_ACCEL_RATE
    } else {
        CLASSIC_PAN_DECEL_RATE
    };
    let alpha = 1.0 - (-pan_rate * rig.real_dt.clamp(0.0, 0.25)).exp();
    rig.pan_smoothed += (pan_target - rig.pan_smoothed) * alpha;
    if pan_target == 0.0 && rig.pan_smoothed.abs() < 1e-3 {
        rig.pan_smoothed = 0.0;
    }
    rig.input = session::view_rig::RigInput {
        wheel,
        pan: rig.pan_smoothed,
        orbit,
        orbit_deg,
        auto_follow,
        ..Default::default()
    };
}

/// Phase C headless Bevy `App` probes covering `ModeGeneration`,
/// `reset_mode_client_state`, `send_mode_switches` (case 16, guest F7, dead
/// party, pending switch feedback), `loot::park_pointer`, `StealthToggleLatch`
/// during pause (case 14c), `wheel_view::steer` gate under `force.cast`,
/// `bar_view::use_bar` gates under `force.cast` & `items.combat`, and
/// `pad::classic_mode_suppressed` keyboard/gamepad suppression.
#[cfg(feature = "probes")]
pub fn client_mode_reset_probes() -> sim::probe::Checks {
    use std::sync::Arc;

    const TEST_MOD: &str = "test.phase5_9c_mode";

    let full_spec = |mod_index: u16| SimModeSpec {
        mod_index,
        caps: ModeCaps::COMBAT_ACTION
            | ModeCaps::COMBAT_AI
            | ModeCaps::FORCE_CAST
            | ModeCaps::ITEMS_COMBAT
            | ModeCaps::KOTOR_HUD
            | ModeCaps::KOTOR_CONTROLS
            | ModeCaps::KOTOR_RIG
            | ModeCaps::FREE_CURSOR,
        ground_nav: true,
        switchable: true,
    };

    let make_snapshot = |active: Vec<u16>, mode_epoch: u32| -> sim::Snapshot {
        let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
            .expect("arena world");
        let mut snap = world.snapshot();
        snap.active_sim_modes = active;
        snap.mode_epoch = mode_epoch;
        snap
    };

    let make_app = |snap: sim::Snapshot, seat: Seat, choice: &str| -> App {
        let mut app = App::new();
        let mut vm = ui::vm::ViewModel::default();
        vm.combat.modes.push(ui::vm::CombatModeView {
            mod_id: TEST_MOD.to_string(),
            title: "Test Mode".to_string(),
        });
        vm.settings
            .insert(COMBAT_MODE_KEY.to_string(), choice.to_string());
        let mut ids = CombatModeIds::default();
        ids.0.insert(0, TEST_MOD.to_string());
        let mut mod_inputs = crate::settings::ActiveModInputs::default();
        mod_inputs.0.sim_modes.push(full_spec(0));
        app.insert_resource(ids)
            .insert_resource(mod_inputs)
            .insert_resource(ActiveCombatModes::default())
            .insert_resource(ActiveModeCapabilities::default())
            .insert_resource(ModeGeneration::default())
            .insert_resource(HostCameraRig::default())
            .insert_resource(ClassicTarget::default())
            .insert_resource(StealthToggleLatch::default())
            .insert_resource(crate::target_view::ClassicSelection::default())
            .insert_resource(crate::view_mods::HudEvents::default())
            .insert_resource(crate::view_mods::ModCursor::default())
            .insert_resource(crate::hud_api::ActionWheelState::default())
            .insert_resource(crate::hud_api::ActionPickState::default())
            .insert_resource(crate::view_mods::ViewModRuntime::default())
            .insert_resource(crate::loot::Outgoing::default())
            .insert_resource(crate::ui_view::UiIntents::default())
            .insert_resource(crate::pad::Actions::default())
            .insert_resource(OwnSeat(seat))
            .insert_resource(crate::ui_view::Ui::new(
                ui::screen::Stack::new(ui::screens::open),
                None,
                vm,
                true,
            ))
            .insert_resource(crate::sim_host::SceneSwap {
                generation: 1,
                session_generation: 1,
                cell_rev: 0,
                body: None,
                level: sim::Level::arena(),
                scene: false,
                resolver: None,
            })
            .insert_resource(PresentedSnapshot(
                sim::Presented::shared(Arc::new(snap)),
                Vec::new(),
            ))
            .add_systems(
                Update,
                (
                    track_mode_generation,
                    publish_modes,
                    reset_mode_client_state,
                    send_mode_switches,
                    crate::loot::park_pointer,
                )
                    .chain(),
            );
        app
    };

    let mut checks: sim::probe::Checks = Vec::new();

    // 1. ModeGeneration + reset_mode_client_state resets every Section 1.7 resource
    //    on mode_epoch change AND on scene_generation change, and flags last 1 frame.
    checks.push((
        "mode_epoch and scene_generation reset every Section 1.7 client resource",
        {
            let mut app = make_app(make_snapshot(vec![0], 0), Seat(0), TEST_MOD);
            app.update();
            // Dirty every Section 1.7 resource.
            app.world_mut().resource_mut::<ClassicTarget>().entity_id = Some(99);
            app.world_mut()
                .resource_mut::<ClassicTarget>()
                .pending_cycle = 1;
            app.world_mut()
                .resource_mut::<StealthToggleLatch>()
                .request_toggle();
            {
                let mut ev = app
                    .world_mut()
                    .resource_mut::<crate::view_mods::HudEvents>();
                ev.view.push((1, "x".into(), 7));
                ev.hud.push(ui::bus::HudAction::Pause);
                ev.captured = true;
            }
            app.world_mut()
                .resource_mut::<crate::view_mods::ModCursor>()
                .mode = Some(mod_abi::view::cursor_mode::FREE);
            app.world_mut()
                .resource_mut::<crate::hud_api::ActionWheelState>()
                .open = true;
            app.world_mut().resource_mut::<HostCameraRig>().pan = 0.75;
            app.world_mut().resource_mut::<HostCameraRig>().pan_smoothed = 0.5;

            // Bump mode_epoch from 0 -> 1 (switch off).
            let snap1 = make_snapshot(vec![], 1);
            app.world_mut().resource_mut::<PresentedSnapshot>().0 =
                sim::Presented::shared(Arc::new(snap1));
            app.update();

            let gen1 = *app.world().resource::<ModeGeneration>();
            let target_reset = *app.world().resource::<ClassicTarget>() == ClassicTarget::default();
            let latch_reset = !app
                .world_mut()
                .resource_mut::<StealthToggleLatch>()
                .next_bit(false);
            let hud_ev_reset = {
                let ev = app.world().resource::<crate::view_mods::HudEvents>();
                ev.view.is_empty() && ev.hud.is_empty() && !ev.captured
            };
            let cursor_reset = app
                .world()
                .resource::<crate::view_mods::ModCursor>()
                .mode
                .is_none();
            let wheel_reset = !app
                .world()
                .resource::<crate::hud_api::ActionWheelState>()
                .open;
            let rig_reset = !app.world().resource::<HostCameraRig>().active
                && app.world().resource::<HostCameraRig>().pan == 0.0
                && app.world().resource::<HostCameraRig>().pan_smoothed == 0.0;

            // Next frame with no change: flags must clear to false.
            app.update();
            let gen_next = *app.world().resource::<ModeGeneration>();

            // Scene generation bump (in-place reload): scene_changed fires and resets again.
            app.world_mut().resource_mut::<ClassicTarget>().entity_id = Some(77);
            app.world_mut()
                .resource_mut::<crate::sim_host::SceneSwap>()
                .generation = 2;
            app.update();
            let gen_scene = *app.world().resource::<ModeGeneration>();
            let scene_reset = *app.world().resource::<ClassicTarget>() == ClassicTarget::default();

            // Off+on between two frames (epoch jumps 1 -> 3 while active returns to same set).
            let snap3 = make_snapshot(vec![], 3);
            app.world_mut().resource_mut::<PresentedSnapshot>().0 =
                sim::Presented::shared(Arc::new(snap3));
            app.update();
            let gen_jump = *app.world().resource::<ModeGeneration>();

            sim::probe::check(
                gen1.mode_changed
                    && !gen1.scene_changed
                    && target_reset
                    && latch_reset
                    && hud_ev_reset
                    && cursor_reset
                    && wheel_reset
                    && rig_reset
                    && !gen_next.mode_changed
                    && !gen_next.scene_changed
                    && gen_scene.scene_changed
                    && !gen_scene.mode_changed
                    && scene_reset
                    && gen_jump.mode_changed,
                format!(
                    "gen1={gen1:?} target={target_reset} \
                     latch={latch_reset} ev={hud_ev_reset} cursor={cursor_reset} \
                     wheel={wheel_reset} rig={rig_reset} next={gen_next:?} scene={gen_scene:?} \
                     jump={gen_jump:?}"
                ),
            )
        },
    ));

    // 2. Case 16: send_mode_switches clears `applied` ONLY on scene_changed, not mode_changed.
    checks.push((
        "case 16: in-place reload clears applied and re-applies option; mode switch does not",
        {
            // Start in RT while option wants Classic -> frame 1 sends SetModMode(0, true).
            let mut app = make_app(make_snapshot(vec![], 0), Seat(0), TEST_MOD);
            app.update();
            let first_sent = std::mem::take(&mut app.world_mut().resource_mut::<Outgoing>().0);

            // Simulate host holding saber rules so F7 turns mode off without changing option,
            // bumping mode_epoch to 1 while scene_generation stays 1.
            app.world_mut().resource_mut::<PresentedSnapshot>().0 =
                sim::Presented::shared(Arc::new(make_snapshot(vec![], 1)));
            app.update();
            let after_mode_change =
                std::mem::take(&mut app.world_mut().resource_mut::<Outgoing>().0);

            // Now simulate an in-place reload of an RT save (scene_generation 1 -> 2):
            // `applied` must clear, so `send_mode_switches` sends SetModMode(0, true) again!
            app.world_mut()
                .resource_mut::<crate::sim_host::SceneSwap>()
                .generation = 2;
            app.world_mut().resource_mut::<PresentedSnapshot>().0 =
                sim::Presented::shared(Arc::new(make_snapshot(vec![], 1)));
            app.update();
            let after_reload = std::mem::take(&mut app.world_mut().resource_mut::<Outgoing>().0);

            let want_on = vec![sim::action::Action::SetModMode {
                mod_index: 0,
                active: true,
            }];
            sim::probe::check(
                first_sent == want_on && after_mode_change.is_empty() && after_reload == want_on,
                format!(
                    "first={first_sent:?} after_mode_change={after_mode_change:?} \
                     after_reload={after_reload:?}"
                ),
            )
        },
    ));

    // 2b. Pressing F7 mirrors the chosen mode into `ui.vm.settings`
    // immediately so the very next frame (before `UiIntents` is drained)
    // does not see the stale setting and immediately revert the toggle.
    checks.push((
        "F7 updates vm.settings immediately without next-frame revert",
        {
            let mut app = make_app(make_snapshot(vec![], 0), Seat(0), "advanced");
            app.update();
            app.world_mut().resource_mut::<Outgoing>().0.clear();
            app.world_mut()
                .resource_mut::<crate::pad::Actions>()
                .set_pressed(crate::settings::Action::SwitchCombatMode);
            app.update();
            let press_sent = std::mem::take(&mut app.world_mut().resource_mut::<Outgoing>().0);
            let vm_mode = app
                .world()
                .resource::<Ui>()
                .vm
                .settings
                .get(ui::screens::combat_options::COMBAT_MODE_KEY)
                .cloned();
            // Frame N+1 with `UiIntents` still undrained and snapshot not yet updated:
            app.world_mut()
                .resource_mut::<crate::pad::Actions>()
                .clear_pressed(crate::settings::Action::SwitchCombatMode);
            app.update();
            let next_frame_sent = std::mem::take(&mut app.world_mut().resource_mut::<Outgoing>().0);
            let want_on = vec![sim::action::Action::SetModMode {
                mod_index: 0,
                active: true,
            }];
            sim::probe::check(
                press_sent == want_on
                    && vm_mode.as_deref() == Some(TEST_MOD)
                    && next_frame_sent.is_empty(),
                format!(
                    "press_sent={press_sent:?} vm_mode={vm_mode:?} \
                     next_frame_sent={next_frame_sent:?}"
                ),
            )
        },
    ));

    // 3. Co-op guest F7, dead party F7, and pending-switch feedback lines.
    checks.push((
        "guest F7, dead party F7, and pending switch emit expected feedback lines",
        {
            // Guest pressing F7 sends nothing and logs feedback.
            let mut guest_app = make_app(make_snapshot(vec![], 0), Seat(1), TEST_MOD);
            guest_app.update();
            guest_app
                .world_mut()
                .resource_mut::<crate::pad::Actions>()
                .set_pressed(crate::settings::Action::SwitchCombatMode);
            guest_app.update();
            let guest_sent = guest_app.world().resource::<Outgoing>().0.clone();
            let guest_fb = guest_app.world().resource::<Ui>().vm.feedback.clone();

            // Host pressing F7 with whole party dead sends nothing and logs feedback.
            let mut dead_snap = make_snapshot(vec![], 0);
            dead_snap.lost = Some(100);
            let mut dead_app = make_app(dead_snap, Seat(0), "ja");
            dead_app.update();
            dead_app
                .world_mut()
                .resource_mut::<crate::pad::Actions>()
                .set_pressed(crate::settings::Action::SwitchCombatMode);
            dead_app.update();
            let dead_sent = dead_app.world().resource::<Outgoing>().0.clone();
            let dead_fb = dead_app.world().resource::<Ui>().vm.feedback.clone();

            // Pending switch during conversation logs feedback once.
            let mut pend_app = make_app(make_snapshot(vec![], 0), Seat(0), "ja");
            pend_app.update();
            let mut conv_snap = make_snapshot(vec![], 0);
            conv_snap.pending_mode_switch = Some(sim::PendingModeSwitch {
                mod_index: 0,
                active: true,
            });
            conv_snap
                .talk
                .conversations
                .push(sim::script::dialogue::Conversation {
                    id: 1,
                    dialog: "probe".into(),
                    owner: script_ncs::vm::ObjectId(1),
                    pc: script_ncs::vm::ObjectId(2),
                    asker: script_ncs::vm::ObjectId(2),
                    partner: script_ncs::vm::ObjectId::INVALID,
                    entry: 0,
                    speaker: script_ncs::vm::ObjectId(1),
                    replies: Vec::new(),
                    shown_ms: 0,
                    until_ms: 1000,
                    auto: false,
                    paused: false,
                    marks: BTreeMap::new(),
                    camera: 0,
                    listener: script_ncs::vm::ObjectId(2),
                    joined: Vec::new(),
                    party: true,
                    runs_on: false,
                    locked: false,
                    asking: script_ncs::vm::ObjectId::INVALID,
                    waits_for: script_ncs::vm::ObjectId::INVALID,
                    dealt: script_ncs::vm::ObjectId::INVALID,
                    angle: 0,
                    cursor: -1,
                    step: 0,
                    forward: true,
                    defaults_seen: false,
                    angles: Vec::new(),
                    voice_cursor: -1,
                    voices: Vec::new(),
                    listener_now: script_ncs::vm::ObjectId(2),
                    pair: (script_ncs::vm::ObjectId(1), script_ncs::vm::ObjectId(2)),
                    lock_turn: Vec::new(),
                    lock_head: Vec::new(),
                    clip_from_ms: 0,
                    chosen: None,
                });
            pend_app.world_mut().resource_mut::<PresentedSnapshot>().0 =
                sim::Presented::shared(Arc::new(conv_snap));
            pend_app.update();
            pend_app.update(); // second frame must not duplicate feedback
            let pend_fb = pend_app.world().resource::<Ui>().vm.feedback.clone();

            let guest_ok = guest_sent.is_empty()
                && guest_fb
                    .iter()
                    .any(|s| s == "Only the host can change the combat mode.");
            let dead_ok = dead_sent.is_empty()
                && dead_fb
                    .iter()
                    .any(|s| s == "The combat mode cannot change now.");
            let pend_ok = pend_fb
                .iter()
                .filter(|s| s.as_str() == "The combat mode will change when the conversation ends.")
                .count()
                == 1;

            sim::probe::check(
                guest_ok && dead_ok && pend_ok,
                format!(
                    "guest=({guest_sent:?}, {guest_fb:?}) dead=({dead_sent:?}, {dead_fb:?}) \
                     pend={pend_fb:?}"
                ),
            )
        },
    ));

    // 4. Case 14c: Stealth HUD click during pause waits until first running step.
    checks.push((
        "case 14c: StealthToggleLatch waits across paused steps and pulses on first running step",
        {
            let mut latch = StealthToggleLatch::default();
            latch.request_toggle();
            let mut paused_btns = 0u16;
            latch.apply_to_command(&mut paused_btns, true);
            let mut paused_btns2 = 0u16;
            latch.apply_to_command(&mut paused_btns2, true);
            let mut run_btns = 0u16;
            latch.apply_to_command(&mut run_btns, false);
            let mut next_btns = 0u16;
            latch.apply_to_command(&mut next_btns, false);
            sim::probe::check(
                paused_btns == 0
                    && paused_btns2 == 0
                    && run_btns == sim::buttons::STEALTH
                    && next_btns == 0,
                format!("p1={paused_btns} p2={paused_btns2} run={run_btns} next={next_btns}"),
            )
        },
    ));

    // 6. pad::classic_mode_suppressed covers all keyboard + gamepad real-time combat keys.
    checks.push((
        "pad::classic_mode_suppressed suppresses bar 1-10, form, saber style, and JA combat keys",
        {
            use crate::settings::Action;
            let must_suppress = [
                Action::Jump,
                Action::Crouch,
                Action::Block,
                Action::Wheel,
                Action::Attack,
                Action::AltAttack,
                Action::Aim,
                Action::DuelAltAttack,
                Action::Kata,
                Action::Kick,
                Action::NextFeat,
                Action::SaberStyle,
                Action::Bar1,
                Action::Bar2,
                Action::Bar3,
                Action::Bar4,
                Action::Bar5,
                Action::Bar6,
                Action::Bar7,
                Action::Bar8,
                Action::Bar9,
                Action::Bar10,
            ];
            let must_keep = [
                Action::Forward,
                Action::Backward,
                Action::Left,
                Action::Right,
                Action::Use,
                Action::Holster,
                Action::Break,
                Action::Solo,
                Action::Stealth,
                Action::SwitchCombatMode,
            ];
            let all_suppressed = must_suppress
                .iter()
                .all(|&a| crate::pad::classic_mode_suppressed(a));
            let all_kept = must_keep
                .iter()
                .all(|&a| !crate::pad::classic_mode_suppressed(a));
            sim::probe::check(
                all_suppressed && all_kept,
                format!("suppressed={all_suppressed} kept={all_kept}"),
            )
        },
    ));

    // 7. loot::park_pointer resets Parked and restores cursor on mode_changed.
    checks.push((
        "loot::park_pointer restores cursor and clears Parked on mode_changed",
        {
            let mut app = make_app(make_snapshot(vec![0], 0), Seat(0), TEST_MOD);
            let mut window = Window::default();
            window.set_cursor_position(Some(Vec2::new(15.0, 25.0)));
            let win_entity = app
                .world_mut()
                .spawn((window, bevy::window::PrimaryWindow))
                .id();
            app.update();
            // Open loot screen so park_pointer captures `back = Some((15, 25))`.
            app.world_mut().resource_mut::<Ui>().vm.loot = Some(ui::vm::LootView::default());
            app.update();
            // Move cursor elsewhere as if parked on list, then bump mode_epoch!
            app.world_mut()
                .entity_mut(win_entity)
                .get_mut::<Window>()
                .expect("window")
                .set_cursor_position(Some(Vec2::new(300.0, 200.0)));
            app.world_mut().resource_mut::<PresentedSnapshot>().0 =
                sim::Presented::shared(Arc::new(make_snapshot(vec![], 1)));
            app.update();
            let pos = app
                .world()
                .entity(win_entity)
                .get::<Window>()
                .expect("window")
                .cursor_position();
            sim::probe::check(
                pos == Some(Vec2::new(15.0, 25.0)),
                format!("cursor_position={pos:?}"),
            )
        },
    ));

    // 9. view_mods clears prev_held on mode_changed and scene_changed (and exports MODE_CHANGED).
    #[cfg(feature = "wasm-mods")]
    checks.push((
        "view_mods clears prev_held on mode_changed and scene_changed",
        {
            let mut app = make_app(make_snapshot(vec![0], 0), Seat(0), TEST_MOD);
            app.insert_resource(Time::<()>::default())
                .insert_resource(crate::view_mods::IncomingModNotices::default())
                .insert_resource(crate::view_mods::ModCameraCommand::default())
                .insert_resource(crate::view_mods::ModLookSteer::default())
                .insert_resource(crate::view_mods::ModWorldMarkers::default())
                .insert_resource(crate::view_mods::ViewInputTracker::default())
                .insert_resource(crate::view_mods::LastSceneCamera::default())
                .insert_resource(crate::view_mods::ModRigCamera::default())
                .add_systems(
                    Update,
                    crate::view_mods::step_view_mods.after(reset_mode_client_state),
                );
            app.update();
            app.world_mut()
                .resource_mut::<crate::view_mods::ViewInputTracker>()
                .prev_held
                .insert(TEST_MOD.to_string(), 0b101);
            // Bump mode_epoch 0 -> 2 (off+on between two frames).
            app.world_mut().resource_mut::<PresentedSnapshot>().0 =
                sim::Presented::shared(Arc::new(make_snapshot(vec![0], 2)));
            app.update();
            let cleared_on_mode = app
                .world()
                .resource::<crate::view_mods::ViewInputTracker>()
                .prev_held
                .is_empty();
            app.world_mut()
                .resource_mut::<crate::view_mods::ViewInputTracker>()
                .prev_held
                .insert(TEST_MOD.to_string(), 0b111);
            app.world_mut()
                .resource_mut::<crate::sim_host::SceneSwap>()
                .generation = 2;
            app.update();
            let cleared_on_scene = app
                .world()
                .resource::<crate::view_mods::ViewInputTracker>()
                .prev_held
                .is_empty();
            sim::probe::check(
                cleared_on_mode
                    && cleared_on_scene
                    && mod_abi::view::frame_flags::MODE_CHANGED == (1 << 10),
                format!("mode={cleared_on_mode} scene={cleared_on_scene}"),
            )
        },
    ));

    checks
}

/// A mod's own set of controls (`[controls]` in `mod.toml`, engine API
/// 0.5), read and refused as its rules say, and the controller menu's sets
/// (`pad_sets`) made of it.
#[cfg(feature = "probes")]
pub fn control_set_probes() -> sim::probe::Checks {
    vec![
        ("mod.toml [controls] rules", control_section_rules()),
        ("controller menu sets", pad_sets_made()),
        ("a mode's controls from scratch", from_scratch()),
        ("the main menu has each mode's controls", menu_sets()),
        (
            "a mod's presets for the game's own modes",
            crate::control_share::probe(),
        ),
        (
            "a preset shared from a mod's combat mode",
            crate::control_share::probe_modded(),
        ),
    ]
}

/// A `mod.toml` with one input, asking for `api`, and `controls` after it.
#[cfg(feature = "probes")]
fn ship_toml(api: &str, controls: &str) -> String {
    format!(
        "[mod]\nid = \"starship\"\nname = \"Starship\"\nversion = \"0.1.0\"\ngame = \"tsl\"\ntier = 1\nengine_api = \"{api}\"\n\n[capabilities]\ninputs = true\n\n[inputs.boost]\nname = \"Boost\"\ndefault_key = \"KeyB\"\nkind = \"held\"\n\n{controls}"
    )
}

#[cfg(feature = "probes")]
fn control_section_rules() -> Result<String, String> {
    use record::{LeavesOut, ModManifest};
    let read = |api: &str, controls: &str| ModManifest::from_toml(&ship_toml(api, controls));
    let controls = |api: &str, text: &str| read(api, text).map(|manifest| manifest.controls);
    let refused = |api: &str, text: &str, why: &str| match read(api, text) {
        Err(error) if error.contains(why) => Ok(()),
        Err(error) => Err(format!(
            "{text:?} refused, but as {error:?}, not for {why:?}"
        )),
        Ok(_) => Err(format!("{text:?} under engine_api {api} was not refused")),
    };
    let all = controls(
        "0.5",
        "[controls]\nset = \"Starship\"\nleaves_out = \"all\"\n",
    )?;
    let some = controls(
        "0.5",
        "[controls]\nset = \" Ship \"\nleaves_out = [\"jump\", \"block\"]\n",
    )?;
    let none = controls("0.5", "[controls]\nset = \"Ship\"\n")?;
    let without = controls("0.5", "")?;
    let want = |set: &str, leaves_out: LeavesOut| {
        Some(record::ControlsSection {
            set: set.to_string(),
            leaves_out,
            ..Default::default()
        })
    };
    if all != want("Starship", LeavesOut::All)
        || some
            != want(
                "Ship",
                LeavesOut::These(vec!["jump".into(), "block".into()]),
            )
        || none != want("Ship", LeavesOut::Unsaid)
        || without.is_some()
    {
        return Err(format!(
            "read as {all:?}, {some:?}, {none:?} and {without:?}"
        ));
    }
    refused(
        "0.4",
        "[controls]\nset = \"Ship\"\n",
        "engine_api = \"0.5\"",
    )?;
    refused(
        "0.5",
        "[controls]\nleaves_out = \"all\"\n",
        "`[controls].set`",
    )?;
    refused("0.5", "[controls]\nset = \"\"\n", "`[controls].set`")?;
    refused(
        "0.5",
        "[controls]\nset = \"A name far longer than the switch\"\n",
        "`[controls].set`",
    )?;
    refused(
        "0.5",
        "[controls]\nset = \"Ship\"\nleaves_out = \"some\"\n",
        "`[controls].leaves_out`",
    )?;
    refused(
        "0.5",
        "[controls]\nset = \"Ship\"\nleaves_out = [\"Jump\"]\n",
        "`[controls].leaves_out`",
    )?;
    refused(
        "0.5",
        "[controls]\nset = \"Ship\"\nbuttons = 1\n",
        "unknown key `buttons`",
    )?;
    // Buttons and keys of its own are a combat mode's alone; notes any mod's.
    let noted = controls(
        "0.5",
        "[controls]\nset = \"Ship\"\n\n[[controls.notes]]\non = \"RT\"\ntext = \"Hold: Charge\"\n",
    )?;
    let note = record::ControlNote {
        on: "RT".into(),
        text: "Hold: Charge".into(),
    };
    if noted.is_none_or(|controls| controls.notes != [note]) {
        return Err("a note was not read".into());
    }
    // A control's long name is a warning, not a refusal (`CONTROL_NAME_GOAL`),
    // and only where a page of the mod's draws it.
    let long = |controls: &str| {
        let mut manifest = read("0.5", controls)?;
        for input in &mut manifest.inputs {
            input.name = "A name of far more than twenty".into();
        }
        Ok::<_, String>((manifest.long_control_names().len(), manifest.inputs.len()))
    };
    let (drawn, all) = long("[controls]\nset = \"Ship\"\n")?;
    if drawn != all || all == 0 || long("")?.0 != 0 {
        return Err(format!("{drawn} of {all} long names warned of"));
    }
    // A name may be a list, each wording shorter than the last (`shorter`), and
    // the long names' warning goes by the shortest.
    let worded = controls(
        "0.5",
        "[controls]\nset = [\"Starship\", \"Ship\"]\n\n[[controls.sections]]\nname = [\"Flight deck\", \"Flight\"]\ncontrols = [\"map\"]\n\n[[controls.notes]]\non = \"RT\"\ntext = [\"Hold: Charge\", \"Charge\"]\n",
    )?;
    let forms = [
        ("Starship", "Ship"),
        ("Hold: Charge", "Charge"),
        ("Flight deck", "Flight"),
    ]
    .map(|(name, form)| (name.to_string(), vec![form.to_string()]));
    if worded.is_none_or(|controls| controls.set != "Starship" || controls.shorter != forms) {
        return Err("shorter wordings were not read".into());
    }
    for (set, why) in [
        ("[]", "`[controls].set`"),
        ("[\"Ship\", \"Starship\"]", "`[controls].set`"),
        ("[\"Ship\", \"Boat\"]", "`[controls].set`"),
        (
            "[\"Fives\", \"Four\", \"Thr\", \"Tw\", \"O\"]",
            "`[controls].set`",
        ),
        ("[\"Ship\", 1]", "`[controls].set`"),
    ] {
        refused("0.5", &format!("[controls]\nset = {set}\n"), why)?;
    }
    let input = |controls: &str| {
        let text = ship_toml("0.5", controls);
        let at = text.find("[inputs.").unwrap_or(0);
        let named =
            text[at..].replacen("name = \"", "name = [\"Engage the engines at once\", \"", 1);
        let named = named.replacen("\"\n", "\"]\n", 1);
        ModManifest::from_toml(&format!("{}{named}", &text[..at]))
    };
    let own = input("[controls]\nset = \"Ship\"\n")?;
    if own
        .controls
        .as_ref()
        .is_none_or(|own| own.shorter.len() != 1)
        || !own.long_control_names().is_empty()
    {
        return Err(format!("an input's wordings read as {:?}", own.controls));
    }
    match input("") {
        Err(error) if error.contains("need a `[controls]` section") => {}
        other => return Err(format!("wordings with no page: {:?}", other.map(|_| ()))),
    }
    // Sections are any mod's too.
    let sectioned = controls(
        "0.5",
        "[controls]\nset = \"Ship\"\n\n[[controls.sections]]\nname = \"Flight\"\ncontrols = [\"boost\", \"map\"]\n",
    )?;
    let section = record::ControlSection {
        name: "Flight".into(),
        controls: vec!["boost".into(), "map".into()],
    };
    if sectioned.is_none_or(|controls| controls.sections != [section]) {
        return Err("a section was not read".into());
    }
    for (text, why) in [
        ("[controls.gamepad]\nmap = \"LB+Y\"\n", "only a combat mode"),
        ("[controls.keys]\nmap = \"KeyM\"\n", "only a combat mode"),
        ("about = \"Fly with {rt}.\"\n", "only a combat mode"),
        ("guns = false\n", "only a combat mode"),
        ("guns = \"no\"\n", "`[controls].guns`"),
        ("[controls.names]\nmap = \"Chart\"\n", "only a combat mode"),
        ("[controls.names]\nmap = 1\n", "`[controls.names].map`"),
        (
            "[controls.names]\nguns = \"Turbolaser battery\"\n",
            "`[controls.names].guns`",
        ),
        (
            "guns = false\n\n[controls.gamepad_guns]\naim = \"RB\"\n",
            "only a combat mode",
        ),
        ("about = []\n", "`[controls].about`"),
        ("about = 3\n", "`[controls].about`"),
        (
            "[[controls.presets]]\nname = \"Lefty\"\nabout = \"For the left hand\"\ngamepad = { map = \"A\" }\n",
            "only a combat mode",
        ),
        (
            "[[controls.presets]]\nname = \"Lefty\"\ngamepad = { map = \"A\" }\n",
            "`[[controls.presets]]`",
        ),
        // Several wordings are read, and refused here only as this mod is no
        // combat mode; an empty list, or a last one too long, is wrong itself.
        (
            "[[controls.presets]]\nname = \"Lefty\"\nabout = [\"For the left hand, with the attacks there\", \"For the left hand\"]\ngamepad = { map = \"A\" }\n",
            "only a combat mode",
        ),
        (
            "[[controls.presets]]\nname = \"Lefty\"\nabout = []\ngamepad = { map = \"A\" }\n",
            "`[[controls.presets]]`",
        ),
        (
            "[[controls.presets]]\nname = \"Lefty\"\nabout = [\"Short\", \"A last wording that is far longer than the smallest window has room for\"]\ngamepad = { map = \"A\" }\n",
            "`[[controls.presets]]`",
        ),
        (
            "[[controls.sections]]\nname = \"Flight\"\ncontrols = []\n",
            "`[[controls.sections]]`",
        ),
        (
            "[[controls.sections]]\ncontrols = [\"map\"]\n",
            "`[[controls.sections]]`",
        ),
        ("[controls.gamepad]\nmap = 1\n", "`[controls.gamepad].map`"),
        ("[controls.keys]\nMap = \"KeyM\"\n", "`[controls.keys].Map`"),
        ("[[controls.notes]]\non = \"RT\"\n", "`[[controls.notes]]`"),
        (
            "[[controls.notes]]\non = \"RT\"\ntext = \"A line far too long for a button's callout\"\n",
            "`[[controls.notes]]`",
        ),
    ] {
        refused("0.5", &format!("[controls]\nset = \"Ship\"\n\n{text}"), why)?;
    }
    // A combat mode says whether it builds on the game's controls and whether
    // guns have buttons of their own, and is asked what it does not
    // (`ModManifest::controls_unsaid`).
    for (own, guns, asked) in [
        ("", None, 2),
        ("guns = true\n", Some(true), 1),
        ("leaves_out = []\n", None, 1),
        ("leaves_out = [\"jump\"]\nguns = false\n", Some(false), 0),
        ("leaves_out = \"all\"\n", None, 0),
    ] {
        let text = ship_toml("0.5", &format!("[sim]\nreplaces = [\"combat.action\"]\nswitchable = true\n\n[controls]\nset = \"Ship\"\n{own}"))
            .replace("inputs = true\n", "inputs = true\nsim_replace = true\n");
        let manifest = ModManifest::from_toml(&text)?;
        let read = manifest
            .controls
            .as_ref()
            .and_then(|controls| controls.guns);
        if read != guns || manifest.controls_unsaid().len() != asked {
            return Err(format!(
                "{own:?} read as {read:?}, asked {:?}",
                manifest.controls_unsaid()
            ));
        }
    }
    let no_inputs = "[mod]\nid = \"starship\"\nname = \"Starship\"\nversion = \"0.1.0\"\ngame = \"tsl\"\ntier = 1\nengine_api = \"0.5\"\n\n[controls]\nset = \"Ship\"\n";
    match ModManifest::from_toml(no_inputs) {
        Err(error) if error.contains("no `[inputs.<id>]`") => {}
        other => return Err(format!("a set with no inputs: {other:?}")),
    }
    Ok("read under 0.5 with \"all\", a list or nothing left out; refused under 0.4, with no or a bad name, a bad leaves_out, an unknown key, or no inputs".into())
}

/// With no session, the main menu's pages of controls have a built-in mode's
/// set, and the Combat Mode setting's is the one in force.
#[cfg(feature = "probes")]
fn menu_sets() -> Result<String, String> {
    const MODE: &str = "probe.classic";
    let mut builder = sim::CombatModeRegistry::builder();
    let mut mode = sim::hooks::ModeDescription::new(MODE, "1.0.0");
    mode.caps = ModeCaps::KOTOR_CONTROLS;
    builder
        .register_builtin(0xFF00, mode)
        .map_err(|key| format!("{key:?} is registered twice"))?;
    let (inputs, ids) = menu_controls(&builder.build(), false);
    let mut vm = ui::vm::ViewModel::default();
    vm.settings.insert(
        ui::screens::combat_options::COMBAT_MODE_KEY.to_string(),
        MODE.to_string(),
    );
    vm.combat.modes = vec![ui::vm::CombatModeView {
        mod_id: MODE.to_string(),
        title: "Classic".to_string(),
        ..Default::default()
    }];
    let mut app = App::new();
    app.insert_resource(inputs)
        .insert_resource(ids)
        .init_resource::<ActiveCombatModes>()
        .init_resource::<ActiveModeCapabilities>()
        .insert_resource(Ui::new(
            ui::screen::Stack::new(ui::screens::open),
            None,
            vm,
            true,
        ))
        .add_systems(Update, publish_modes);
    app.update();
    let vm = &app.world().resource::<Ui>().vm;
    let sets: Vec<&str> = vm.pad_sets.iter().map(|set| set.id.as_str()).collect();
    let shown = format!("sets {sets:?}, in force {:?}", vm.pad_set);
    if sets == [PAD_SET_JA, MODE] && vm.pad_set == MODE {
        Ok(shown)
    } else {
        Err(shown)
    }
}

/// A combat mode whose controls start from scratch (`leaves_out = "all"`) has in
/// play, and on its page, none of the game's but those it gives a button and
/// those of `KEPT`, nor walking, unless it moves characters itself; one that
/// leaves out some stops those. Jedi Academy's are whole again after it.
#[cfg(feature = "probes")]
fn from_scratch() -> Result<String, String> {
    use crate::settings::{ACTIONS, Action, PAD_LIVE, STICK, Settings};
    use session::mod_hooks::{ModInputs, ResolvedControlSet};
    let made = |leaves_out: record::LeavesOut, moves: bool| {
        let inputs = crate::settings::ActiveModInputs(ModInputs {
            sim_modes: vec![SimModeSpec {
                mod_index: 0,
                switchable: true,
                caps: ModeCaps::NONE,
                ground_nav: false,
            }],
            entries: vec![session::mod_hooks::ResolvedModInput {
                mod_id: "wing".into(),
                mod_name: "wing".into(),
                mod_index: 0,
                input_id: "go".into(),
                setting_key: "modkey.wing.go".into(),
                name: "Go".into(),
                default_key: None,
                default_gamepad: None,
                default_gamepad_guns: None,
                kind: session::mod_hooks::ResolvedModInputKind::Held { bit: 0 },
            }],
            control_sets: vec![ResolvedControlSet {
                mod_id: "wing".into(),
                name: "Wing".into(),
                leaves_out,
                moves,
                gamepad: vec![
                    ("map".into(), "LB+Y".into()),
                    ("view".into(), "none".into()),
                ],
                ..Default::default()
            }],
            ..Default::default()
        });
        let ids = CombatModeIds([(0, "wing".to_string())].into());
        pad_sets(Some(&inputs), &ids, &[], true)
    };
    let whole = Settings::defaults();
    let mut wrong = Vec::new();
    for (what, leaves_out, moves) in [
        ("from scratch", record::LeavesOut::All, false),
        ("from scratch, moving", record::LeavesOut::All, true),
        (
            "without jump",
            record::LeavesOut::These(vec!["jump".into()]),
            false,
        ),
        ("built on", record::LeavesOut::These(Vec::new()), false),
    ] {
        let scratch = leaves_out == record::LeavesOut::All;
        let mut settings = Settings::defaults();
        settings.note_pad_sets(&made(leaves_out, moves));
        settings.apply(PAD_LIVE, "wing");
        let (keys, pads) = (settings.played_keys(), settings.played_pads());
        for (action, name, ..) in &ACTIONS {
            let walks = STICK.contains(action);
            let acts = if scratch {
                KEPT.contains(action) || *action == Action::Map || walks && moves
            } else {
                what == "built on" || *action != Action::Jump
            };
            let key = settings.keys().binding(*action).filter(|_| acts);
            let chord = settings.pads().chord(*action).filter(|_| acts);
            if keys.binding(*action) != key || pads.chord(*action) != chord {
                wrong.push(format!("{what}: {name}"));
            }
        }
        if pads.still != (scratch && !moves) {
            wrong.push(format!("{what}: the stick still {}", pads.still));
        }
        if pads
            .chord(Action::Map)
            .map(crate::pad::Chord::name)
            .as_deref()
            != Some("LB+North")
        {
            wrong.push(format!("{what}: the map"));
        }
        settings.apply(PAD_LIVE, PAD_SET_JA);
        if settings.played_pads() != whole.pads()
            || (ACTIONS.iter()).any(|(action, ..)| {
                settings.played_keys().binding(*action) != whole.keys().binding(*action)
            })
        {
            wrong.push(format!("{what}: Jedi Academy's after it"));
        }
    }
    if wrong.is_empty() {
        Ok("from scratch, moving itself, without jump, built on".into())
    } else {
        Err(format!("{wrong:?}"))
    }
}

#[cfg(feature = "probes")]
fn pad_sets_made() -> Result<String, String> {
    use session::mod_hooks::{
        ModInputs, ResolvedControlSet, ResolvedModInput, ResolvedModInputKind,
    };
    const CLASSIC: &str = "test.old.rules";
    let mode = |index: u16, caps: ModeCaps| SimModeSpec {
        mod_index: index,
        switchable: true,
        caps,
        ground_nav: false,
    };
    let input = |mod_id: &str| ResolvedModInput {
        mod_id: mod_id.into(),
        mod_name: mod_id.into(),
        mod_index: 0,
        input_id: "go".into(),
        setting_key: format!("modkey.{mod_id}.go"),
        name: "Go".into(),
        default_key: None,
        default_gamepad: None,
        default_gamepad_guns: None,
        kind: ResolvedModInputKind::Held { bit: 0 },
    };
    let pairs = |given: &[(&str, &str)]| -> Vec<(String, String)> {
        (given.iter())
            .map(|(name, bound)| (name.to_string(), bound.to_string()))
            .collect()
    };
    let noted = |on: &str, text: &str| record::ControlNote {
        on: on.into(),
        text: text.into(),
    };
    let inputs = crate::settings::ActiveModInputs(ModInputs {
        entries: vec![input("starship"), input("racing")],
        sim_modes: vec![
            mode(0, ModeCaps::KOTOR_CONTROLS),
            mode(1, ModeCaps::NONE),
            mode(2, ModeCaps::NONE),
        ],
        control_sets: vec![
            ResolvedControlSet {
                mod_id: "starship".into(),
                name: "Starship".into(),
                leaves_out: record::LeavesOut::All,
                notes: vec![noted("go", "Hold: Boost"), noted("nothing", "Lost")],
                ..Default::default()
            },
            ResolvedControlSet {
                mod_id: "racing".into(),
                name: "Swoop racing".into(),
                leaves_out: record::LeavesOut::These(vec!["jump".into(), "wheel".into()]),
                guns: Some(false),
                moves: false,
                gamepad: pairs(&[("map", "LB+Y:Hold"), ("view", "none"), ("nope", "A")]),
                keys: pairs(&[("map", "B"), ("journal", "NoKey")]),
                gamepad_guns: pairs(&[("saber_style", "none")]),
                names: pairs(&[("map", "Track chart"), ("guns", "Turret")]),
                notes: vec![
                    noted("RT", "Brake"),
                    noted("LB+RS", "Look back"),
                    noted("map", "Track"),
                ],
                presets: vec![record::ControlPreset {
                    mode: String::new(),
                    name: "Lefty".into(),
                    about: vec![
                        "Go with {lt}, and look at the map.".into(),
                        "Go with {lt}.".into(),
                    ],
                    gamepad: pairs(&[("go", "LT"), ("map", "LB+RT:Hold"), ("nope", "A")]),
                    gamepad_guns: pairs(&[("aim", "RB"), ("nope", "A")]),
                }],
                about: vec!["Go with {rt}.".into()],
                sections: vec![record::ControlSection {
                    name: "Driving".into(),
                    controls: vec!["go".into(), "nope".into(), "map".into()],
                }],
                shorter: vec![("Swoop racing".into(), vec!["Racing".into()])],
            },
        ],
        ..Default::default()
    });
    let ids = CombatModeIds(
        [
            (0, CLASSIC.to_string()),
            (1, "quiet".to_string()),
            (2, "racing".to_string()),
        ]
        .into(),
    );
    let modes = vec![
        ui::vm::CombatModeView {
            mod_id: CLASSIC.into(),
            title: "Classic KOTOR".into(),
        },
        ui::vm::CombatModeView {
            mod_id: "racing".into(),
            title: "Racing rules".into(),
        },
    ];
    let sets = pad_sets(Some(&inputs), &ids, &modes, true);
    let seen: Vec<(String, String, bool, usize)> = (sets.iter())
        .map(|set| (set.id.clone(), set.name.clone(), set.all_off, set.off.len()))
        .collect();
    let classic_off = (sets.iter())
        .find(|set| set.id == CLASSIC)
        .is_some_and(|set| {
            ["jump", "next_power", "bar_setup"]
                .iter()
                .all(|own| set.off.iter().any(|name| name == own))
                && !set.all_off
                && (set.defaults.iter()).any(|(action, _)| action == "break")
                && set.off.iter().any(|off| off == "holster")
                && !set.off.iter().any(|off| off == "security")
        })
        && sets[0].defaults.is_empty();
    let ids: Vec<&str> = seen.iter().map(|(id, ..)| id.as_str()).collect();
    let names: Vec<&str> = seen.iter().map(|(_, name, ..)| name.as_str()).collect();
    let racing = sets.iter().find(|set| set.id == "racing");
    let starship = sets.iter().find(|set| set.id == "starship");
    let lines = |set: &ui::vm::PadSet| -> Vec<String> {
        (set.notes.iter())
            .map(|note| format!("{}: {}", note.on, note.words))
            .collect()
    };
    // What acts only in the power wheel is left out with it.
    let no_wheel = [
        "jump",
        "wheel",
        "previous_power",
        "next_power",
        "wheel_previous_interaction",
        "wheel_next_interaction",
        "wheel_next_character",
        "wheel_cancel",
    ];
    let ok = ids == ["ja", CLASSIC, "racing", "starship"]
        && names
            == [
                ui::strings::SABER_RULES_JA,
                "Classic",
                "Swoop racing",
                "Starship",
            ]
        && classic_off
        && racing.is_some_and(|set| {
            set.off == no_wheel && set.mods == ["racing"] && set.guns == Some(false)
        })
        && starship.is_some_and(|set| set.all_off && set.mods == ["starship"])
        && racing.is_some_and(|set| {
            set.keys.off == no_wheel
                && set.defaults
                    == pairs(&[
                        ("map", "LB+North:Hold"),
                        ("view", "none"),
                        ("pad_gun.saber_style", crate::settings::GUN_SAME),
                    ])
                && set.names == pairs(&[("map", "Track chart")])
                && set.weapons == ["", "Turret"]
                && set.shorter.starts_with(
                    &[
                        ("Swoop racing", "Racing"),
                        ("Swoop racing Default", "Racing Default"),
                        ("Swoop racing Custom", "Racing Custom"),
                    ]
                    .map(|(name, form)| (name.to_string(), vec![form.to_string()])),
                )
                && set.keys.defaults == pairs(&[("map", "KeyB")])
                && set.sections == [("Driving".to_string(), vec!["go".to_string(), "map".into()])]
        })
        && racing.is_some_and(|set| {
            set.presets.len() == 1
                && set.presets[0].title == "Lefty"
                && set.presets[0].about.len() == 2
                && set.about == ["Go with {rt}."]
                && set.presets[0].binds
                    == pairs(&[
                        ("modpad.racing.go", "LeftTrigger2"),
                        ("map", "LB+RightTrigger2:Hold"),
                        ("pad_gun.aim", "RightTrigger"),
                    ])
        })
        && racing.map(lines).as_deref()
            == Some(
                &[
                    "RightTrigger2: Brake",
                    "RightThumb: With {with}: Look back",
                    "pad.map: Track",
                ]
                .map(String::from)[..],
            )
        && starship.map(lines).as_deref()
            == Some(&["pad.modpad.starship.go: Hold: Boost".to_string()][..])
        && pad_sets(None, &CombatModeIds::default(), &[], true).is_empty();
    if ok {
        Ok("Jedi Academy's first; Classic's leaves out what it turns off; a mode with controls of its own named by its [controls]; a mode changing nothing left out; a mod's own set last".into())
    } else {
        Err(format!(
            "sets {seen:?}; racing {racing:?}; starship {starship:?}"
        ))
    }
}
