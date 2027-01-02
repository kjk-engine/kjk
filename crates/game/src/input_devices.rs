//! Which devices the game reads, and one press that reaches the game from
//! two devices.
//!
//! The Controller options page has an Input Device setting
//! (`ui::screens::options::INPUT_DEVICES`). "Automatic" reads the keyboard,
//! the mouse and every controller, as kjk always has. "Controller only"
//! ignores the keyboard and the mouse while at least one controller is
//! connected. With no controller connected, the keyboard and the mouse
//! still work, so a player whose controller is unplugged can still change
//! the setting back. "Keyboard and mouse only" ignores every controller.
//! `lock` applies the choice where Bevy's input enters the game, before
//! any of kjk's systems read it. Play, the screens, conversations, movies,
//! terminals and photo mode all follow it without a check of their own.
//! Text typed into a text box still arrives under "Controller only",
//! because Steam's on-screen keyboard types as a keyboard does
//! (`ui_input::gather`).
//!
//! Steam Input can make one press reach the game twice. A Steam layout can
//! send a keyboard key or a mouse click as well as a gamepad button for the
//! same physical button, and Windows can show one controller as two
//! gamepads. `Echoes` keeps the second copy out under "Automatic". When a
//! menu move or a game action has been pressed by one device, the same move
//! or action pressed by a different device within `ECHO_SECONDS`, or in the
//! next frame, is the same press arriving again, and is dropped. A player
//! cannot press one action on two devices that quickly on purpose. Presses
//! from one device are never dropped, so a fast double tap on one device
//! still counts twice. A controller's button that has a tap and a hold acts
//! only as it is let go or has been held. Such a press is compared with the
//! other device's by when its button went down (`Echoes::fresh_after`).

use bevy::input::gamepad::{
    GamepadAxisChangedEvent, GamepadButtonChangedEvent, GamepadButtonStateChangedEvent,
    GamepadInput,
};
use bevy::input::keyboard::Key as LogicalKey;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseButtonInput};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::window::CursorMoved;

/// The devices the player chose on the Controller options page.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputDevices {
    /// The keyboard, the mouse and every controller.
    #[default]
    Automatic,
    /// Only the controllers, while one is connected.
    Controller,
    /// Only the keyboard and the mouse.
    KeysAndMouse,
}

impl InputDevices {
    /// The choice a setting's value names (`ui::screens::options::INPUT_DEVICES`).
    /// A value it does not know is "Automatic".
    pub fn named(value: &str) -> InputDevices {
        match value {
            "pad" => InputDevices::Controller,
            "keys" => InputDevices::KeysAndMouse,
            _ => InputDevices::Automatic,
        }
    }
}

/// The devices the game reads this frame (`lock`).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// The keyboard and the mouse.
    pub keys: bool,
    /// The controllers.
    pub pads: bool,
}

impl Default for Reading {
    fn default() -> Reading {
        Reading::ALL
    }
}

impl Reading {
    pub const ALL: Reading = Reading {
        keys: true,
        pads: true,
    };

    /// What `devices` reads while `pads` controllers are connected.
    /// "Controller only" reads the keyboard and the mouse again when no
    /// controller is connected.
    pub fn of(devices: InputDevices, pads: usize) -> Reading {
        match devices {
            InputDevices::Automatic => Reading::ALL,
            InputDevices::Controller => Reading {
                keys: pads == 0,
                pads: true,
            },
            InputDevices::KeysAndMouse => Reading {
                keys: true,
                pads: false,
            },
        }
    }
}

/// How long after a press the same move or action pressed by a different
/// device counts as the same press (seconds). Steam sends its keyboard key
/// and its gamepad button for one press within a few milliseconds.
pub const ECHO_SECONDS: f32 = 0.1;

/// The most frames a press is remembered for its echo, so that a clock
/// that stands still (a frame of no time) cannot keep a press forever.
const ECHO_FRAMES: u64 = 60;

/// How many dropped echoes a run's log keeps, so a report shows that they
/// happened without filling the log.
const ECHOES_LOGGED: u32 = 8;

/// The device a press came from. The keyboard and the mouse are one device
/// here, because a keyboard-and-mouse layout of Steam Input sends both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Keys,
    Pad(Entity),
}

/// The last press of each thing pressed (a menu move, a game action), for
/// telling a press from its echo (`fresh`).
#[derive(Debug)]
pub struct Echoes<K> {
    /// Seconds since the first frame (`tick`).
    clock: f32,
    /// Frames since the first (`tick`).
    frame: u64,
    /// The last press of each: what it pressed, its device, and the second
    /// and frame it acted.
    recent: Vec<(K, Source, f32, u64)>,
    logged: u32,
}

impl<K> Default for Echoes<K> {
    fn default() -> Echoes<K> {
        Echoes {
            clock: 0.0,
            frame: 0,
            recent: Vec::new(),
            logged: 0,
        }
    }
}

impl<K: Copy + PartialEq + std::fmt::Debug> Echoes<K> {
    /// A new frame, `dt` seconds after the last.
    pub fn tick(&mut self, dt: f32) {
        self.clock += dt;
        self.frame += 1;
    }

