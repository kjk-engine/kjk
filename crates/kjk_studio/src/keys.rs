//! The editor's keys. Each action the keys do (a tool, Frame, Delete, Play,
//! the camera's flight) has one or more keys or combinations of keys, such
//! as `W` or `Ctrl+D`. The defaults follow Unreal Engine 5's level editor
//! where it has the same action, and keep the editor's own keys beside
//! them where Unreal Engine 5 has none.
//!
//! The keys are kept in a file the user can edit, `studio/editor-keys.toml` in
//! kjk's own folder (`KJK_EDITOR_KEYS` names another file). The editor
//! writes the file with every action and its keys when there is none, and
//! reads it again when it changes. The Keys window (File, Keys...) and the
//! `edit keys` commands change it too. An action the file leaves out keeps
//! its default keys.

use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy::input::ButtonInput;
use bevy::input::keyboard::KeyCode;
use bevy_egui::egui;

/// Where the keys are kept while the editor runs, and what it acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Action {
    SelectTool,
    MoveTool,
    RotateTool,
    ScaleTool,
    Frame,
    Delete,
    Duplicate,
    DropToFloor,
    SelectAll,
    SelectNone,
    Undo,
    Redo,
    Save,
    Copy,
    CopyForAgent,
    PlacePicked,
    ShowCollision,
    ShowEcho,
    ShowNav,
    ShowLights,
    Viewer,
    Play,
    PlayHere,
    Walk,
    Audit,
    FlyForward,
    FlyBack,
    FlyLeft,
    FlyRight,
    FlyDown,
    FlyUp,
    FlyFaster,
    TalkNext,
    TalkBeside,
}

/// Where an action's keys work. Two actions may share a key only in
/// different places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// The level's view, while no text field has the keys.
    View,
    /// The level's view while the right mouse button is held: the camera
    /// flies.
    Flying,
    /// The conversation window, while a line's text is typed.
    Conversation,
}

/// One action: its name in the file, what it does, where it works, and
/// its default keys.
pub(crate) struct About {
    pub(crate) action: Action,
    pub(crate) name: &'static str,
    pub(crate) does: &'static str,
    pub(crate) place: Place,
    pub(crate) defaults: &'static [&'static str],
}

/// Every action, in the order the file and the Keys window list them.
/// Unreal Engine 5 gives W, E and R to its move, rotate and scale tools,
/// Q to selecting, F to framing the selection, End to dropping it to the
/// floor, Ctrl+D to duplicating, Alt+P to playing, Alt+C to showing the
/// collision and P to showing the navigation mesh. With the right mouse
/// button held, W, A, S and D fly, Q goes down and E goes up.
pub(crate) const ACTIONS: &[About] = &[
    About {
        action: Action::SelectTool,
        name: "select_tool",
        does: "Select tool",
        place: Place::View,
        defaults: &["Q"],
    },
    About {
        action: Action::MoveTool,
        name: "move_tool",
        does: "Move tool",
        place: Place::View,
        defaults: &["W"],
    },
    About {
        action: Action::RotateTool,
        name: "rotate_tool",
        does: "Rotate tool",
        place: Place::View,
        defaults: &["E"],
    },
    About {
        action: Action::ScaleTool,
        name: "scale_tool",
        does: "Scale tool",
        place: Place::View,
        defaults: &["R"],
    },
    About {
        action: Action::Frame,
        name: "frame",
        does: "Frame selection",
        place: Place::View,
        defaults: &["F"],
    },
    About {
        action: Action::Delete,
        name: "delete",
        does: "Delete selection",
        place: Place::View,
        defaults: &["Delete"],
    },
    About {
        action: Action::Duplicate,
        name: "duplicate",
        does: "Duplicate selection",
        place: Place::View,
        defaults: &["Ctrl+D"],
    },
    About {
        action: Action::DropToFloor,
        name: "drop_to_floor",
        does: "Drop selection to floor",
        place: Place::View,
        defaults: &["End"],
    },
    About {
        action: Action::SelectAll,
        name: "select_all",
        does: "Select all",
        place: Place::View,
        defaults: &["Ctrl+A"],
    },
    About {
        action: Action::SelectNone,
        name: "select_none",
        does: "Clear selection",
        place: Place::View,
        defaults: &["Escape"],
    },
    About {
        action: Action::Undo,
        name: "undo",
        does: "Undo",
        place: Place::View,
        defaults: &["Ctrl+Z"],
    },
    About {
        action: Action::Redo,
        name: "redo",
        does: "Redo",
        place: Place::View,
        defaults: &["Ctrl+Y"],
    },
    About {
        action: Action::Save,
        name: "save",
        does: "Save project",
        place: Place::View,
        defaults: &["Ctrl+S"],
    },
    About {
        action: Action::Copy,
        name: "copy",
        does: "Copy selection",
        place: Place::View,
        defaults: &["Ctrl+C"],
    },
    About {
        action: Action::CopyForAgent,
        name: "copy_for_agent",
        does: "Copy context for agent",
        place: Place::View,
        defaults: &["Ctrl+Shift+C"],
    },
    About {
        action: Action::PlacePicked,
        name: "place_picked",
        does: "Place selected asset",
        place: Place::View,
        defaults: &["Enter"],
    },
    About {
        action: Action::ShowCollision,
        name: "show_collision",
        does: "Toggle collision overlay",
        place: Place::View,
        defaults: &["Alt+C", "F2"],
    },
    About {
        action: Action::ShowEcho,
        name: "show_echo",
        does: "Toggle room echo overlay",
        place: Place::View,
        defaults: &["F8"],
    },
    About {
        action: Action::Viewer,
        name: "viewer",
        does: "Toggle viewer mode: only the view, with no panels",
        place: Place::View,
        // macOS takes F11 for showing the desktop, so a second key works
        // there too.
        defaults: &["F11", "Alt+V"],
    },
    About {
        action: Action::ShowNav,
        name: "show_nav",
        does: "Toggle navmesh overlay",
        place: Place::View,
        defaults: &["P", "F3"],
    },
    About {
        action: Action::ShowLights,
        name: "show_lights",
        does: "Toggle light markers",
        place: Place::View,
        defaults: &["F4"],
    },
    About {
        action: Action::Play,
        name: "play",
        does: "Save & play",
        place: Place::View,
        defaults: &["Alt+P", "F5"],
    },
    About {
        action: Action::PlayHere,
        name: "play_here",
        does: "Save & play here",
        place: Place::View,
        defaults: &["Shift+F5"],
    },
    About {
        action: Action::Walk,
        name: "walk",
        does: "Save & walk mode",
        place: Place::View,
        defaults: &["F7"],
    },
    About {
        action: Action::Audit,
        name: "audit",
        does: "Save & run audit",
        place: Place::View,
        defaults: &["F6"],
    },
    About {
        action: Action::FlyForward,
        name: "fly_forward",
        does: "Fly forward",
        place: Place::Flying,
        defaults: &["W"],
    },
    About {
        action: Action::FlyBack,
        name: "fly_back",
        does: "Fly back",
        place: Place::Flying,
        defaults: &["S"],
    },
    About {
        action: Action::FlyLeft,
        name: "fly_left",
        does: "Fly left",
        place: Place::Flying,
        defaults: &["A"],
    },
    About {
        action: Action::FlyRight,
        name: "fly_right",
        does: "Fly right",
        place: Place::Flying,
        defaults: &["D"],
    },
    About {
        action: Action::FlyDown,
        name: "fly_down",
        does: "Fly down",
        place: Place::Flying,
        defaults: &["Q"],
    },
    About {
        action: Action::FlyUp,
        name: "fly_up",
        does: "Fly up",
        place: Place::Flying,
        defaults: &["E"],
    },
    About {
        action: Action::FlyFaster,
        name: "fly_faster",
        does: "Boost fly speed (hold)",
        place: Place::Flying,
        defaults: &["Shift"],
    },
    About {
        action: Action::TalkNext,
        name: "conversation_next",
        does: "Add child line / reply",
        place: Place::Conversation,
        defaults: &["Ctrl+Enter"],
    },
    About {
        action: Action::TalkBeside,
        name: "conversation_beside",
        does: "Add sibling line / reply",
        place: Place::Conversation,
        defaults: &["Ctrl+Shift+Enter"],
    },
];

