//! Checks of a vehicle in a combat mode that has KOTOR's controls.
//!
//! The mode takes many keys and buttons for itself, frees the mouse pointer and has a camera
//! of its own. All of these belong to the vehicle while the player sits in one.

use std::sync::Arc;

use bevy::input::gamepad::{
    GamepadConnection, GamepadConnectionEvent, RawGamepadButtonChangedEvent, RawGamepadEvent,
};
use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
use bevy::input::{ButtonState, InputPlugin};
use session::mod_hooks::{ResolvedModInput, ResolvedModInputKind};
use sim::probe::{Checks, check};

use super::*;
use crate::pad::{Actions, ModActions, PadPresses, SticksPlugin};
use crate::settings::{Action, ActiveModInputs, KeyMap, ModKeyMap, ModPadMap, mod_pad_chord};
use crate::view_mods::{HudEvents, ModCursor};

const MODE: &str = "test.classic";

/// The keys of the ship, which the mode has too, and what each of them does.
const KEYS: [Action; 5] = [
    Action::Jump,
    Action::Crouch,
    Action::Kick,
    Action::Bar1,
    Action::Wheel,
];

/// The keys and the pad of a player whose combat mode has KOTOR's controls.
struct Desk {
    app: App,
    pad: Entity,
}

impl Desk {
    fn new() -> Self {
        let mode = SimModeSpec {
            mod_index: 0,
            caps: ModeCaps::COMBAT_ACTION
                | ModeCaps::KOTOR_HUD
                | ModeCaps::KOTOR_CONTROLS
                | ModeCaps::KOTOR_RIG
                | ModeCaps::FREE_CURSOR,
            ground_nav: true,
            switchable: true,
        };
        let mut inputs = ActiveModInputs::default();
        inputs.0.sim_modes.push(mode);
        let world = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena());
        let mut snapshot = world.expect("the arena").snapshot();
        snapshot.active_sim_modes = vec![0];
        // The right trigger picks the next target in the mode.
        let next = ResolvedModInput {
            mod_id: MODE.into(),
            mod_name: "Test".into(),
            mod_index: 0,
            input_id: "pad_target_next".into(),
            name: "Next Combat Target".into(),
            setting_key: format!("modkey.{MODE}.pad_target_next"),
            default_key: None,
            default_gamepad: Some("RT".into()),
            kind: ResolvedModInputKind::View { tag: 1 },
            channel: None,
        };
        let mut ids = CombatModeIds::default();
        ids.0.insert(0, MODE.into());
        let mut app = App::new();
        app.add_plugins((InputPlugin, SticksPlugin))
            .insert_resource(crate::scene::Headless(false))
            .insert_resource(ids)
            .insert_resource(inputs)
            .insert_resource(ModKeyMap {
                entries: vec![(next.clone(), None)],
            })
            .insert_resource(ModPadMap {
                entries: vec![(next, mod_pad_chord("RT"))],
            })
            .insert_resource(PresentedSnapshot(
                sim::Presented::shared(Arc::new(snapshot)),
                Vec::new(),
            ))
            .init_resource::<ActiveCombatModes>()
            .init_resource::<ActiveModeCapabilities>()
            .init_resource::<ModeGeneration>()
            .init_resource::<HostCameraRig>()
            .init_resource::<ClassicTarget>()
            .init_resource::<StealthToggleLatch>()
            .init_resource::<HudEvents>()
            .init_resource::<ModCursor>()
            .init_resource::<Actions>()
            .init_resource::<ModActions>()
            .init_resource::<PadPresses>()
            .init_resource::<Outgoing>()
            .init_resource::<VehicleUse>()
            .init_resource::<Time>()
            .init_resource::<Time<Real>>()
            .add_systems(
                PreUpdate,
                (crate::pad::sample, classic_controls)
                    .chain()
                    .after(crate::pad::Settled),
            )
            .add_systems(
                Update,
                (publish_modes, reset_mode_client_state, read_rig_input).chain(),
            );
        let pad = app.world_mut().spawn_empty().id();
        let connection = GamepadConnection::Connected {
            name: "test pad".into(),
            vendor_id: None,
            product_id: None,
        };
        (app.world_mut()).write_message(GamepadConnectionEvent::new(pad, connection));
        let mut desk = Self { app, pad };
        desk.frames();
        desk
    }

    /// What a frame changes takes effect in the next one.
    fn frames(&mut self) {
        self.app.update();
        self.app.update();
    }

    fn sit(&mut self, sits: bool) {
        // The mode's screen sets the pointer free in each frame on foot.
        let free = ModCursor {
            mode: Some(mod_abi::view::cursor_mode::FREE_RMB_ORBIT),
            ..ModCursor::default()
        };
        self.app.insert_resource(free);
        self.app.insert_resource(if sits {
            VehicleUse::piloting()
        } else {
            VehicleUse::default()
        });
        self.frames();
    }

    /// Whether `action` is held while its key is down.
    fn key(&mut self, action: Action) -> bool {
        let code = KeyMap::defaults().key(action);
        let code = code.expect("a key of the keyboard");
        self.keyboard(code, ButtonState::Pressed);
        let held = self.actions().held(action);
        self.keyboard(code, ButtonState::Released);
        held
    }

    /// The keyboard reports a key as it does in the game. The systems see that it was pressed
    /// just now.
    fn keyboard(&mut self, key_code: KeyCode, state: ButtonState) {
        (self.app.world_mut()).write_message(KeyboardInput {
            key_code,
            logical_key: Key::Unidentified(NativeKey::Unidentified),
            state,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
        self.app.update();
    }

    /// Whether the right trigger fires, and whether it picks a target.
    fn trigger(&mut self) -> (bool, bool) {
        self.button(1.0);
        let fires = self.actions().held(Action::Attack);
        let picks = !(self.app.world().resource::<ModActions>().held).is_empty();
        self.button(0.0);
        (fires, picks)
    }

    fn button(&mut self, value: f32) {
        let button = GamepadButton::RightTrigger2;
        let change = RawGamepadButtonChangedEvent::new(self.pad, button, value);
        (self.app.world_mut()).write_message(RawGamepadEvent::Button(change));
        self.app.update();
    }

    fn actions(&self) -> Actions {
        *self.app.world().resource::<Actions>()
    }

    /// The parts of the mode that hold the mouse and the camera now.
    fn mode_has(&self) -> [bool; 3] {
        let world = self.app.world();
        let caps = world.resource::<ActiveModeCapabilities>();
        [
            caps.has(ModeCaps::KOTOR_RIG),
            caps.provider(ModeCaps::KOTOR_HUD).is_some(),
            world.resource::<ModCursor>().mode.is_some(),
        ]
    }

    /// Presses the key E. The answer is whether it is the use key then, and which target it
    /// picks.
    fn use_key(&mut self, offers: bool) -> (bool, i8) {
        self.app.world_mut().resource_mut::<VehicleUse>().offers = offers;
        self.keyboard(KeyCode::KeyE, ButtonState::Pressed);
        let is_use = self.actions().pressed(Action::Use);
        let target = self.app.world().resource::<ClassicTarget>().pending_cycle;
        self.keyboard(KeyCode::KeyE, ButtonState::Released);
        (is_use, target)
    }
}

fn keys() -> Result<String, String> {
    let mut desk = Desk::new();
    let on_foot = KEYS.map(|key| desk.key(key));
    let trigger = desk.trigger();
    desk.sit(true);
    let seated = KEYS.map(|key| desk.key(key));
    let fires = desk.trigger();
    desk.sit(false);
    let after = (KEYS.map(|key| desk.key(key)), desk.trigger());
    check(
        on_foot == [false; 5]
            && trigger == (false, true)
            && seated == [true; 5]
            && fires == (true, false)
            && after == (on_foot, trigger),
        format!(
            "on foot {on_foot:?} {trigger:?}, in the seat {seated:?} {fires:?}, after it {after:?}"
        ),
    )
}

fn mouse() -> Result<String, String> {
    let mut desk = Desk::new();
    let on_foot = desk.mode_has();
    desk.sit(true);
    let seated = desk.mode_has();
    let is_on = desk.app.world().resource::<ActiveCombatModes>().has(MODE);
    desk.sit(false);
    let after = desk.mode_has();
    check(
        on_foot[..2] == [true; 2] && seated == [false; 3] && is_on && after[..2] == [true; 2],
        format!("on foot {on_foot:?}, in the seat {seated:?}, after it {after:?}, mode {is_on}"),
    )
}

fn boards() -> Result<String, String> {
    let mut desk = Desk::new();
    let (nothing, ship) = (desk.use_key(false), desk.use_key(true));
    let again = desk.use_key(false);
    check(
        nothing == (false, 1) && ship == (true, 0) && again == nothing,
        format!("without a ship {nothing:?}, beside a ship {ship:?}, then {again:?}"),
    )
}

/// `ui look 30 5` of a run without a window turns the camera of the mode. It turns nothing there
/// in a seat, where the ship's own camera takes the turn from [`Actions::look`].
fn looks() -> Result<String, String> {
    let mut desk = Desk::new();
    let turned = |desk: &mut Desk| {
        let mut scripted = crate::scripted_input::ScriptedPlayInput::default();
        let is_known = scripted.script(&["look", "30", "5"]);
        desk.app.insert_resource(scripted);
        let mut frame = || {
            let mut actions = Actions::default();
            (desk.app.world_mut())
                .resource_mut::<crate::scripted_input::ScriptedPlayInput>()
                .apply_to(&mut actions);
            desk.app.update();
            let rig = desk.app.world().resource::<HostCameraRig>();
            (rig.input.orbit_deg, actions.look.to_array())
        };
        (is_known, frame(), frame())
    };
    let on_foot = turned(&mut desk);
    desk.sit(true);
    let seated = turned(&mut desk);
    let (turn, none) = ([30.0, 5.0], [0.0; 2]);
    check(
        on_foot == (true, (turn, turn), (none, none))
            && seated == (true, (none, turn), (none, none)),
        format!("on foot {on_foot:?}, in the seat {seated:?}"),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "in KOTOR's combat mode a run's `ui look` turns the camera",
            looks(),
        ),
        (
            "in KOTOR's combat mode the keys and the triggers belong to the ship in a seat",
            keys(),
        ),
        (
            "in KOTOR's combat mode the mouse and the camera belong to the ship in a seat",
            mouse(),
        ),
        (
            "in KOTOR's combat mode E boards the ship that the screen offers",
            boards(),
        ),
    ]
}
