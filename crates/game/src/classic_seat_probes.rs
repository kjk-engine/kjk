//! Checks of a vehicle in a combat mode that has KOTOR's controls.
//!
//! The mode takes many keys and buttons for itself, frees the mouse pointer and has a camera
//! of its own. All of these belong to the vehicle while the player sits in one.

use std::sync::Arc;

use bevy::ecs::system::RunSystemOnce;
use bevy::input::gamepad::{
    GamepadConnection, GamepadConnectionEvent, RawGamepadButtonChangedEvent, RawGamepadEvent,
};
use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
use bevy::input::{ButtonState, InputPlugin};
use session::mod_hooks::{ResolvedModInput, ResolvedModInputKind};
use sim::probe::{Checks, check};
use sim::{Command, Seat, buttons};
use vehicle_probes::Drive;

use super::*;
use crate::pad::{Actions, ModActions, PadPresses, SticksPlugin};
use crate::settings::{Action, ActiveModInputs, KeyMap, ModKeyMap, ModPadMap, mod_pad_chord};
use crate::sim_host::{Look, OwnSeat, PlayerInput, SceneSwap};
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
                (crate::pad::sample, crate::photo_mode::take_keys)
                    .chain()
                    .in_set(crate::pad::Sampled)
                    .after(crate::pad::Settled),
            )
            .add_systems(
                Update,
                (publish_modes, reset_mode_client_state, read_rig_input).chain(),
            );
        vehicle_use::add_take_keys(&mut app);
        add_classic_controls(&mut app);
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

    /// The player sees the world of `drive`, in the scene of its level.
    fn show(&mut self, drive: &mut Drive) -> Result<(), String> {
        let mut snapshot = drive.snapshot()?;
        snapshot.active_sim_modes = vec![0];
        let shown = PresentedSnapshot(sim::Presented::shared(Arc::new(snapshot)), Vec::new());
        self.app.insert_resource(shown);
        self.app.insert_resource(OwnSeat(Seat(0)));
        self.app.insert_resource(SceneSwap {
            generation: 1,
            session_generation: 1,
            cell_rev: 0,
            body: None,
            level: drive.level().clone(),
            scene: true,
            resolver: None,
            step: None,
        });
        Ok(())
    }

    /// The game is in a pause of `paused_by` now, or in play. The orders from before are gone.
    fn pause(&mut self, paused_by: Option<Seat>) {
        let shown = self.app.world().resource::<PresentedSnapshot>();
        let mut snapshot = shown.0.current().clone();
        snapshot.paused_by = paused_by;
        let shown = PresentedSnapshot(sim::Presented::shared(Arc::new(snapshot)), Vec::new());
        self.app.insert_resource(shown);
        self.app.update();
        self.orders();
    }

    /// Takes what the player ordered since the last call.
    fn orders(&mut self) -> Vec<sim::action::Action> {
        std::mem::take(&mut self.app.world_mut().resource_mut::<Outgoing>().0)
    }

    fn offers(&mut self, offers: bool) {
        self.app.world_mut().resource_mut::<VehicleUse>().offers = offers;
    }

    /// Whether the host hears of the use key from a player in a seat.
    fn leaves(&self) -> bool {
        let used = self.app.world().resource::<VehicleUse>();
        let look = Look {
            pitch: 0.0,
            yaw: 0.0,
        };
        let look = (look, [0.0; 2]);
        let command = vehicle_use::steer(Some(used), &self.actions(), look, Command::default());
        used.seated.is_some() && command.buttons & buttons::USE != 0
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
        self.button(GamepadButton::RightTrigger2, 1.0);
        let fires = self.actions().held(Action::Attack);
        let picks = !(self.app.world().resource::<ModActions>().held).is_empty();
        self.button(GamepadButton::RightTrigger2, 0.0);
        (fires, picks)
    }

    fn button(&mut self, button: GamepadButton, value: f32) {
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
        self.offers(offers);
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

/// The player still holds E when the character sits already. The screen offers no seat from the
/// frame on that shows the character in it, and the mode ends a frame after that. Only the next
/// press gets the character out again.
fn stays() -> Result<String, String> {
    let mut desk = Desk::new();
    desk.show(&mut Drive::bike()?)?;
    desk.offers(true);
    desk.keyboard(KeyCode::KeyE, ButtonState::Pressed);
    let boards = desk.actions().pressed(Action::Use);
    desk.show(&mut Drive::riding()?)?;
    desk.offers(false);
    let first = [(); 5].map(|()| {
        desk.app.update();
        desk.leaves()
    });
    let sits = vehicle_use::sits(desk.app.world().get_resource());
    desk.keyboard(KeyCode::KeyE, ButtonState::Released);
    let up = desk.leaves();
    desk.keyboard(KeyCode::KeyE, ButtonState::Pressed);
    let next = desk.leaves();
    check(
        boards && sits && first == [false; 5] && !up && next,
        format!(
            "E is the use key beside the bike: {boards}. The player sits: {sits}. The held key gets the player out in the next 5 frames: {first:?}, the released one: {up}, the next press: {next}"
        ),
    )
}

/// KOTOR's mode pauses the game by itself when an enemy comes into sight. Space ends this pause
/// in a vehicle too. The press that did this is no jump, and Space starts no pause there.
fn resumes() -> Result<String, String> {
    let mut desk = Desk::new();
    let space = |desk: &mut Desk, paused_by: Option<Seat>| {
        desk.pause(paused_by);
        desk.keyboard(KeyCode::Space, ButtonState::Pressed);
        let jumps = desk.actions().held(Action::Jump);
        desk.app.update();
        let jumps = jumps || desk.actions().held(Action::Jump);
        desk.keyboard(KeyCode::Space, ButtonState::Released);
        (desk.orders(), jumps)
    };
    use sim::action::Action as Call;
    let on_foot = [None, Some(Seat(0))].map(|paused_by| space(&mut desk, paused_by));
    desk.sit(true);
    let seated = [None, Some(Seat(0)), None].map(|paused_by| space(&mut desk, paused_by));
    let want_on_foot = [(vec![Call::Break], false), (vec![Call::Resume], false)];
    let want_seated = [(vec![], true), (vec![Call::Resume], false), (vec![], true)];
    check(
        on_foot == want_on_foot && seated == want_seated,
        format!(
            "Space on foot, in play and in a pause: {on_foot:?}. Space in the seat, in play, in a pause and in play again: {seated:?}"
        ),
    )
}

/// RB ends such a pause too. In play it orders the ship to fly on. The press that ended the pause
/// is no such order.
fn resumes_with_the_pad() -> Result<String, String> {
    let mut desk = Desk::new();
    desk.show(&mut Drive::flying()?)?;
    desk.frames();
    let calls = [None, Some(Seat(0)), None].map(|paused_by| {
        desk.pause(paused_by);
        desk.button(crate::pad::RB, 1.0);
        desk.app.update();
        desk.button(crate::pad::RB, 0.0);
        desk.orders()
    });
    use sim::action::Action as Call;
    let [before, paused, after] = &calls;
    let flies_on = |calls: &[Call]| matches!(calls, [Call::OrderHelm(_)]);
    check(
        flies_on(before) && *paused == [Call::Resume] && flies_on(after),
        format!("RB in the pilot's seat, in play, in a pause and in play again: {calls:?}"),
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

/// `ui look to 90 0` turns the camera of the mode to 90 degrees, wherever the character looks. In a
/// seat the camera of the mode does not count.
fn looks_to() -> Result<String, String> {
    const CAMERA_DEG: f32 = 20.0;
    let mut desk = Desk::new();
    desk.show(&mut Drive::bike()?)?;
    desk.app.insert_resource(HostCameraRig {
        rig: Some(session::view_rig::CameraRig::new(CAMERA_DEG)),
        active: true,
        ..HostCameraRig::default()
    });
    let mut turned = |sits: bool| -> Result<f32, String> {
        let used = match sits {
            true => VehicleUse::piloting(),
            false => VehicleUse::default(),
        };
        let mut scripted = crate::scripted_input::ScriptedPlayInput::default();
        scripted.script(&["look", "to", "90", "0"]);
        let world = desk.app.world_mut();
        world.insert_resource(used);
        world.insert_resource(scripted);
        world.insert_resource(Actions::default());
        let done = world.run_system_once(crate::scripted_input::apply_scripted_play);
        done.map_err(|why| why.to_string())?;
        Ok(world.resource::<Actions>().look.x)
    };
    let (on_foot, seated) = (turned(false)?, turned(true)?);
    let presented = desk.app.world().resource::<PresentedSnapshot>();
    let body = presented.0.current().body(Seat(0));
    let own = body.and_then(|body| body.player.as_ref());
    let own_deg = own.ok_or("there is no character")?.view[1];
    // The view turns by degrees to the right, and the angle of a direction grows to the left.
    let is_near = |turn: f32, from: f32| (turn - (from - 90.0)).abs() < 0.1;
    check(
        !is_near(on_foot, own_deg) && is_near(on_foot, CAMERA_DEG) && is_near(seated, own_deg),
        format!(
            "the camera is at {CAMERA_DEG} degrees and the character at {own_deg:.1}. On foot the view turns by {on_foot:.1} degrees, and in a seat by {seated:.1}"
        ),
    )
}

/// Somebody sits down who looked to the side, and the view turns to the front of the vehicle. The
/// character comes from the room of a ship into space on this way. The game begins with new views in
/// the other cell, and then it sees the character sit down once more. The snapshot is still the old
/// one at that moment, and the view may not turn again. The ship would follow it.
fn turns_once() -> Result<String, String> {
    const ASIDE_DEG: f32 = 24.0;
    fn read(In(look): In<Look>, input: PlayerInput, presented: Res<PresentedSnapshot>) -> Vec2 {
        let read = input.read(presented.0.current(), Seat(0), look);
        read.turn.unwrap_or(Vec2::ZERO)
    }
    let mut desk = Desk::new();
    let mut drive = Drive::riding()?;
    desk.show(&mut drive)?;
    let snapshot = drive.snapshot()?;
    let own = snapshot.body(Seat(0)).and_then(|body| body.player.as_ref());
    let own = own.ok_or("there is no character")?;
    let [pitch, yaw] = [0, 1].map(|axis| sim::math::short_to_degrees(own.command_angles[axis]));
    // The player has already looked further to the left, and the snapshot does not have it yet.
    let mut look = Look {
        pitch,
        yaw: yaw + ASIDE_DEG,
    };
    let world = desk.app.world_mut();
    let mut turns = [Vec2::ZERO; 2];
    for turn in &mut turns {
        world.insert_resource(VehicleUse::default());
        let done = world.run_system_once(vehicle_use::take_keys);
        done.map_err(|why| why.to_string())?;
        *turn = (world.run_system_once_with(read, look)).map_err(|why| why.to_string())?;
        look.turn(*turn, 0.0);
    }
    let [first, second] = turns;
    let front = (world.resource::<VehicleUse>().front).ok_or("nobody sat down")?;
    let old = vehicle_use::turn_to(&snapshot, Seat(0), front).ok_or("there is no view")?;
    check(
        (first.x - old.x - ASIDE_DEG).abs() < 0.5 && second.length() < 0.1,
        format!(
            "the front is {:.1} degrees to the right in the snapshot, and the player looked {ASIDE_DEG} degrees further to the left. The view turns by {:.1} degrees, and then by {:.1}",
            old.x, first.x, second.x
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "somebody who sits down looks to the front, also when the game sees it twice",
            turns_once(),
        ),
        (
            "in KOTOR's combat mode a run's `ui look to` counts from the camera",
            looks_to(),
        ),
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
        (
            "in KOTOR's combat mode the press of E that got the player into a seat does not get them out",
            stays(),
        ),
        (
            "in KOTOR's combat mode Space ends a pause in the seat of a vehicle and starts none",
            resumes(),
        ),
        (
            "in KOTOR's combat mode RB ends a pause in the pilot's seat and orders nothing else",
            resumes_with_the_pad(),
        ),
    ]
}
