//! Checks of the joystick in the console, the settings and a seat.
//!
//! The devices are made of the messages that Bevy gets from real ones.

use bevy::input::gamepad::{
    GamepadConnection, GamepadConnectionEvent, RawGamepadAxisChangedEvent,
    RawGamepadButtonChangedEvent, RawGamepadEvent,
};
use bevy::prelude::*;
use sim::probe::{Checks, check};

use super::{Bound, Flight, GamepadAxis, GamepadButton, Joystick, Key, lever, press, read};
use crate::console_view::ConsoleLog;
use crate::pad::{Actions, Settled, Sticks, SticksPlugin};
use crate::settings::Settings;
use crate::vehicle_use::VehicleUse;

const STICK: &str = "T.16000M";

struct Desk(App);

impl Desk {
    fn new(settings: Settings) -> Self {
        let mut app = App::new();
        app.add_plugins((bevy::input::InputPlugin, SticksPlugin))
            .insert_resource(settings)
            .init_resource::<Joystick>()
            .init_resource::<ConsoleLog>()
            .init_resource::<Actions>()
            .init_resource::<VehicleUse>()
            .init_resource::<Time>()
            .add_systems(
                PreUpdate,
                (
                    read.after(bevy::input::InputSystems).before(Settled),
                    press.after(Settled),
                ),
            );
        Self(app)
    }

    fn plug(&mut self, name: &str) -> Entity {
        let device = self.0.world_mut().spawn_empty().id();
        let connection = GamepadConnection::Connected {
            name: name.into(),
            vendor_id: None,
            product_id: None,
        };
        let world = self.0.world_mut();
        world.write_message(GamepadConnectionEvent::new(device, connection));
        self.0.update();
        device
    }

    fn axis(&mut self, device: Entity, axis: GamepadAxis, value: f32) {
        let change = RawGamepadAxisChangedEvent::new(device, axis, value);
        (self.0.world_mut()).write_message(RawGamepadEvent::Axis(change));
        self.0.update();
    }

    fn button(&mut self, device: Entity, button: GamepadButton, down: bool) {
        let value = f32::from(u8::from(down));
        let change = RawGamepadButtonChangedEvent::new(device, button, value);
        (self.0.world_mut()).write_message(RawGamepadEvent::Button(change));
        self.0.update();
    }

    fn ask(&mut self, line: &str) {
        let words = line.split_whitespace().map(str::to_string).collect();
        self.0.world_mut().resource_mut::<Joystick>().ask(words);
        self.0.update();
    }

    fn setting(&self, word: &str) -> String {
        let settings = self.0.world().resource::<Settings>();
        let value = settings.value(&format!("joystick.{word}"));
        value.unwrap_or("nothing").to_string()
    }

    fn flight(&self) -> Flight {
        self.0.world().resource::<Joystick>().flight()
    }

    fn sit(&mut self) {
        self.0.insert_resource(VehicleUse::piloting());
        self.0.update();
    }

    /// Shows the axes of a stick with a lever, as a player would.
    fn show(&mut self, device: Entity) {
        for (word, axis, value) in [
            ("pitch", GamepadAxis::LeftStickY, -0.9),
            ("roll", GamepadAxis::LeftStickX, 0.9),
            ("yaw", GamepadAxis::Other(53), 0.9),
        ] {
            self.ask(word);
            self.axis(device, axis, value / 3.0);
            self.axis(device, axis, value);
            self.axis(device, axis, 0.0);
        }
        // The lever stands at its back end.
        self.axis(device, GamepadAxis::LeftZ, -1.0);
        self.ask("throttle");
        self.axis(device, GamepadAxis::LeftZ, 1.0);
        self.ask("fire");
        self.button(device, GamepadButton::Other(5), true);
        self.button(device, GamepadButton::Other(5), false);
    }
}

fn shown() -> Result<String, String> {
    let mut desk = Desk::new(Settings::defaults());
    desk.ask("pitch");
    let nobody = desk.0.world().resource::<ConsoleLog>().lines();
    let device = desk.plug(STICK);
    desk.show(device);
    let words = ["pitch", "roll", "yaw", "throttle", "fire"];
    let kept = words.map(|word| desk.setting(word));
    desk.ask("pitch reverse");
    desk.ask("fire off");
    let changed = [desk.setting("pitch"), desk.setting("fire")];
    let wanted = [
        "LeftStickY,reversed@T.16000M",
        "LeftStickX@T.16000M",
        "Axis53@T.16000M",
        "LeftZ@T.16000M",
        "Button5@T.16000M",
    ];
    check(
        kept == wanted
            && changed == ["LeftStickY@T.16000M", ""]
            && nobody == ["No joystick is connected."],
        format!("the settings are {kept:?}, and after the changes {changed:?}"),
    )
}

