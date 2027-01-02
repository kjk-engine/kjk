//! Probes of `input_devices`: one press heard from a keyboard and a pad, or
//! from two pads, and the Input Device setting. Each runs Bevy's own input
//! with the devices' messages a player's press makes, the screens' moves
//! (`ui_input::gather`) and play's actions (`pad::sample`).

use std::time::Duration;

use bevy::input::ButtonState;
use bevy::input::gamepad::{
    GamepadConnection, GamepadConnectionEvent, RawGamepadButtonChangedEvent, RawGamepadEvent,
};
use bevy::input::keyboard::{Key as Logical, KeyboardInput};
use bevy::input::mouse::MouseWheel;
use bevy::prelude::*;
use ui::input::Key;

use super::{InputDevices, Reading, lock};
use crate::pad::{Actions, Device, ModActions, PadPresses, Settled, SticksPlugin};
use crate::settings::Action;

/// Each frame's length (seconds): 60 frames a second.
const FRAME: f32 = 1.0 / 60.0;

/// What the screens and play heard, frame after frame.
#[derive(Resource, Default)]
struct Heard {
    keys: Vec<Key>,
    text: String,
    jumps: u32,
    device: Device,
}

impl Heard {
    fn count(&self, key: Key) -> usize {
        self.keys.iter().filter(|heard| **heard == key).count()
    }
}

/// A key on the keyboard: its code and the character it names.
#[derive(Clone, Copy)]
enum Typed {
    Enter,
    Space,
    Down,
    Letter(char),
}

impl Typed {
    fn message(self, state: ButtonState) -> KeyboardInput {
        let (key_code, logical_key, text) = match self {
            Typed::Enter => (KeyCode::Enter, Logical::Enter, None),
            Typed::Space => (KeyCode::Space, Logical::Space, Some(" ".into())),
            Typed::Down => (KeyCode::ArrowDown, Logical::ArrowDown, None),
            Typed::Letter(letter) => (
                KeyCode::KeyA,
                Logical::Character(letter.to_string().into()),
                Some(letter.to_string().into()),
            ),
        };
        KeyboardInput {
            key_code,
            logical_key,
            state,
            text: text.filter(|_| state == ButtonState::Pressed),
            repeat: false,
            window: Entity::PLACEHOLDER,
        }
    }
}

/// Bevy's input, the devices the setting reads (`lock`), play's actions and
/// the screens' moves, as the game runs them.
struct Bench(App);

impl Bench {
    fn new(devices: InputDevices) -> Bench {
        let mut app = App::new();
        app.add_plugins((bevy::input::InputPlugin, SticksPlugin))
            .insert_resource(crate::scene::Headless(false))
            .insert_resource(devices)
            .init_resource::<Reading>()
            .init_resource::<Actions>()
            .init_resource::<ModActions>()
            .init_resource::<PadPresses>()
            .init_resource::<Time>()
            .init_resource::<Heard>()
            .add_systems(
                PreUpdate,
                (
                    lock.after(bevy::input::InputSystems).before(Settled),
                    crate::pad::sample.after(Settled).after(lock),
                ),
            )
            .add_systems(Update, read);
        Bench(app)
    }

    /// A pad plugged in.
    fn pad(&mut self) -> Entity {
        let pad = self.0.world_mut().spawn_empty().id();
        self.0
            .world_mut()
            .write_message(GamepadConnectionEvent::new(
                pad,
                GamepadConnection::Connected {
                    name: "probe".into(),
                    vendor_id: None,
                    product_id: None,
                },
            ));
        self.frame(&[], &[]);
        pad
    }