/// What is known of an action.
pub(crate) fn about(action: Action) -> &'static About {
    ACTIONS
        .iter()
        .find(|about| about.action == action)
        .expect("every action is listed")
}

/// The keys a chord can end in: each key's name, as the file writes it,
/// with its codes for Bevy and for egui.
const KEYS: &[(&str, KeyCode, Option<egui::Key>)] = &[
    ("A", KeyCode::KeyA, Some(egui::Key::A)),
    ("B", KeyCode::KeyB, Some(egui::Key::B)),
    ("C", KeyCode::KeyC, Some(egui::Key::C)),
    ("D", KeyCode::KeyD, Some(egui::Key::D)),
    ("E", KeyCode::KeyE, Some(egui::Key::E)),
    ("F", KeyCode::KeyF, Some(egui::Key::F)),
    ("G", KeyCode::KeyG, Some(egui::Key::G)),
    ("H", KeyCode::KeyH, Some(egui::Key::H)),
    ("I", KeyCode::KeyI, Some(egui::Key::I)),
    ("J", KeyCode::KeyJ, Some(egui::Key::J)),
    ("K", KeyCode::KeyK, Some(egui::Key::K)),
    ("L", KeyCode::KeyL, Some(egui::Key::L)),
    ("M", KeyCode::KeyM, Some(egui::Key::M)),
    ("N", KeyCode::KeyN, Some(egui::Key::N)),
    ("O", KeyCode::KeyO, Some(egui::Key::O)),
    ("P", KeyCode::KeyP, Some(egui::Key::P)),
    ("Q", KeyCode::KeyQ, Some(egui::Key::Q)),
    ("R", KeyCode::KeyR, Some(egui::Key::R)),
    ("S", KeyCode::KeyS, Some(egui::Key::S)),
    ("T", KeyCode::KeyT, Some(egui::Key::T)),
    ("U", KeyCode::KeyU, Some(egui::Key::U)),
    ("V", KeyCode::KeyV, Some(egui::Key::V)),
    ("W", KeyCode::KeyW, Some(egui::Key::W)),
    ("X", KeyCode::KeyX, Some(egui::Key::X)),
    ("Y", KeyCode::KeyY, Some(egui::Key::Y)),
    ("Z", KeyCode::KeyZ, Some(egui::Key::Z)),
    ("0", KeyCode::Digit0, Some(egui::Key::Num0)),
    ("1", KeyCode::Digit1, Some(egui::Key::Num1)),
    ("2", KeyCode::Digit2, Some(egui::Key::Num2)),
    ("3", KeyCode::Digit3, Some(egui::Key::Num3)),
    ("4", KeyCode::Digit4, Some(egui::Key::Num4)),
    ("5", KeyCode::Digit5, Some(egui::Key::Num5)),
    ("6", KeyCode::Digit6, Some(egui::Key::Num6)),
    ("7", KeyCode::Digit7, Some(egui::Key::Num7)),
    ("8", KeyCode::Digit8, Some(egui::Key::Num8)),
    ("9", KeyCode::Digit9, Some(egui::Key::Num9)),
    ("F1", KeyCode::F1, Some(egui::Key::F1)),
    ("F2", KeyCode::F2, Some(egui::Key::F2)),
    ("F3", KeyCode::F3, Some(egui::Key::F3)),
    ("F4", KeyCode::F4, Some(egui::Key::F4)),
    ("F5", KeyCode::F5, Some(egui::Key::F5)),
    ("F6", KeyCode::F6, Some(egui::Key::F6)),
    ("F7", KeyCode::F7, Some(egui::Key::F7)),
    ("F8", KeyCode::F8, Some(egui::Key::F8)),
    ("F9", KeyCode::F9, Some(egui::Key::F9)),
    ("F10", KeyCode::F10, Some(egui::Key::F10)),
    ("F11", KeyCode::F11, Some(egui::Key::F11)),
    ("F12", KeyCode::F12, Some(egui::Key::F12)),
    ("Escape", KeyCode::Escape, Some(egui::Key::Escape)),
    ("Enter", KeyCode::Enter, Some(egui::Key::Enter)),
    ("Space", KeyCode::Space, Some(egui::Key::Space)),
    ("Tab", KeyCode::Tab, Some(egui::Key::Tab)),
    ("Backspace", KeyCode::Backspace, Some(egui::Key::Backspace)),
    ("Delete", KeyCode::Delete, Some(egui::Key::Delete)),
    ("Insert", KeyCode::Insert, Some(egui::Key::Insert)),
    ("Home", KeyCode::Home, Some(egui::Key::Home)),
    ("End", KeyCode::End, Some(egui::Key::End)),
    ("PageUp", KeyCode::PageUp, Some(egui::Key::PageUp)),
    ("PageDown", KeyCode::PageDown, Some(egui::Key::PageDown)),
    ("Up", KeyCode::ArrowUp, Some(egui::Key::ArrowUp)),
    ("Down", KeyCode::ArrowDown, Some(egui::Key::ArrowDown)),
    ("Left", KeyCode::ArrowLeft, Some(egui::Key::ArrowLeft)),
    ("Right", KeyCode::ArrowRight, Some(egui::Key::ArrowRight)),
    ("[", KeyCode::BracketLeft, Some(egui::Key::OpenBracket)),
    ("]", KeyCode::BracketRight, Some(egui::Key::CloseBracket)),
    (",", KeyCode::Comma, Some(egui::Key::Comma)),
    (".", KeyCode::Period, Some(egui::Key::Period)),
    ("/", KeyCode::Slash, Some(egui::Key::Slash)),
    (";", KeyCode::Semicolon, Some(egui::Key::Semicolon)),
    ("-", KeyCode::Minus, Some(egui::Key::Minus)),
    ("=", KeyCode::Equal, Some(egui::Key::Equals)),
    ("`", KeyCode::Backquote, Some(egui::Key::Backtick)),
    // The modifiers alone, for a key that is held: Shift to fly faster.
    ("Shift", KeyCode::ShiftLeft, None),
    ("Ctrl", KeyCode::ControlLeft, None),
    ("Alt", KeyCode::AltLeft, None),
];