fn flies() -> Result<String, String> {
    let mut first = Desk::new(Settings::defaults());
    let device = first.plug(STICK);
    first.show(device);
    // Another start of the game with the same settings.
    let settings = first.0.world_mut().remove_resource::<Settings>();
    let mut desk = Desk::new(settings.ok_or("no settings")?);
    let device = desk.plug(STICK);
    desk.sit();
    let begin = desk.flight();
    desk.axis(device, GamepadAxis::LeftStickY, -1.0);
    desk.axis(device, GamepadAxis::LeftStickX, 1.0);
    desk.axis(device, GamepadAxis::Other(53), 1.0);
    // The place of a lever is not known until it moves.
    desk.axis(device, GamepadAxis::LeftZ, 0.4);
    desk.axis(device, GamepadAxis::LeftZ, 0.0);
    let flight = desk.flight();
    let sticks = |desk: &Desk| {
        let sticks = desk.0.world().get::<Sticks>(device);
        sticks.map_or(Vec2::NAN, |sticks| sticks.left)
    };
    let seen = sticks(&desk);
    desk.0.insert_resource(Actions::default());
    desk.button(device, GamepadButton::Other(5), true);
    let fires = desk.0.world().resource::<Actions>().held(Key::Attack);
    desk.0.insert_resource(VehicleUse::default());
    desk.0.insert_resource(Actions::default());
    desk.0.update();
    desk.axis(device, GamepadAxis::LeftStickX, 0.0);
    desk.axis(device, GamepadAxis::LeftStickX, 1.0);
    let on_foot = desk.0.world().resource::<Actions>().held(Key::Attack);
    let walks = sticks(&desk);
    let near = |a: f32, b: f32| (a - b).abs() < 0.02;
    let turn = flight.turn;
    check(
        begin == Flight::default()
            && near(turn[0], 1.0)
            && near(turn[1], -1.0)
            && near(turn[2], 1.0)
            && flight.throttle.is_some_and(|throttle| near(throttle, 0.5))
            && seen == Vec2::ZERO
            && fires
            && !on_foot
            && walks.x > 0.9,
        format!(
            "in a seat the pushed axes ask for {flight:?}, and the rest of the game sees {seen}. The trigger fires: {fires}. On foot the stick is {walks} and the trigger fires: {on_foot}"
        ),
    )
}

fn levers() -> Result<String, String> {
    let ends = [-1.0, -0.96, 0.0, 0.97, 1.0].map(|place| lever(place, false));
    let middle = [-1.0, -0.5, 0.01, 1.0].map(|place| lever(place, true));
    check(
        ends == [0.0, 0.0, 0.5, 1.0, 1.0] && middle == [-1.0, -0.5, 0.0, 1.0],
        format!("the lever gives {ends:?}, and with the stop in the middle {middle:?}"),
    )
}

fn two_sticks() -> Result<String, String> {
    let mut desk = Desk::new(Settings::defaults());
    let (first, second) = (desk.plug(STICK), desk.plug(STICK));
    desk.ask("roll");
    desk.axis(second, GamepadAxis::LeftStickX, 0.2);
    desk.axis(second, GamepadAxis::LeftStickX, 0.9);
    let own = desk.setting("roll");
    // The one that stays keeps its name.
    desk.0.world_mut().despawn(first);
    desk.0.update();
    desk.ask("yaw");
    desk.axis(second, GamepadAxis::LeftZ, 0.2);
    desk.axis(second, GamepadAxis::LeftZ, 0.9);
    let after = desk.setting("yaw");
    let read = Bound::read(&own).map(|bound| bound.text());
    check(
        own == "LeftStickX@T.16000M#2"
            && read.as_ref() == Some(&own)
            && after == "LeftZ@T.16000M#2",
        format!("the second stick has {own}, and {after} after the first one was pulled out"),
    )
}

/// The probe group `joystick`.
pub fn probes() -> Checks {
    vec![
        ("the player shows which axis does what", shown()),
        ("a bound stick steers only in a seat", flies()),
        ("a lever stands still at its end or in its middle", levers()),
        ("two equal sticks are told apart", two_sticks()),
    ]
}