    /// Whether this press of `what` from `source` is a new press. It is not
    /// when a different device pressed `what` within the echo window (the
    /// frame before, or `ECHO_SECONDS` and `ECHO_FRAMES`): that is the same
    /// press heard again, and it is dropped.
    pub fn fresh(&mut self, what: K, source: Source) -> bool {
        self.fresh_after(what, source, 0.0)
    }

    /// `fresh`, for a press that acts now and whose button went down `ago`
    /// seconds ago. It is also an echo when the different device's press acted
    /// within `ECHO_SECONDS` of the button going down.
    pub fn fresh_after(&mut self, what: K, source: Source, ago: f32) -> bool {
        let (clock, frame) = (self.clock, self.frame);
        let first = self
            .recent
            .iter()
            .find(|(seen, _, at, acted)| {
                let (since, frames) = (clock - at, frame - acted);
                *seen == what
                    && (frames <= 1
                        || (since < ECHO_SECONDS && frames <= ECHO_FRAMES)
                        || (ago > 0.0 && (since - ago).abs() < ECHO_SECONDS))
            })
            .map(|(_, from, ..)| *from);
        match first {
            Some(from) if from != source => {
                if self.logged < ECHOES_LOGGED {
                    self.logged += 1;
                    info!(
                        target: "pad",
                        ?what,
                        first = ?from,
                        again = ?source,
                        "one press heard from two devices, the second dropped"
                    );
                }
                false
            }
            _ => {
                self.recent.retain(|(seen, ..)| *seen != what);
                self.recent.push((what, source, self.clock, self.frame));
                true
            }
        }
    }
}

/// The messages Bevy makes from the controllers' axes and buttons.
type PadMessages<'w> = (
    Option<ResMut<'w, Messages<GamepadAxisChangedEvent>>>,
    Option<ResMut<'w, Messages<GamepadButtonChangedEvent>>>,
    Option<ResMut<'w, Messages<GamepadButtonStateChangedEvent>>>,
);

/// The keys held, by their code and by the character they name.
type KeyStates<'w> = (
    Option<ResMut<'w, ButtonInput<KeyCode>>>,
    Option<ResMut<'w, ButtonInput<LogicalKey>>>,
);

/// The mouse's motion, scroll and buttons, and the messages they were made
/// from (`reshade::drop_mouse`).
type MouseInput<'w> = (
    Option<ResMut<'w, AccumulatedMouseMotion>>,
    Option<ResMut<'w, AccumulatedMouseScroll>>,
    Option<ResMut<'w, ButtonInput<MouseButton>>>,
    Option<ResMut<'w, Messages<MouseMotion>>>,
    Option<ResMut<'w, Messages<MouseWheel>>>,
    Option<ResMut<'w, Messages<MouseButtonInput>>>,
    Option<ResMut<'w, Messages<CursorMoved>>>,
);

/// Removes this frame's input from the devices the game does not read
/// (`Reading`), before any of kjk's systems read it. A controller left out
/// reads as untouched: no button held, every axis at rest. The keyboard and
/// the mouse left out read as untouched as well. The messages the keyboard
/// sends (`KeyboardInput`) are kept, so text still reaches a text box, and
/// `ui_input::gather` drops their moves itself.
pub(crate) fn lock(
    devices: Option<Res<InputDevices>>,
    mut reading: ResMut<Reading>,
    mut pads: Query<&mut Gamepad>,
    mut pad_messages: PadMessages,
    mut keys: KeyStates,
    mouse: MouseInput,
) {
    let devices = devices
        .as_deref()
        .copied()
        .unwrap_or(InputDevices::Automatic);
    let now = Reading::of(devices, pads.iter().count());
    if *reading != now {
        info!(target: "pad", ?devices, keys = now.keys, pads = now.pads, "input devices read");
        *reading = now;
    }
    if !now.pads {
        for mut pad in &mut pads {
            pad.digital_mut().reset_all();
            let axes: Vec<GamepadInput> = pad.analog().all_axes().copied().collect();
            for axis in axes {
                pad.analog_mut().set(axis, 0.0);
            }
        }
        let (axes, buttons, states) = &mut pad_messages;
        if let Some(axes) = axes {
            axes.clear();
        }
        if let Some(buttons) = buttons {
            buttons.clear();
        }
        if let Some(states) = states {
            states.clear();
        }
    }
    if !now.keys {
        let (codes, logical) = &mut keys;
        if let Some(codes) = codes {
            codes.reset_all();
        }
        if let Some(logical) = logical {
            logical.reset_all();
        }
        let (motion, scroll, buttons, moved, wheel, pressed, cursor) = mouse;
        crate::reshade::drop_mouse(motion, scroll, buttons, moved, wheel, pressed, cursor);
    }
}

#[cfg(feature = "probes")]
#[path = "input_devices_probes.rs"]
mod probes;

#[cfg(feature = "probes")]
pub use probes::probes;