/// Whether this is a Mac, where a chord's `ctrl` is the Command key.
const MAC: bool = cfg!(target_os = "macos");

/// The keys that are a chord's `ctrl` on this system, and the system's
/// other such keys, which belong to no chord. On a Mac the first are the
/// Command keys and the others the Control keys. Elsewhere the first are
/// the Ctrl keys and the others the Windows keys.
///
/// The panels' own keys already take the Command key on a Mac (a script
/// is saved with Cmd+S, a click with Cmd adds to the selection), so the
/// chords do too. Only Ctrl, Shift and Alt were looked at, so Cmd+W on a
/// Mac and Win+E on Windows were the plain W and E, which pick a tool.
fn command_keys(mac: bool) -> ([KeyCode; 2], [KeyCode; 2]) {
    let control = [KeyCode::ControlLeft, KeyCode::ControlRight];
    let system = [KeyCode::SuperLeft, KeyCode::SuperRight];
    if mac {
        (system, control)
    } else {
        (control, system)
    }
}

/// A key with the modifiers held with it: `Ctrl+Shift+C`. A chord of a
/// modifier alone (`Shift`) holds no other modifier.
///
/// `ctrl` is the system's command key (`command_keys`): Ctrl, and the
/// Command key on a Mac, where the chord is shown and written as
/// `Cmd+Shift+C`. `Ctrl` and `Cmd` read as the same on every system, so
/// one keys file serves all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Chord {
    pub(crate) ctrl: bool,
    pub(crate) shift: bool,
    pub(crate) alt: bool,
    /// The place of the key in `KEYS`.
    key: usize,
}

