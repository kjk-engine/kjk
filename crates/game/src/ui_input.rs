//! Keys, the mouse and gamepads turned into the screens' moves
//! (`ui::input`): arrows and Tab move, Enter activates, Escape goes back,
//! Page Up and Down scroll, typed text goes to edit boxes; a gamepad's
//! d-pad or left stick moves (repeating while held), A activates, B goes
//! back (on a screen: in play it is the pad's crouch), Menu opens the menu
//! in play and presses a screen's OK or Done (not with LB held: the quick
//! save), X does a double click, Y the screen's second button (Default) or,
//! on the in-game pages, the next party member, the shoulders switch the menu bar's tabs, the triggers a page's own, the
//! right stick scrolls.

use bevy::input::ButtonState;
use bevy::input::gamepad::GamepadButton;
use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use ui::input::{Key, UiInput};

use crate::input_devices::{Echoes, Reading, Source};

/// A stick past this counts as a press.
const STICK: f32 = 0.5;
/// The right stick's sideways push inside this is no push: a stick at rest
/// seldom sits at its exact middle. The triggers' pull inside it is none
/// either.
const TURN_DEAD: f32 = 0.2;
/// A held direction, on the D-pad or the left stick, repeats after this
/// long, then this often (seconds).
const FIRST_REPEAT: f32 = 0.35;
const REPEAT: f32 = 0.12;
/// A stick let go springs past the middle, and a flick the opposite way
/// within this long (seconds) after a held direction is let go is that
/// bounce, not a flick.
const BOUNCE: f32 = 0.15;

/// A held stick's direction and when it fires next.
#[derive(Default)]
pub(crate) struct Repeat {
    key: Option<Key>,
    next: f32,
}

impl Repeat {
    /// `key` while held: once at once, then again after a pause, then
    /// steadily.
    fn hold(&mut self, key: Option<Key>, dt: f32, out: &mut Vec<Key>) {
        match key {
            Some(key) if self.key == Some(key) => {
                self.next -= dt;
                if self.next <= 0.0 {
                    out.push(key);
                    self.next = REPEAT;
                }
            }
            Some(key) => {
                out.push(key);
                *self = Repeat {
                    key: Some(key),
                    next: FIRST_REPEAT,
                };
            }
            None => *self = Repeat::default(),
        }
    }
}

/// The buttons a screen times a hold of, by their names in the settings: Y (the
/// controller menu's Discard changes) and A (Replace, `question`).
const HOLDABLE: [(GamepadButton, &str); 2] = [
    (GamepadButton::North, "North"),
    (GamepadButton::South, "South"),
];

/// Both sticks' repeats, and the moves of the last moment, for telling a
/// press from its echo (`input_devices::Echoes`).
#[derive(Default)]
pub(crate) struct Held {
    moves: Repeat,
    scroll: Repeat,
    /// The direction last let go, and the seconds since.
    let_go: Option<(Key, f32)>,
    /// Each bindable pad button held down, and the seconds since it went
    /// down, so that a hold of the hold time (`PadMap::hold_ms`) is sent
    /// once (`HELD_RAW`).
    pad_down: std::collections::HashMap<(Entity, GamepadButton), f32>,
    /// Whether each of `HOLDABLE` was down on a pad, the window focused, at the
    /// last frame.
    holdable: [bool; HOLDABLE.len()],
    echoes: Echoes<Key>,
}

/// The direction opposite `key`'s, for a move of the focus.
fn opposite(key: Key) -> Option<Key> {
    Some(match key {
        Key::Up => Key::Down,
        Key::Down => Key::Up,
        Key::Left => Key::Right,
        Key::Right => Key::Left,
        _ => return None,
    })
}

fn key_of(code: KeyCode, shift: bool) -> Option<Key> {
    Some(match code {
        KeyCode::ArrowUp => Key::Up,
        KeyCode::ArrowDown => Key::Down,
        KeyCode::ArrowLeft => Key::Left,
        KeyCode::ArrowRight => Key::Right,
        KeyCode::Tab if shift => Key::Up,
        KeyCode::Tab => Key::Down,
        KeyCode::Enter | KeyCode::NumpadEnter => Key::Activate,
        KeyCode::Escape => Key::Back,
        KeyCode::PageUp => Key::ScrollUp,
        KeyCode::PageDown => Key::ScrollDown,
        KeyCode::Backspace => Key::Backspace,
        _ => return None,
    })
}