    /// One frame in which `keys` go down or up on the keyboard and
    /// `buttons` go down or up on their pads.
    fn frame(&mut self, keys: &[(Typed, bool)], buttons: &[(Entity, GamepadButton, bool)]) {
        let world = self.0.world_mut();
        for (key, down) in keys {
            let state = if *down {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            };
            world.write_message(key.message(state));
        }
        for (pad, button, down) in buttons {
            world.write_message(RawGamepadEvent::Button(RawGamepadButtonChangedEvent::new(
                *pad,
                *button,
                if *down { 1.0 } else { 0.0 },
            )));
        }
        world
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(FRAME));
        self.0.update();
    }

    /// `count` frames with nothing pressed or let go.
    fn idle(&mut self, count: usize) {
        for _ in 0..count {
            self.frame(&[], &[]);
        }
    }

    fn heard(&mut self) -> Heard {
        std::mem::take(&mut *self.0.world_mut().resource_mut::<Heard>())
    }
}

/// The screens' moves and text, and whether play's Jump was pressed, each
/// frame.
fn read(
    mut typed: MessageReader<KeyboardInput>,
    mut wheel: MessageReader<MouseWheel>,
    pads: crate::pad::Pads,
    reading: Res<Reading>,
    actions: Res<Actions>,
    mut held: Local<crate::ui_input::Held>,
    mut heard: ResMut<Heard>,
) {
    let input = crate::ui_input::gather(
        None,
        None,
        &mut typed,
        &mut wheel,
        Some((&pads, true)),
        None,
        None,
        Vec2::ZERO,
        FRAME,
        &mut held,
        &mut None,
        *reading,
    );
    heard.keys.extend(input.keys);
    heard.text.push_str(&input.text);
    heard.jumps += u32::from(actions.pressed(Action::Jump));
    heard.device = actions.device;
}

/// One press that reaches the game from Steam's keyboard key and its
/// gamepad button in one frame: the menu moves once and play jumps once.
/// Each press is let go, and the presses are 10 frames apart.
fn same_frame() -> Result<String, String> {
    let mut bench = Bench::new(InputDevices::Automatic);
    let pad = bench.pad();
    let mut both = |typed: Typed, button: GamepadButton| {
        bench.frame(&[(typed, true)], &[(pad, button, true)]);
        let heard = bench.heard();
        bench.frame(&[(typed, false)], &[(pad, button, false)]);
        bench.idle(10);
        bench.heard();
        heard
    };
    let enter = both(Typed::Enter, GamepadButton::South);
    let down = both(Typed::Down, GamepadButton::DPadDown);
    let space = both(Typed::Space, GamepadButton::South);
    let detail = format!(
        "Enter with A: Activate x{}; Down arrow with D-pad Down: Down x{}; \
         Space with A: Jump x{}",
        enter.count(Key::Activate),
        down.count(Key::Down),
        space.jumps
    );
    sim::probe::check(
        enter.count(Key::Activate) == 1 && down.count(Key::Down) == 1 && space.jumps == 1,
        detail,
    )
}

/// The keyboard key arriving one frame after the gamepad button, and the
/// other way round: still one press each.
fn next_frame() -> Result<String, String> {
    let mut bench = Bench::new(InputDevices::Automatic);
    let pad = bench.pad();
    bench.frame(&[], &[(pad, GamepadButton::South, true)]);
    bench.frame(&[(Typed::Enter, true)], &[]);
    let menu = bench.heard();
    bench.frame(
        &[(Typed::Enter, false)],
        &[(pad, GamepadButton::South, false)],
    );
    bench.idle(10);
    bench.heard();
    bench.frame(&[(Typed::Space, true)], &[]);
    bench.frame(&[], &[(pad, GamepadButton::South, true)]);
    let play = bench.heard();
    let detail = format!(
        "A then Enter a frame later: Activate x{}; Space then A a frame later: Jump x{}",
        menu.count(Key::Activate),
        play.jumps
    );
    sim::probe::check(menu.count(Key::Activate) == 1 && play.jumps == 1, detail)
}