impl Chord {
    /// Reads `Ctrl+Shift+C`. The modifiers come in any order, and case
    /// does not matter.
    pub(crate) fn parse(text: &str) -> Result<Chord, String> {
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let (last, modifiers) = parts.split_last().ok_or("an empty key")?;
        let key_name = match last.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "super" | "control" => "Ctrl",
            _ => *last,
        };
        let mut chord = Chord {
            ctrl: false,
            shift: false,
            alt: false,
            key: KEYS
                .iter()
                .position(|(name, _, _)| name.eq_ignore_ascii_case(key_name))
                .ok_or_else(|| format!("{text:?}: there is no key {last:?}"))?,
        };
        for modifier in modifiers {
            match modifier.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "command" | "super" => chord.ctrl = true,
                "shift" => chord.shift = true,
                "alt" => chord.alt = true,
                _ => {
                    return Err(format!(
                        "Invalid key {text:?}: {modifier:?} is not a modifier (use Ctrl, Cmd, \
                         Super, Shift, or Alt)."
                    ));
                }
            }
        }
        Ok(chord)
    }

    /// The key's Bevy code.
    fn code(self) -> KeyCode {
        KEYS[self.key].1
    }

    /// Why the chord cannot be a key of an action of `place`, if it
    /// cannot.
    ///
    /// A fly key is held down, and the fly controls ask for its key alone
    /// (`fly_keys`): it has no modifier before it, and it may be Shift,
    /// Ctrl or Alt alone. A key of another place is pressed with exactly
    /// its modifiers held (`pressed`), which a modifier alone never is.
    ///
    /// Neither was asked. `Ctrl+W` given to a fly action flew on a plain
    /// W, and Shift alone given to another action never did anything.
    fn problem(self, place: Place) -> Option<String> {
        let alone = KEYS[self.key].2.is_none();
        let shown = self.shown();
        match place {
            Place::Flying if self.ctrl || self.shift || self.alt => Some(format!(
                "{shown}: a fly key must be a single held key without Ctrl, Shift, or Alt."
            )),
            Place::View | Place::Conversation if alone => Some(format!(
                "{shown}: Shift, Ctrl, or Alt alone can only be a fly key."
            )),
            _ => None,
        }
    }

    /// Whether the chord was pressed this frame: matches logical `egui::Key`
    /// events when `ctx` is supplied (aligning with `take_from` on QWERTZ/AZERTY
    /// keyboard layouts, finding 75), falling back to Bevy `KeyCode` for
    /// modifier-only or non-egui keys.
    fn pressed(self, ctx: &egui::Context, keys: &ButtonInput<KeyCode>) -> bool {
        if let Some(egui_key) = KEYS[self.key].2 {
            let logical = ctx.input(|input| {
                input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key {
                            key,
                            pressed: true,
                            repeat: false,
                            modifiers,
                            ..
                        } if *key == egui_key
                            && modifiers.command == self.ctrl
                            && !(MAC && modifiers.ctrl)
                            && modifiers.shift == self.shift
                            && modifiers.alt == self.alt
                    )
                })
            });
            if logical {
                return true;
            }
            // Allow headless/test input via Bevy KeyCode when no egui Key event arrived.
            let any_egui_key = ctx.input(|input| {
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Key { pressed: true, .. }))
            });
            if any_egui_key {
                return false;
            }
        }
        keys.just_pressed(self.code()) && self.modifiers_held(keys)
    }

    fn modifiers_held(self, keys: &ButtonInput<KeyCode>) -> bool {
        let (command, other) = command_keys(MAC);
        let ctrl = keys.any_pressed(command);
        let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        let alt = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
        (ctrl, shift, alt) == (self.ctrl, self.shift, self.alt) && !keys.any_pressed(other)
    }

    /// Takes the chord out of egui's events, if it was pressed this frame
    /// with exactly its modifiers: a text field then does not see it.
    pub(crate) fn take_from(self, ctx: &egui::Context) -> bool {
        let Some(key) = KEYS[self.key].2 else {
            return false;
        };
        ctx.input_mut(|input| {
            let at = input.events.iter().position(|event| {
                matches!(event, egui::Event::Key { key: pressed, pressed: true, modifiers, .. }
                    if *pressed == key
                        // egui's `command` is the Command key on a Mac
                        // and Ctrl elsewhere. Its `ctrl` is then the
                        // Mac's Control key, which no chord holds.
                        && modifiers.command == self.ctrl
                        && !(MAC && modifiers.ctrl)
                        && modifiers.shift == self.shift
                        && modifiers.alt == self.alt)
            });
            at.map(|at| input.events.remove(at)).is_some()
        })
    }

    /// The chord as the file writes it: with `Cmd+` on a Mac where it is
    /// `Ctrl+` elsewhere.
    pub(crate) fn shown(self) -> String {
        let mut text = String::new();
        for (on, name) in [
            (self.ctrl, if MAC { "Cmd+" } else { "Ctrl+" }),
            (self.shift, "Shift+"),
            (self.alt, "Alt+"),
        ] {
            if on {
                text.push_str(name);
            }
        }
        text.push_str(KEYS[self.key].0);
        text
    }

    /// The chord pressed this frame, if a key went down: matches logical
    /// `egui::Event::Key` first (so non-QWERTY layouts bind the keycap shown),
    /// else a physical key, and only allows a bare modifier on release when
    /// `other_key_pressed` is false (finding 75).
    fn caught(
        ctx: &egui::Context,
        keys: &ButtonInput<KeyCode>,
        other_key_pressed: &mut bool,
    ) -> Option<Chord> {
        let (command, other) = command_keys(MAC);
        let ctrl = keys.any_pressed(command);
        let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        let alt = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
        // Logical key press from egui first so QWERTZ/AZERTY bindings match `pressed` and `take_from`.
        let logical = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if !(MAC && modifiers.ctrl) => KEYS
                    .iter()
                    .position(|(_, _, egui_k)| *egui_k == Some(*key))
                    .map(|idx| Chord {
                        ctrl: modifiers.command,
                        shift: modifiers.shift,
                        alt: modifiers.alt,
                        key: idx,
                    }),
                _ => None,
            })
        });
        if let Some(chord) = logical {
            *other_key_pressed = true;
            return Some(chord);
        }
        if let Some(key) = KEYS
            .iter()
            .position(|(_, code, egui)| egui.is_some() && keys.just_pressed(*code))
            .filter(|_| !keys.any_pressed(other))
        {
            *other_key_pressed = true;
            return Some(Chord {
                ctrl,
                shift,
                alt,
                key,
            });
        }
        let released = |codes: [KeyCode; 2]| codes.iter().any(|code| keys.just_released(*code));
        let alone = |name: &str| Chord {
            ctrl: false,
            shift: false,
            alt: false,
            key: KEYS
                .iter()
                .position(|(n, _, _)| *n == name)
                .expect("a modifier"),
        };
        if !*other_key_pressed {
            if released([KeyCode::ShiftLeft, KeyCode::ShiftRight]) && !ctrl && !alt {
                return Some(alone("Shift"));
            }
            if !MAC && released([KeyCode::ControlLeft, KeyCode::ControlRight]) && !shift && !alt {
                return Some(alone("Ctrl"));
            }
            if released([KeyCode::AltLeft, KeyCode::AltRight]) && !ctrl && !shift {
                return Some(alone("Alt"));
            }
        }
        if !ctrl && !shift && !alt {
            *other_key_pressed = false;
        }
        None
    }
}

