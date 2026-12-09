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
use ui::screens::combat_options::{CombatChoice, combat_choice, controls_preset};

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
            let settings = mod_setting_views(&solved.manifest.settings);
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
            .init_resource::<HostCameraRig>()
            .init_resource::<ClassicTarget>()
            .init_resource::<StealthToggleLatch>()
            .add_systems(
                PreUpdate,
                classic_controls
                    .in_set(crate::pad::Sampled)
                    .after(crate::photo_mode::take_keys),
            )
            .add_systems(
                Update,
                (
                    publish_modes
                        .in_set(ModesPublished)
                        .before(crate::ui_view::Stepped),
                    cycle_classic_target
                        .after(ModesPublished)
                        .before(crate::view_mods::ViewModsStepped),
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
    modes: Res<ActiveCombatModes>,
    ui: Option<Res<Ui>>,
    (keys_in, mouse_in, keymap, replies, hud_events): (
        Option<Res<ButtonInput<KeyCode>>>,
        Option<Res<ButtonInput<MouseButton>>>,
        Option<Res<crate::settings::KeyMap>>,
        Option<Res<crate::dialogue_view::ReplyInput>>,
        Option<Res<crate::view_mods::HudEvents>>,
    ),
    actions: Option<ResMut<crate::pad::Actions>>,
    mut rig: ResMut<HostCameraRig>,
    mut classic_target: ResMut<ClassicTarget>,
) {
    rig.pan = 0.0;
    classic_target.pending_cycle = 0;
    if !modes.any() {
        classic_target.entity_id = None;
        return;
    }
    let Some(mut actions) = actions else {
        return;
    };
    let ui_open = ui.as_deref().is_some_and(|ui| ui.stack.is_open());
    let preset = ui
        .as_deref()
        .map_or(session::view_rig::ControlsPreset::Classic, |ui| {
            session::view_rig::ControlsPreset::parse(controls_preset(&ui.vm))
        });
    let talking = replies.is_some_and(|r| r.active);
    let hud_captured = hud_events.is_some_and(|h| h.captured);
    let key_held = |code| keys_in.as_deref().is_some_and(|k| k.pressed(code));
    let key_pressed = |code| keys_in.as_deref().is_some_and(|k| k.just_pressed(code));
    let mouse_held = |btn| mouse_in.as_deref().is_some_and(|m| m.pressed(btn));

    let out = session::view_rig::resolve_controls(session::view_rig::ClassicControlsInput {
        mode_active: true,
        preset,
        ui_open,
        talking,
        hud_captured,
        move_forward: actions.held(crate::settings::Action::Forward),
        move_backward: actions.held(crate::settings::Action::Backward),
        move_left: actions.held(crate::settings::Action::Left),
        move_right: actions.held(crate::settings::Action::Right),
        key_z_held: key_held(KeyCode::KeyZ),
        key_c_held: key_held(KeyCode::KeyC),
        key_q_pressed: key_pressed(KeyCode::KeyQ),
        key_e_pressed: key_pressed(KeyCode::KeyE),
        lmb_held: mouse_held(MouseButton::Left),
        rmb_held: mouse_held(MouseButton::Right),
    });
    rig.pan = out.camera_pan;
    classic_target.pending_cycle = out.target_cycle;
    if !out.classic_active {
        return;
    }
    actions.set_held(crate::settings::Action::Forward, out.forward);
    actions.set_held(crate::settings::Action::Left, out.strafe_left);
    actions.set_held(crate::settings::Action::Right, out.strafe_right);

    // Suppress stock JA actions bound to Z / C / Q / E while Classic KOTOR
    // controls repurpose those keys for strafing and target cycling.
    let keymap = keymap
        .as_deref()
        .unwrap_or_else(|| crate::settings::KeyMap::defaults());
    for (action, key) in [
        (crate::settings::Action::Break, KeyCode::KeyZ),
        (crate::settings::Action::Crouch, KeyCode::KeyC),
        (crate::settings::Action::Solo, KeyCode::KeyQ),
        (crate::settings::Action::Use, KeyCode::KeyE),
    ] {
        if keymap.key(action) == Some(key) {
            actions.set_held(action, false);
            actions.clear_pressed(action);
        }
    }
}

/// Resolves Classic KOTOR `Q`/`E` hostile target cycling against the current
/// presented snapshot, filtering strictly through `view_entity_visible` so
/// stealthed/hidden enemies are never targeted.
#[allow(clippy::type_complexity)]
fn cycle_classic_target(
    modes: Res<ActiveCombatModes>,
    (presented, own, swap): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<OwnSeat>>,
        Option<Res<crate::sim_host::SceneSwap>>,
    ),
    mut classic_target: ResMut<ClassicTarget>,
    mut targeted: Option<ResMut<crate::target_view::Targeted>>,
) {
    if !modes.any() {
        classic_target.entity_id = None;
        classic_target.pending_cycle = 0;
        return;
    }
    let step = std::mem::take(&mut classic_target.pending_cycle);
    let (Some(presented), Some(own)) = (presented, own) else {
        return;
    };
    let snapshot = presented.0.current();
    let Some(me) = snapshot.standing(own.0).or_else(|| snapshot.body(own.0)) else {
        classic_target.entity_id = None;
        return;
    };
    let level = swap.as_deref().map(|s| &s.level);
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

    let mut hostiles: Vec<(u32, f32)> = Vec::new();
    for e in &snapshot.entities {
        let Some(f) = e.fighter.as_ref() else {
            continue;
        };
        if e.id == me.id || f.hp <= 0 {
            continue;
        }
        let in_party =
            (!full_ff && matches!(e.kind, sim::Kind::Avatar(_))) || f.mind.leader.is_some();
        let facts = instances.as_ref().and_then(|inst| inst.of_entity(e));
        let sheet = e.sheet.or_else(|| facts.and_then(|fl| fl.sheet));
        let faction = f.faction.or_else(|| sheet.map(|s| s.faction)).unwrap_or(0);
        let hostile = if full_ff && matches!(e.kind, sim::Kind::Avatar(_)) {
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
        };
        if !hostile {
            continue;
        }
        if !mod_abi::view::view_entity_visible(
            false,
            in_party,
            true,
            f.hidden,
            f.effects.invisible(snapshot.time_ms).0,
            sees_invisible,
            f.covert.stealth,
        ) {
            continue;
        }
        let d = [
            e.position[0] - me.position[0],
            e.position[1] - me.position[1],
            e.position[2] - me.position[2],
        ];
        hostiles.push((e.id.0, sim::math::dot(d, d).sqrt()));
    }

    let current = classic_target.entity_id.or_else(|| {
        targeted
            .as_deref()
            .and_then(|t| t.object)
            .and_then(|n| sim::target::entity(snapshot, n))
            .map(|e| e.id.0)
    });
    let next = session::view_rig::cycle_hostile_target(&hostiles, current, step);
    classic_target.entity_id = next;
    if step != 0
        && let Some(entity_id) = next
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
    modes: Res<ActiveCombatModes>,
    mut rig: ResMut<HostCameraRig>,
    time: Res<Time<Real>>,
    (scroll, motion, buttons): (
        Option<Res<bevy::input::mouse::AccumulatedMouseScroll>>,
        Option<Res<bevy::input::mouse::AccumulatedMouseMotion>>,
        Option<Res<ButtonInput<MouseButton>>>,
    ),
    (mod_cursor, hud_events, ui, replies, photo, overlay, presented): (
        Option<Res<crate::view_mods::ModCursor>>,
        Res<crate::view_mods::HudEvents>,
        Option<Res<Ui>>,
        Option<Res<crate::dialogue_view::ReplyInput>>,
        Option<Res<crate::photo_mode::PhotoMode>>,
        Option<Res<crate::reshade::Overlay>>,
        Option<Res<PresentedSnapshot>>,
    ),
) {
    rig.active = modes.any();
    rig.real_dt = time.delta_secs();
    if !rig.active {
        rig.input = Default::default();
        return;
    }
    let ui_open = ui.is_some_and(|ui| ui.stack.is_open());
    let talking = replies.is_some_and(|r| r.active);
    let context = session::view_rig::CursorContext {
        overlay: overlay.is_some_and(|o| o.0),
        ui_open,
        talking,
        photo: photo.is_some_and(|p| p.is_on()),
        minigame: presented.is_some_and(|p| p.0.current().minigame.is_some()),
        mod_mode: mod_cursor.and_then(|cursor| cursor.mode),
        rmb_held: buttons.is_some_and(|buttons| buttons.pressed(MouseButton::Right)),
    };
    let wheel = scroll
        .filter(|_| !ui_open && !talking && !hud_events.captured)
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