/// One controller that Windows shows as two pads: both press A in the same
/// frame, and the menu takes one Activate.
fn two_pads() -> Result<String, String> {
    let mut bench = Bench::new(InputDevices::Automatic);
    let (first, second) = (bench.pad(), bench.pad());
    bench.frame(
        &[],
        &[
            (first, GamepadButton::DPadDown, true),
            (second, GamepadButton::DPadDown, true),
        ],
    );
    bench.frame(
        &[],
        &[
            (first, GamepadButton::DPadDown, false),
            (second, GamepadButton::DPadDown, false),
        ],
    );
    bench.frame(
        &[],
        &[
            (first, GamepadButton::South, true),
            (second, GamepadButton::South, true),
        ],
    );
    let heard = bench.heard();
    let detail = format!(
        "both pads' D-pad Down: Down x{}; both pads' A: Activate x{}",
        heard.count(Key::Down),
        heard.count(Key::Activate)
    );
    sim::probe::check(
        heard.count(Key::Down) == 1 && heard.count(Key::Activate) == 1,
        detail,
    )
}

/// Jump tapped on a button that has a hold too, for 133 ms, acts as it is let
/// go. The same press heard from the keyboard as the button went down, a frame
/// after, or from a second pad, still jumps once, held for no frame more. A tap
/// with no key jumps once, and so does one 20 frames after a key.
fn late_tap() -> Result<String, String> {
    use GamepadButton::DPadDown;
    let run = |second: bool, key: Option<usize>| {
        let mut bench = Bench::new(InputDevices::Automatic);
        let down = crate::pad::Chord::named("DPadDown");
        bench.0.insert_resource(crate::pad::PadMap::with([
            (Action::Jump, down),
            (Action::SwitchWeapons, None),
        ]));
        let pad = bench.pad();
        let other = second.then(|| bench.pad());
        let both = |down: bool| -> Vec<(Entity, GamepadButton, bool)> {
            (std::iter::once(pad).chain(other))
                .map(|pad| (pad, DPadDown, down))
                .collect()
        };
        bench.heard();
        for frame in 0..8 {
            let keys: &[(Typed, bool)] = if key == Some(frame) {
                &[(Typed::Space, true)]
            } else {
                &[]
            };
            let buttons = if frame == 0 { both(true) } else { Vec::new() };
            bench.frame(keys, &buttons);
        }
        bench.frame(&[(Typed::Space, false)], &both(false));
        let held = (bench.0.world().resource::<Actions>()).held(Action::Jump);
        bench.idle(10);
        (bench.heard().jumps, held)
    };
    let pad = run(false, None);
    let keys = [run(false, Some(0)), run(false, Some(1))];
    let pads = run(true, None);
    let mut bench = Bench::new(InputDevices::Automatic);
    let apart = bench.pad();
    bench.0.insert_resource(crate::pad::PadMap::with([
        (Action::Jump, crate::pad::Chord::named("DPadDown")),
        (Action::SwitchWeapons, None),
    ]));
    bench.frame(&[(Typed::Space, true)], &[]);
    bench.frame(&[(Typed::Space, false)], &[]);
    bench.idle(20);
    bench.frame(&[], &[(apart, DPadDown, true)]);
    bench.idle(7);
    bench.frame(&[], &[(apart, DPadDown, false)]);
    let later = bench.heard().jumps;
    sim::probe::check(
        pad == (1, true) && keys == [(1, false); 2] && pads == (1, true) && later == 2,
        format!(
            "(jumps, held as it is let go) the pad alone {pad:?}, with the key too {keys:?}, on two pads {pads:?}; a key, then a tap 20 frames later: {later} jumps"
        ),
    )
}

/// A fast double tap on one device counts twice, and a press of another
/// device after the echo window counts too.
fn real_presses() -> Result<String, String> {
    let mut bench = Bench::new(InputDevices::Automatic);
    let pad = bench.pad();
    for down in [true, false, true, false] {
        bench.frame(&[], &[(pad, GamepadButton::South, down)]);
    }
    let tapped = bench.heard();
    bench.idle(10);
    bench.frame(&[(Typed::Enter, true)], &[]);
    let later = bench.heard();
    let detail = format!(
        "A tapped twice in 4 frames: Activate x{}, Jump x{}; Enter 11 frames later: Activate x{}",
        tapped.count(Key::Activate),
        tapped.jumps,
        later.count(Key::Activate)
    );
    sim::probe::check(
        tapped.count(Key::Activate) == 2 && tapped.jumps == 2 && later.count(Key::Activate) == 1,
        detail,
    )
}