/// The keys of every action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Keymap {
    keys: BTreeMap<Action, Vec<Chord>>,
}

impl Default for Keymap {
    fn default() -> Keymap {
        let keys = ACTIONS
            .iter()
            .map(|about| {
                let chords = about
                    .defaults
                    .iter()
                    .map(|text| Chord::parse(text).expect("the defaults parse"))
                    .collect();
                (about.action, chords)
            })
            .collect();
        Keymap { keys }
    }
}

impl Keymap {
    /// The keys of `action`.
    pub(crate) fn of(&self, action: Action) -> &[Chord] {
        self.keys.get(&action).map_or(&[], Vec::as_slice)
    }

    /// The keys of `action` as the panels show them: `Ctrl+D`, or
    /// `Alt+P or F5`. Empty when it has none.
    pub(crate) fn shown(&self, action: Action) -> String {
        let shown: Vec<String> = self.of(action).iter().map(|chord| chord.shown()).collect();
        shown.join(" or ")
    }

    /// Primary shortcut label for `action` (empty when unbound), formatted with
    /// `Cmd+` on macOS and `Ctrl+` elsewhere (finding 78).
    pub(crate) fn say(&self, action: Action) -> String {
        self.of(action)
            .first()
            .map_or_else(String::new, |chord| chord.shown())
    }

    /// Gives `action` the keys `chords`, none to leave it without keys.
    pub(crate) fn set(&mut self, action: Action, chords: Vec<Chord>) {
        self.keys.insert(action, chords);
    }

    /// The actions of `place` whose keys were pressed this frame.
    pub(crate) fn pressed(
        &self,
        place: Place,
        ctx: &egui::Context,
        keys: &ButtonInput<KeyCode>,
    ) -> Vec<Action> {
        ACTIONS
            .iter()
            .filter(|about| about.place == place)
            .filter(|about| {
                self.of(about.action)
                    .iter()
                    .any(|chord| chord.pressed(ctx, keys))
            })
            .map(|about| about.action)
            .collect()
    }

    /// The keys of `action` that another action of the same place has too.
    pub(crate) fn clashes(&self, action: Action) -> Vec<(Chord, Action)> {
        let place = about(action).place;
        let mut found = Vec::new();
        for chord in self.of(action) {
            for other in ACTIONS
                .iter()
                .filter(|other| other.place == place && other.action != action)
            {
                if self.of(other.action).contains(chord) {
                    found.push((*chord, other.action));
                }
            }
        }
        found
    }

    /// Reads a keys file: the default keys, with each action the file
    /// names given the file's keys. What the file gets wrong is told, and
    /// that action keeps its default keys.
    ///
    /// A file that is not written as such a file is (a quote left open, a
    /// `=` missing) gives no keys at all, and why.
    pub(crate) fn read(text: &str) -> Result<(Keymap, Vec<String>), String> {
        let mut map = Keymap::default();
        let mut problems = Vec::new();
        let document = (text.parse::<toml_edit::DocumentMut>()).map_err(|why| why.to_string())?;
        let table = document
            .get("keys")
            .and_then(toml_edit::Item::as_table_like);
        let Some(table) = table else {
            return Ok((map, problems));
        };
        for (name, item) in table.iter() {
            let Some(about) = ACTIONS.iter().find(|about| about.name == name) else {
                problems.push(format!("Unknown action {name:?} in keybindings."));
                continue;
            };
            let texts: Option<Vec<&str>> = match item.as_value() {
                Some(toml_edit::Value::String(text)) => Some(vec![text.value().as_str()]),
                Some(toml_edit::Value::Array(array)) => {
                    array.iter().map(toml_edit::Value::as_str).collect()
                }
                _ => None,
            };
            let Some(texts) = texts else {
                problems.push(format!(
                    "{name}: give a key as text, such as \"Ctrl+D\", or a list of them"
                ));
                continue;
            };
            let chords: Result<Vec<Chord>, String> = texts
                .iter()
                .filter(|text| !text.trim().is_empty())
                .map(|text| Chord::parse(text))
                .collect();
            let chords = chords.and_then(|chords| {
                let problem = chords.iter().find_map(|chord| chord.problem(about.place));
                problem.map_or(Ok(chords), Err)
            });
            match chords {
                Ok(chords) => map.set(about.action, chords),
                Err(why) => problems.push(format!("{name}: {why}")),
            }
        }
        Ok((map, problems))
    }