/// The D-pad's directions and the moves they make on a screen.
const DPAD: [(GamepadButton, Key); 4] = [
    (GamepadButton::DPadUp, Key::Up),
    (GamepadButton::DPadDown, Key::Down),
    (GamepadButton::DPadLeft, Key::Left),
    (GamepadButton::DPadRight, Key::Right),
];

fn stick_key(stick: Vec2) -> Option<Key> {
    if stick.length() < STICK {
        return None;
    }
    Some(if stick.x.abs() > stick.y.abs() {
        if stick.x > 0.0 { Key::Right } else { Key::Left }
    } else if stick.y > 0.0 {
        Key::Up
    } else {
        Key::Down
    })
}

/// This frame's input for the screens. A move one device makes is kept out
/// when another device made the same move a moment before
/// (`input_devices::Echoes`). The keyboard and the mouse move nothing while
/// the game does not read them (`Reading`, "Controller only"), but text
/// typed into a text box still arrives, because Steam's on-screen keyboard
/// types as a keyboard does.
#[allow(clippy::too_many_arguments)]
pub(crate) fn gather(
    keys: Option<&ButtonInput<KeyCode>>,
    mouse: Option<&ButtonInput<MouseButton>>,
    typed: &mut MessageReader<KeyboardInput>,
    wheel: &mut MessageReader<MouseWheel>,
    pads: Option<(&crate::pad::Pads, bool)>,
    pad_map: Option<&crate::pad::PadMap>,
    window: Option<&Window>,
    window_size: Vec2,
    dt: f32,
    held: &mut Held,
    last_pointer: &mut Option<Vec2>,
    reading: Reading,
) -> UiInput {
    let shift =
        keys.is_some_and(|keys| keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    // Alt+Enter is the window's (`display`), not the screens'.
    let alt = keys.is_some_and(|keys| keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]));
    // Ctrl with a click picks a save, and Ctrl+A picks every save
    // (`ui::screens::save_groups`).
    let ctrl =
        keys.is_some_and(|keys| keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]));
    let mut input = UiInput {
        window: (window_size.x, window_size.y),
        dt,
        ctrl,
        ..UiInput::default()
    };
    held.echoes.tick(dt);
    // This frame's moves, each with the device that made it, in the order
    // they are sent.
    let mut moves: Vec<(Key, Source)> = Vec::new();
    for event in typed.read() {
        if !reading.keys {
            // Text and Backspace still reach a text box.
            if event.state == ButtonState::Pressed {
                if event.key_code == KeyCode::Backspace {
                    moves.push((Key::Backspace, Source::Keys));
                } else if let Some(text) = &event.text {
                    input
                        .text
                        .extend(text.chars().filter(|character| !character.is_control()));
                }
            }
            continue;
        }
        if event.state != ButtonState::Pressed {
            // A key let go, for binding a modifier key alone (`KeyEntry`).
            input.raw.push(format!(
                "{}{:?}",
                ui::screens::key_mapping::RELEASED_RAW,
                event.key_code
            ));
            continue;
        }
        if !event.repeat {
            input.raw.push(format!("{:?}", event.key_code));
        }
        if alt && matches!(event.key_code, KeyCode::Enter | KeyCode::NumpadEnter) {
            continue;
        }
        if ctrl && event.key_code == KeyCode::KeyA {
            if !event.repeat {
                moves.push((Key::SelectAll, Source::Keys));
            }
            continue;
        }
        // A held Escape goes back once. The operating system repeats it,
        // and each repeat would close another screen, or open kjk's menu
        // again, or ask the game for its own menu again.
        if event.repeat && event.key_code == KeyCode::Escape {
            continue;
        }
        if let Some(key) = key_of(event.key_code, shift) {
            moves.push((key, Source::Keys));
            continue;
        }
        if let Some(text) = &event.text {
            input
                .text
                .extend(text.chars().filter(|character| !character.is_control()));
        }
    }
    for event in wheel.read() {
        input.wheel += match event.unit {
            MouseScrollUnit::Line => event.y,
            MouseScrollUnit::Pixel => event.y / 40.0,
        };
    }
    let pointer = window
        .and_then(Window::cursor_position)
        .filter(|_| reading.keys);
    input.moved = pointer.is_some() && pointer != *last_pointer;
    *last_pointer = pointer;
    input.pointer = pointer.map(|at| [at.x, at.y]);
    input.click = mouse.is_some_and(|mouse| mouse.just_pressed(MouseButton::Left));
    input.held = mouse.is_some_and(|mouse| mouse.pressed(MouseButton::Left));
    // Each mouse button pressed by its name, for binding it (`key_mapping`;
    // a left click on a control stays the control's, `Stack`).
    input.raw.extend(
        mouse
            .into_iter()
            .flat_map(|mouse| mouse.get_just_pressed())
            .map(|button| crate::settings::Input::Mouse(*button).name()),
    );

    let (mut stick, mut scroll) = (Vec2::ZERO, 0.0f32);
    let (gamepads, open) = match pads {
        Some((gamepads, open)) => (Some(gamepads), open),
        None => (None, false),
    };
    let pad_map = pad_map.unwrap_or_else(|| crate::pad::PadMap::defaults());
    // A held D-pad direction moves the focus as the held left stick does,
    // and wins over the stick while both are held. Each is kept with the
    // pad whose D-pad is pressed.
    let mut dpad: Option<(Key, Entity)> = None;
    let (mut stick_pad, mut flick_pad, mut scroll_pad) = (None, None, None);
    // A slow frame can hold a whole press of the D-pad or a flick of the
    // stick, pressed and let go before the frame reads them. Each still
    // moves the focus once. A D-pad direction let go and pressed again
    // within one frame moves it again.
    let (mut tapped, mut pressed_again, mut flick) = (Vec::new(), false, Vec2::ZERO);
    for (entity, gamepad, sticks) in gamepads.into_iter().flatten() {
        let source = Source::Pad(entity);
        let start_chord = pad_map.is_start_chord_held(gamepad);
        let view_chord = pad_map.is_chord_held(gamepad, GamepadButton::Select);
        dpad = dpad.or_else(|| {
            (DPAD.iter())
                .find(|(button, _)| gamepad.pressed(*button))
                .map(|(_, key)| (*key, entity))
        });
        for (button, key) in DPAD {
            if gamepad.just_pressed(button) && gamepad.just_released(button) {
                if gamepad.pressed(button) {
                    pressed_again = true;
                } else {
                    tapped.push((key, source));
                }
            }
        }
        if flick.length() < sticks.left_reach.length() {
            flick = sticks.left_reach;
            flick_pad = Some(entity);
        }
        for (button, key) in [
            (GamepadButton::South, Key::Activate),
            (GamepadButton::East, Key::Back),
            (GamepadButton::West, Key::Primary),
            (GamepadButton::North, Key::Second),
            // View (Back, Select, Share) is a screen's own: a save's rename.
            (GamepadButton::Select, Key::Third),
            // Menu opens the menu in play, and accepts a screen open.
            (
                GamepadButton::Start,
                if open { Key::Accept } else { Key::Back },
            ),
            (GamepadButton::LeftTrigger, Key::PrevTab),
            (GamepadButton::RightTrigger, Key::NextTab),
            (GamepadButton::LeftTrigger2, Key::PrevPage),
            (GamepadButton::RightTrigger2, Key::NextPage),
        ] {
            // In play B crouches, and View is play's own. A Start chord
            // (LB+Menu for Quick save, or LT+Menu with LT as the modifier)
            // never sends Menu, whether or not a menu is open. View with
            // the chord modifier (LB+View for Ready, which answers a join
            // request, `settings::SHARES`) never sends View.
            let play = !open && matches!(button, GamepadButton::East | GamepadButton::Select)
                || start_chord && button == GamepadButton::Start
                || view_chord && button == GamepadButton::Select;
            if gamepad.just_pressed(button) && !play {
                moves.push((key, source));
            }
        }
        // Each bindable button pressed and released by its raw name
        // (`Pad:LeftTrigger2`, `Released:Pad:LeftTrigger2`), so `KeyEntry` can
        // form a chord with any held modifier button or bind a button alone on
        // release. Unmapped `GamepadButton::Other(code)` inputs (emitted by
        // Bevy 0.20 on light PS4/PS5 trigger pulls and extra buttons) are
        // skipped so they do not hijack or cancel rebinding.
        use ui::screens::key_mapping::{PAD_RAW, RELEASED_RAW};
        let named = |button: GamepadButton| format!("{PAD_RAW}{}", crate::pad::button_name(button));
        input.raw.extend(
            gamepad
                .digital()
                .get_just_pressed()
                .filter(|button| crate::pad::is_bindable(**button))
                .map(|button| named(*button)),
        );
        input.raw.extend(
            gamepad
                .digital()
                .get_just_released()
                .filter(|button| crate::pad::is_bindable(**button))
                .map(|button| format!("{RELEASED_RAW}{}", named(*button))),
        );
        // A button held for the hold time (`PadMap::hold_ms`) is sent once
        // more, as held
        // (`Held:Pad:RightTrigger`), so that `KeyEntry` can bind its hold.
        for button in gamepad.digital().get_just_released() {
            held.pad_down.remove(&(entity, *button));
        }
        for button in gamepad
            .digital()
            .get_pressed()
            .filter(|button| crate::pad::is_bindable(**button))
        {
            let since = held.pad_down.entry((entity, *button)).or_insert(0.0);
            if gamepad.just_pressed(*button) {
                *since = 0.0;
            }
            let before = *since;
            if !gamepad.just_pressed(*button) {
                *since += dt;
            }
            let hold = pad_map.hold_ms() / 1000.0;
            if before < hold && *since >= hold {
                input.raw.push(format!(
                    "{}{}",
                    ui::screens::key_mapping::HELD_RAW,
                    named(*button)
                ));
            }
        }
        let (left, right) = (sticks.left, sticks.right);
        if stick.length() < left.length() {
            stick = left;
            stick_pad = Some(entity);
        }
        if scroll.abs() < right.y.abs() {
            scroll = right.y;
            scroll_pad = Some(entity);
        }
        if input.turn.abs() < right.x.abs() && right.x.abs() > TURN_DEAD {
            input.turn = right.x.clamp(-1.0, 1.0);
        }
        // The triggers turn as the right stick does, as far as each is
        // pulled: the right one to the right, the left one to the left.
        let pulled = |button: GamepadButton| {
            (gamepad.get(button))
                .unwrap_or(if gamepad.pressed(button) { 1.0 } else { 0.0 })
                .clamp(0.0, 1.0)
        };
        let triggers = pulled(GamepadButton::RightTrigger2) - pulled(GamepadButton::LeftTrigger2);
        if input.turn.abs() < triggers.abs() && triggers.abs() > TURN_DEAD {
            input.turn = triggers;
        }
    }
    // Y or A held down ends without a press let go where its pad is unplugged
    // or the window loses the focus: the screens are told it was let go,
    // so that a hold of it (the controller menu's Discard changes, its
    // rumble with it; Replace's) stops at once.
    let focused = window.is_none_or(|window| window.focused);
    for ((button, name), was) in HOLDABLE.iter().zip(&mut held.holdable) {
        let press = format!("{}{name}", ui::screens::key_mapping::PAD_RAW);
        let let_go = format!("{}{press}", ui::screens::key_mapping::RELEASED_RAW);
        let down = focused
            && (gamepads.into_iter().flatten()).any(|(_, gamepad, _)| gamepad.pressed(*button));
        if *was && !down && !input.raw.contains(&let_go) {
            input.raw.push(let_go);
        }
        if !focused {
            input.raw.retain(|raw| *raw != press);
        }
        *was = down;
    }
    let (moving, mover) = match dpad {
        Some((key, pad)) => (Some(key), Some(pad)),
        None => (stick_key(stick), stick_pad),
    };
    if pressed_again {
        held.moves = Repeat::default();
    }
    held.let_go = match (held.moves.key, moving) {
        (Some(key), None) => Some((key, 0.0)),
        _ => (held.let_go)
            .map(|(key, since)| (key, since + dt))
            .filter(|(_, since)| *since < BOUNCE),
    };
    let bounce = held.let_go.and_then(|(key, _)| opposite(key));
    // The pad a merged move came from (a held direction, a flick, a
    // scroll), for its echo.
    let from = |pad: Option<Entity>| pad.map_or(Source::Keys, Source::Pad);
    if held.moves.key.is_none() && moving.is_none() && tapped.is_empty() {
        let flicked = stick_key(flick).filter(|key| Some(*key) != bounce);
        moves.extend(flicked.map(|key| (key, from(flick_pad))));
    }
    moves.extend(tapped);
    let mut repeated = Vec::new();
    held.moves.hold(moving, dt, &mut repeated);
    moves.extend(repeated.into_iter().map(|key| (key, from(mover))));
    let scrolling = (scroll.abs() > STICK).then_some(if scroll > 0.0 {
        Key::ScrollUp
    } else {
        Key::ScrollDown
    });
    let mut scrolled = Vec::new();
    held.scroll.hold(scrolling, dt, &mut scrolled);
    moves.extend(scrolled.into_iter().map(|key| (key, from(scroll_pad))));
    input.keys.extend(
        moves
            .into_iter()
            .filter(|(key, source)| held.echoes.fresh(*key, *source))
            .map(|(key, _)| key),
    );
    input
}