/// "Controller only": the keyboard moves nothing while a pad is connected,
/// the prompts are the pad's, and typed text still arrives. With no pad,
/// the keyboard works.
fn controller_only() -> Result<String, String> {
    let mut alone = Bench::new(InputDevices::Controller);
    alone.frame(&[(Typed::Enter, true), (Typed::Space, true)], &[]);
    let unplugged = alone.heard();
    let mut bench = Bench::new(InputDevices::Controller);
    let pad = bench.pad();
    bench.frame(&[(Typed::Enter, true), (Typed::Space, true)], &[]);
    bench.frame(&[(Typed::Letter('k'), true)], &[]);
    let keys = bench.heard();
    bench.idle(10);
    bench.frame(&[], &[(pad, GamepadButton::South, true)]);
    let pads = bench.heard();
    let detail = format!(
        "no pad: Enter Activate x{}, Space Jump x{}; a pad plugged: Enter Activate x{}, \
         Space Jump x{}, typed {:?}, prompts {:?}; its A: Activate x{}, Jump x{}",
        unplugged.count(Key::Activate),
        unplugged.jumps,
        keys.count(Key::Activate),
        keys.jumps,
        keys.text,
        keys.device,
        pads.count(Key::Activate),
        pads.jumps
    );
    sim::probe::check(
        unplugged.count(Key::Activate) == 1
            && unplugged.jumps == 1
            && keys.count(Key::Activate) == 0
            && keys.jumps == 0
            && keys.text == " k"
            && matches!(keys.device, Device::Pad(_))
            && pads.count(Key::Activate) == 1
            && pads.jumps == 1,
        detail,
    )
}

/// "Keyboard and mouse only": a pad moves nothing, and the keyboard does.
fn keys_only() -> Result<String, String> {
    let mut bench = Bench::new(InputDevices::KeysAndMouse);
    let pad = bench.pad();
    bench.frame(
        &[],
        &[
            (pad, GamepadButton::South, true),
            (pad, GamepadButton::DPadDown, true),
        ],
    );
    let pads = bench.heard();
    bench.idle(10);
    bench.frame(&[(Typed::Enter, true), (Typed::Space, true)], &[]);
    let keys = bench.heard();
    let detail = format!(
        "its A and D-pad Down: Activate x{}, Down x{}, Jump x{}, prompts {:?}; \
         Enter and Space: Activate x{}, Jump x{}",
        pads.count(Key::Activate),
        pads.count(Key::Down),
        pads.jumps,
        pads.device,
        keys.count(Key::Activate),
        keys.jumps
    );
    sim::probe::check(
        pads.keys.is_empty()
            && pads.jumps == 0
            && pads.device == Device::Keys
            && keys.count(Key::Activate) == 1
            && keys.jumps == 1,
        detail,
    )
}

/// The setting's values, as the options page writes them.
fn named() -> Result<String, String> {
    let read: Vec<InputDevices> = ["auto", "pad", "keys", "", "other"]
        .into_iter()
        .map(InputDevices::named)
        .collect();
    sim::probe::check(
        read == [
            InputDevices::Automatic,
            InputDevices::Controller,
            InputDevices::KeysAndMouse,
            InputDevices::Automatic,
            InputDevices::Automatic,
        ],
        format!("{read:?}"),
    )
}

pub fn probes() -> sim::probe::Checks {
    vec![
        (
            "a press heard from the keyboard and a pad in one frame counts once",
            same_frame(),
        ),
        (
            "a press heard again from the other device a frame later counts once",
            next_frame(),
        ),
        ("one controller seen as two pads presses once", two_pads()),
        (
            "a tap that acts as it is let go, heard twice, counts once",
            late_tap(),
        ),
        (
            "real presses still count: a double tap, another device later",
            real_presses(),
        ),
        (
            "Controller only ignores the keyboard while a pad is connected",
            controller_only(),
        ),
        ("Keyboard and mouse only ignores every pad", keys_only()),
        ("the setting's values", named()),
    ]
}