    /// The keys file: every action with its keys, each under what it does.
    pub(crate) fn write(&self) -> String {
        let mut text = String::from(
            "# The level editor's keys. Each action takes one key or combination,\n\
             # such as \"Ctrl+D\", or a list of them, such as [\"Alt+P\", \"F5\"].\n\
             # An empty list leaves the action without keys. The modifiers are\n\
             # Ctrl, Shift and Alt. On a Mac, Ctrl is the Command key, and it\n\
             # is written Cmd. Ctrl and Cmd read as the same on every system.\n\
             # The other keys are the letters, the digits,\n\
             # F1 to F12, Escape, Enter, Space, Tab, Backspace, Delete, Insert,\n\
             # Home, End, PageUp, PageDown, Up, Down, Left, Right and [ ] , . / ; - = `.\n\
             # The fly keys work while the right mouse button is held. A fly\n\
             # key is one key without a modifier before it, and Shift, Ctrl or\n\
             # Alt alone is a fly key only. The\n\
             # conversation keys work while a line of a conversation is typed.\n\
             # The editor reads this file again when it changes.\n\n[keys]\n",
        );
        for about in ACTIONS {
            let chords: Vec<String> = self
                .of(about.action)
                .iter()
                .map(|chord| format!("\"{}\"", chord.shown()))
                .collect();
            let value = match chords.as_slice() {
                [one] => one.clone(),
                _ => format!("[{}]", chords.join(", ")),
            };
            text.push_str(&format!("# {}\n{} = {value}\n", about.does, about.name));
        }
        text
    }
}

/// The keys file: the one `KJK_EDITOR_KEYS` names, else
/// `studio/editor-keys.toml` in kjk's own folder.
pub(crate) fn file() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("KJK_EDITOR_KEYS").filter(|path| !path.is_empty()) {
        return Some(PathBuf::from(path));
    }
    studio_core::studio_folder(|var| std::env::var(var).ok())
        .map(|folder| folder.join("editor-keys.toml"))
}

/// The keys as the editor holds them: the map, the file it was read from,
/// and when that file was last changed, to read it again after an edit.
pub(crate) struct Keys {
    pub(crate) map: Keymap,
    pub(crate) file: Option<PathBuf>,
    changed: Option<std::time::SystemTime>,
    looked: std::time::Instant,
    /// Whether the file on disk did not read as the keys: it is no text
    /// (a text editor saved it as UTF-16), it could not be opened, or it
    /// is not written as a keys file is. The editor's keys are then not
    /// the file's, so the file is not written over: `save` keeps it
    /// beside the new one first.
    unread: bool,
    /// The time of the changed file that `follow_file` last said it could
    /// not read, so it says so once and not every second.
    complained: Option<std::time::SystemTime>,
}

impl Keys {
    /// The default keys, with no file.
    pub(crate) fn standard() -> Keys {
        Keys {
            map: Keymap::default(),
            file: None,
            changed: None,
            looked: std::time::Instant::now(),
            unread: false,
            complained: None,
        }
    }

    /// Reads the keys file, and writes it with the default keys when there
    /// is none. What it gets wrong goes to `say`.
    ///
    /// Only a file that is not there is written. A file that is there and
    /// does not read is the person's keys with a fault in them. It was
    /// written over with the default keys, without a word, whatever kept
    /// it from being read.
    pub(crate) fn load(say: &mut dyn FnMut(String)) -> Keys {
        let mut keys = Keys {
            file: file(),
            ..Keys::standard()
        };
        // What was done about it first: the fault's own text has lines.
        let left = "Failed to read keybindings; using defaults and leaving the file unchanged";
        match keys.file.as_ref().map(std::fs::read_to_string) {
            Some(Ok(text)) => match Keymap::read(&text) {
                Ok((map, problems)) => {
                    keys.map = map;
                    for problem in problems {
                        say(problem);
                    }
                }
                Err(why) => {
                    keys.unread = true;
                    say(format!("{left}: {why}"));
                }
            },
            Some(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                if let Err(why) = keys.save() {
                    say(why);
                }
            }
            Some(Err(error)) => {
                keys.unread = true;
                say(format!("{left}: {error}"));
            }
            None => {}
        }
        keys.changed = keys.modified();
        keys
    }

    fn modified(&self) -> Option<std::time::SystemTime> {
        let file = self.file.as_ref()?;
        std::fs::metadata(file)
            .and_then(|meta| meta.modified())
            .ok()
    }

    pub(crate) fn save(&mut self) -> Result<Option<PathBuf>, String> {
        let map = self.map.clone();
        self.save_map(&map)
    }

    /// Writes `candidate` atomically to the keys file before committing it
    /// into `self.map` (finding 75). A file there that did not read (`unread`)
    /// is copied beside it first, as `<its name>.unread.toml`.
    pub(crate) fn save_map(&mut self, candidate: &Keymap) -> Result<Option<PathBuf>, String> {
        let Some(file) = &self.file else {
            return Err("the keys have no file: kjk's own folder is not known".into());
        };
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let mut kept = None;
        if self.unread && file.exists() {
            let beside = file.with_extension("unread.toml");
            std::fs::copy(file, &beside).map_err(|why| {
                format!(
                    "Failed to read keybindings, and could not keep a copy as {}: {why}",
                    beside.display()
                )
            })?;
            kept = Some(beside);
        }
        // Finding 75: atomic write via `.new` + rename so crashes never truncate keybindings.
        crate::write_atomic(file, candidate.write().as_bytes())?;
        self.unread = false;
        self.changed = self.modified();
        Ok(kept)
    }

    /// Reads the file again when it was changed since: about once a
    /// second, so an edit in a text editor takes effect while the editor
    /// runs. Whether it was read again.
    pub(crate) fn follow_file(&mut self, say: &mut dyn FnMut(String)) -> bool {
        if self.looked.elapsed() < std::time::Duration::from_secs(1) {
            return false;
        }
        self.looked = std::time::Instant::now();
        let now = self.modified();
        if now.is_none() || now == self.changed {
            return false;
        }
        // The file's time is noted once it was read. A file that does
        // not read now (a text editor is still writing it) is tried again
        // at the next look. The time was noted first, so one failed read
        // was the last.
        let stays = "Failed to read keybindings; keeping current keys";
        let text = match self.file.as_ref().map(std::fs::read_to_string) {
            Some(Ok(text)) => text,
            Some(Err(error)) => {
                self.unread = true;
                if self.complained != now {
                    self.complained = now;
                    say(format!("{stays}: {error}"));
                }
                return false;
            }
            None => return false,
        };
        self.changed = now;
        match Keymap::read(&text) {
            Ok((map, problems)) => {
                self.map = map;
                self.unread = false;
                for problem in problems {
                    say(problem);
                }
                say("Reloaded keybindings.".into());
                true
            }
            // A fault in how the file is written: the keys the editor has
            // are kept. They were replaced by the default keys.
            Err(why) => {
                self.unread = true;
                say(format!("{stays}: {why}"));
                false
            }
        }
    }
}

/// The Keys window's state: whether it is open, and the action whose new
/// key is being caught (with the place of the key it replaces, or `None`
/// for one more key).
#[derive(Default)]
pub(crate) struct Window {
    pub(crate) open: bool,
    catching: Option<(Action, Option<usize>)>,
    /// Tracks whether a non-modifier key was pressed while a modifier was held
    /// so releasing Shift/Alt after a combo never binds bare Shift/Alt (finding 75).
    other_key_pressed: bool,
}

impl Window {
    /// Whether the window waits for a key: the editor's keys do nothing
    /// meanwhile.
    pub(crate) fn catching(&self) -> bool {
        self.catching.is_some()
    }
}

/// The Keys window: every action with its keys. A key's button, clicked,
/// waits for the next key pressed and puts it in that key's place. Each
/// change is an `edit keys` command, which writes the file.
pub(crate) fn window(
    ctx: &egui::Context,
    state: &mut crate::state::EditorState,
    window: &mut Window,
    keys: Option<&ButtonInput<KeyCode>>,
) {
    if !window.open {
        window.catching = None;
        window.other_key_pressed = false;
        return;
    }
    let mut command: Option<String> = None;
    // A key pressed while one is caught takes its place.
    if let (Some((action, at)), Some(keys)) = (window.catching, keys)
        && let Some(chord) = Chord::caught(ctx, keys, &mut window.other_key_pressed)
    {
        let mut chords: Vec<Chord> = state.keys.map.of(action).to_vec();
        match at {
            Some(at) if at < chords.len() => chords[at] = chord,
            _ => chords.push(chord),
        }
        // Deduplicate preserving first occurrence (finding 88).
        let mut deduped = Vec::with_capacity(chords.len());
        for c in chords {
            if !deduped.contains(&c) {
                deduped.push(c);
            }
        }
        command = Some(set_command(action, &deduped));
        window.catching = None;
        window.other_key_pressed = false;
    }
    let mut open = true;
    egui::Window::new("Keyboard shortcuts")
        .open(&mut open)
        .default_width(640.0)
        .default_height(560.0)
        .show(ctx, |ui| {
            ui.label("Click a binding and press a new key to rebind. Saved in:");
            if let Some(file) = &state.keys.file {
                ui.label(
                    egui::RichText::new(file.display().to_string())
                        .monospace()
                        .small(),
                );
            }
            ui.horizontal(|ui| {
                if ui
                    .button("Reset to UE5 defaults")
                    .on_hover_text("Restore default Unreal Engine 5 keybindings.")
                    .clicked()
                {
                    command = Some("keys reset".into());
                }
                if window.catching.is_some() && ui.button("Cancel rebind").clicked() {
                    window.catching = None;
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                let mut place = None;
                egui::Grid::new("keys")
                    .num_columns(2)
                    .striped(true)
                    .show(ui, |ui| {
                        for about in ACTIONS {
                            if place != Some(about.place) {
                                place = Some(about.place);
                                ui.label(
                                    egui::RichText::new(match about.place {
                                        Place::View => "Viewport",
                                        Place::Flying => "Fly camera (hold RMB)",
                                        Place::Conversation => "Conversation editor",
                                    })
                                    .strong(),
                                );
                                ui.end_row();
                            }
                            ui.label(about.does);
                            ui.horizontal(|ui| {
                                let chords = state.keys.map.of(about.action).to_vec();
                                let clashes = state.keys.map.clashes(about.action);
                                for (at, chord) in chords.iter().enumerate() {
                                    let waiting = window.catching == Some((about.action, Some(at)));
                                    let mut text = egui::RichText::new(if waiting {
                                        "Press a key…".to_string()
                                    } else {
                                        chord.shown()
                                    });
                                    let clash =
                                        clashes.iter().find(|(clashing, _)| clashing == chord);
                                    if clash.is_some() {
                                        text = text.color(crate::theme::WARN);
                                    }
                                    let mut button = ui.selectable_label(waiting, text);
                                    if let Some((_, other)) = clash {
                                        button = button.on_hover_text(format!(
                                            "Conflicts with: {}",
                                            about_text(*other)
                                        ));
                                    }
                                    if button.clicked() {
                                        window.catching = Some((about.action, Some(at)));
                                        window.other_key_pressed = false;
                                    }
                                    if ui
                                        .small_button("x")
                                        .on_hover_text("Remove binding")
                                        .clicked()
                                    {
                                        let mut rest = chords.clone();
                                        rest.remove(at);
                                        command = Some(set_command(about.action, &rest));
                                    }
                                }
                                let waiting = window.catching == Some((about.action, None));
                                if ui
                                    .selectable_label(
                                        waiting,
                                        if waiting { "Press a key…" } else { "+" },
                                    )
                                    .on_hover_text("Add alternate binding")
                                    .clicked()
                                {
                                    window.catching = Some((about.action, None));
                                    window.other_key_pressed = false;
                                }
                            });
                            ui.end_row();
                        }
                    });
            });
        });
    if !open {
        window.open = false;
        window.catching = None;
    }
    if let Some(command) = command {
        state.pending_commands.push(command);
    }
}

fn about_text(action: Action) -> &'static str {
    about(action).does
}

/// The command that gives `action` the keys `chords`.
fn set_command(action: Action, chords: &[Chord]) -> String {
    let chords: Vec<String> = chords.iter().map(|chord| chord.shown()).collect();
    if chords.is_empty() {
        format!("keys clear {}", about(action).name)
    } else {
        format!("keys set {} {}", about(action).name, chords.join(" "))
    }
}

/// `edit keys`: lists every action with its keys (`edit keys`), gives an
/// action keys (`set ACTION KEY...`), takes them all away (`clear
/// ACTION`), or gives every action its default keys (`reset`), or one
/// action (`reset ACTION`). A change writes the keys file.
pub(crate) fn command(state: &mut crate::state::EditorState, words: &[&str]) -> Result<(), String> {
    let action_of = |name: &str| {
        ACTIONS
            .iter()
            .find(|about| about.name == name)
            .map(|about| about.action)
            .ok_or_else(|| format!("there is no action {name:?} (edit keys lists them)"))
    };
    let mut candidate = state.keys.map.clone();
    match words {
        [] => {
            let lines: Vec<String> = ACTIONS
                .iter()
                .map(|about| format!("{} = {}", about.name, state.keys.map.shown(about.action)))
                .collect();
            state.answer = Some(lines.join("; "));
            return Ok(());
        }
        ["set", name, chords @ ..] if !chords.is_empty() => {
            let action = action_of(name)?;
            let parsed = chords
                .iter()
                .map(|text| Chord::parse(text))
                .collect::<Result<Vec<Chord>, String>>()?;
            let place = about(action).place;
            if let Some(problem) = parsed.iter().find_map(|chord| chord.problem(place)) {
                return Err(problem);
            }
            let mut deduped = Vec::with_capacity(parsed.len());
            for c in parsed {
                if !deduped.contains(&c) {
                    deduped.push(c);
                }
            }
            candidate.set(action, deduped);
        }
        ["clear", name] => {
            let action = action_of(name)?;
            candidate.set(action, Vec::new());
        }
        ["reset"] => candidate = Keymap::default(),
        ["reset", name] => {
            let action = action_of(name)?;
            let defaults = Keymap::default().of(action).to_vec();
            candidate.set(action, defaults);
        }
        _ => {
            return Err(
                "edit keys takes set ACTION KEY..., clear ACTION, or reset [ACTION]".into(),
            );
        }
    }
    let kept = state.keys.save_map(&candidate)?;
    state.keys.map = candidate;
    let saved =
        (state.keys.file.as_ref()).map_or_else(String::new, |file| file.display().to_string());
    state.say(match kept {
        Some(kept) => format!(
            "Saved keybindings to {saved}. The previous file could not be read and was kept as {}.",
            kept.display()
        ),
        None => format!("Saved keybindings to {saved}."),
    });
    Ok(())
}

/// The keys of every action as a dump shows them.
pub(crate) fn facts(map: &Keymap) -> serde_json::Value {
    ACTIONS
        .iter()
        .map(|about| {
            let chords: Vec<String> = map
                .of(about.action)
                .iter()
                .map(|chord| chord.shown())
                .collect();
            (about.name.to_string(), serde_json::json!(chords))
        })
        .collect::<serde_json::Map<String, serde_json::Value>>()
        .into()
}

/// The fly controls' keys (`FlyControls::keys`) as the map gives them.
///
/// Shift, Ctrl or Alt is its left key and its right key, for every fly
/// action. Only flying faster took both, and another took the left alone.
pub(crate) fn fly_keys(map: &Keymap) -> kjk_game::scene::FlyKeys {
    let both = |chord: &Chord| match chord.code() {
        KeyCode::ShiftLeft => vec![KeyCode::ShiftLeft, KeyCode::ShiftRight],
        KeyCode::ControlLeft => vec![KeyCode::ControlLeft, KeyCode::ControlRight],
        KeyCode::AltLeft => vec![KeyCode::AltLeft, KeyCode::AltRight],
        code => vec![code],
    };
    let codes = |action| map.of(action).iter().flat_map(both).collect();
    kjk_game::scene::FlyKeys {
        forward: codes(Action::FlyForward),
        back: codes(Action::FlyBack),
        left: codes(Action::FlyLeft),
        right: codes(Action::FlyRight),
        down: codes(Action::FlyDown),
        up: codes(Action::FlyUp),
        faster: codes(Action::FlyFaster),
    }
}
