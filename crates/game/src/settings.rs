//! The player's settings, kept in a file of their own in the user's
//! config folder (never the game's; `KJK_SETTINGS` names another): the mouse's feel, the keys, the
//! sound's volumes and the window (`display`). The
//! options screens change them (`Intent::Setting`); each change is saved
//! at once and shown back to the screens. The file also keeps the
//! install's host id (`Settings::host_id`), made once.
//!
//! The duel options (`DuelOptions`): the saber rules a session played here
//! plays by (`game.saber_rules`, JA's or a duel mode, `kjk play
//! --saber-rules` holding another for one run), and how the duel modes
//! show: the duel bars over saber users' heads, the red warning of an
//! unblockable swing, and a perfect block's slow motion (`duel_view`,
//! `sim_host`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy::prelude::*;
use sim::combat::saber::SaberRules;
use ui::intent::Intent;
use ui::vm::KeyRow;

use crate::camera_tune;
use crate::display::{Display, DisplayMode};
use crate::sound::Volumes;
use crate::ui_view::{Ui, UiIntents};
use audio::Bus;

/// What a key does in a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action {
    Forward,
    Backward,
    Left,
    Right,
    Jump,
    Crouch,
    Walk,
    /// Fire or swing the weapon, and its other mode (a throw, a kick).
    Attack,
    AltAttack,
    /// Held: the blaster in hand is raised to the eye (`sim::holds::AIM`).
    /// It shares the alternate attack's and Block's button, because a
    /// blaster ignores the alternate attack and only a blade blocks.
    Aim,
    Use,
    /// The target's interaction before or after the one chosen
    /// (`target_view`), as the mouse wheel turns it.
    PreviousInteraction,
    NextInteraction,
    Security,
    SaberStyle,
    /// The next feat attack of the weapon in hand (`feat_view`).
    NextFeat,
    /// The ten slots of the action bar, in order (`BAR`).
    Bar1,
    Bar2,
    Bar3,
    Bar4,
    Bar5,
    Bar6,
    Bar7,
    Bar8,
    Bar9,
    Bar10,
    /// Held: the power wheel is open.
    Wheel,
    /// The screen that sets up the action bar.
    BarSetup,
    Stealth,
    /// Hold the blade up to block, under the duel saber rules
    /// (`sim::combat::saber::duel`). With attack it aims the block.
    Block,
    /// Kick. Under the duel saber rules a character kicks with any weapon
    /// in hand. Under Jedi Academy's rules only a character fighting in the
    /// staff style kicks, as its alternate attack does.
    Kick,
    /// The alternate attack on a key of its own, which is also the feat
    /// attack of a blaster. With a blaster in hand it makes the gun's feat
    /// attack (`sim::holds::FEAT`). With anything else in hand it is the
    /// alternate attack. By default Block shares the alternate attack's
    /// button and takes its press under the duel saber rules
    /// (`sim_host::share_button`), so this key throws the lightsaber there.
    /// Pressed with attack, it starts the kata.
    DuelAltAttack,
    /// Put the weapon in hand away (`sim::action::Action::Holster`).
    Holster,
    /// Exchange the weapon sets (`sim::action::Action::SwitchWeapons`).
    SwitchWeapons,
    /// TSL's next Form the character knows (`form_view`).
    Form,
    RightHand,
    LeftHand,
    Inventory,
    /// The menu's equipment, character and messages pages. They have no
    /// key until the player binds one.
    Equipment,
    Character,
    Messages,
    Journal,
    Map,
    Party,
    Abilities,
    QuickSave,
    QuickLoad,
    /// The next party member leads (KOTOR's `ChangeChar`, Tab).
    Leader,
    /// Solo mode on or off (both games' `PartyActive`, their V: here Next Form's).
    Solo,
    /// Turn on the combat mode chosen in the options, or turn off the one
    /// that is on (`combat_modes`).
    SwitchCombatMode,
    /// While the seat watches (I30 P3): follow the next party member.
    Follow,
    Break,
    Ready,
    /// Turn between the own eyes and JA's camera (`play_view::CameraMode`).
    View,
    /// Turn photo mode on or off (`photo_mode`). It has no default chord on
    /// a controller.
    PhotoMode,
    /// The camera a step closer or farther (`camera_tune::zoomed`); past
    /// the nearest, the own eyes.
    ZoomIn,
    ZoomOut,
    /// Held: the mouse (a pad's right stick) turns the camera around the
    /// character, not the character (`camera_tune::Orbit`).
    Orbit,
    /// The camera's shoulder to the other side.
    SwapShoulder,
    /// Lock the camera onto the enemy nearest the middle of the screen, or
    /// let go of the one locked onto (`lock_on`).
    LockOn,
    /// Hide the HUD, or show it again (`ui_view::Ui::hud_hidden`). It has
    /// no key until the player binds one.
    HideInterface,
    /// Leave the conversation while it is unlocked (R6, `dialogue_view`).
    LeaveTalk,
    /// The host lets the first guest asking in join, or ends that
    /// conversation (R5, `dialogue_view`).
    AcceptCall,
    EndCall,
    /// Make a bug report (`report`).
    Report,
    /// Save a picture of the window in the screenshots folder (`report`).
    Screenshot,
    /// Open or close the console (`console_view`), active whenever it is
    /// bound.
    Console,
    /// Crouch on, or off again (`pad::sample`): the toggle beside Crouch,
    /// which crouches only while held. A jump or a press of Crouch ends it.
    CrouchToggle,
}

/// The action bar's slots, from the first to the tenth.
pub const BAR: [Action; sim::combat::bar::SLOTS] = [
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

/// How many of the bar's slots a controller can use, counted from the
/// first. Slots 5 to 10 have no buttons on a controller, and the HUD shows
/// only the first four slots while a controller is in use.
pub const PAD_BAR: usize = 4;

/// The value of a `key.<action>` or `pad.<action>` setting that leaves the
/// action with no key or chord.
pub(crate) const UNBOUND: &str = "none";

/// The prefix of mod input key bindings in `settings.json`
/// (`modkey.<mod>.<input>`).
pub const MODKEY_PREFIX: &str = "modkey.";

/// The prefix of mod input gamepad bindings in `settings.json`
/// (`modpad.<mod>.<input>`).
pub const MODPAD_PREFIX: &str = "modpad.";

/// Returns the `modpad.<mod>.<input>` settings key for a resolved mod input.
pub fn mod_pad_setting_key(entry: &session::mod_hooks::ResolvedModInput) -> String {
    if let Some(rest) = entry.setting_key.strip_prefix(MODKEY_PREFIX) {
        format!("{MODPAD_PREFIX}{rest}")
    } else {
        format!("{MODPAD_PREFIX}{}.{}", entry.mod_id, entry.input_id)
    }
}

/// Parses a mod input's `default_gamepad` (or saved `modpad.*` value) into a
/// [`crate::pad::Chord`]. Accepts full `Chord::named` strings (`RightThumb`,
/// `LB+South`, `DPadUp`) as well as common controller shorthands (`R3`, `L3`,
/// `LB`, `RB`, `LT`, `RT`, `L2`, `R2`, `Back`, `View`, `Menu`, `A`, `B`, `X`,
/// `Y`, `Cross`, `Circle`, `Square`, `Triangle`).
pub fn mod_pad_chord(raw: &str) -> Option<crate::pad::Chord> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == UNBOUND {
        return None;
    }
    if let Some(chord) = crate::pad::Chord::named(trimmed) {
        return Some(chord);
    }
    let button = match trimmed {
        "A" | "Cross" => GamepadButton::South,
        "B" | "Circle" => GamepadButton::East,
        "X" | "Square" => GamepadButton::West,
        "Y" | "Triangle" => GamepadButton::North,
        "LB" | "L1" => GamepadButton::LeftTrigger,
        "RB" | "R1" => GamepadButton::RightTrigger,
        "LT" | "L2" => GamepadButton::LeftTrigger2,
        "RT" | "R2" => GamepadButton::RightTrigger2,
        "LS" | "L3" | "LeftStickPress" => GamepadButton::LeftThumb,
        "RS" | "R3" | "RightStickPress" => GamepadButton::RightThumb,
        "Back" | "View" | "Share" => GamepadButton::Select,
        "Menu" | "Options" => GamepadButton::Start,
        _ => return None,
    };
    Some(crate::pad::Chord {
        modifier: None,
        button,
        held: false,
    })
}

/// Parses a mod input's `default_key` (or saved `modkey.*` value) into a
/// [`Binding`]. Accepts full `Binding::named` strings (`KeyO`, `Shift+KeyB`,
/// `F6`, `MouseBack`) as well as single-letter (`O`) or single-digit (`7`)
/// shorthands.
pub fn mod_key_binding(raw: &str) -> Option<Binding> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == UNBOUND {
        return None;
    }
    if let Some(binding) = Binding::named(trimmed) {
        return Some(binding);
    }
    if trimmed.len() == 1 {
        let ch = trimmed.chars().next()?;
        if ch.is_ascii_alphabetic() {
            return Binding::named(&format!("Key{}", ch.to_ascii_uppercase()));
        }
        if ch.is_ascii_digit() {
            return Binding::named(&format!("Digit{ch}"));
        }
    }
    None
}

/// Each action: its settings name, its label, its default key or mouse
/// button (none for an action that has no key until the player binds one),
/// and whether it is a movement key.
pub(crate) const ACTIONS: [(Action, &str, &str, Option<Input>, bool); 68] = [
    (
        Action::Forward,
        "forward",
        "Forward",
        Some(Input::Key(KeyCode::KeyW)),
        true,
    ),
    (
        Action::Backward,
        "backward",
        "Backward",
        Some(Input::Key(KeyCode::KeyS)),
        true,
    ),
    (
        Action::Left,
        "left",
        "Strafe left",
        Some(Input::Key(KeyCode::KeyA)),
        true,
    ),
    (
        Action::Right,
        "right",
        "Strafe right",
        Some(Input::Key(KeyCode::KeyD)),
        true,
    ),
    (
        Action::Jump,
        "jump",
        "Jump",
        Some(Input::Key(KeyCode::Space)),
        true,
    ),
    (
        Action::Crouch,
        "crouch",
        "Crouch (hold)",
        Some(Input::Key(KeyCode::ControlLeft)),
        true,
    ),
    (
        Action::CrouchToggle,
        "crouch_toggle",
        "Crouch (toggle)",
        Some(Input::Key(KeyCode::KeyC)),
        true,
    ),
    (
        Action::Walk,
        "walk",
        "Walk",
        Some(Input::Key(KeyCode::ShiftLeft)),
        true,
    ),
    (
        Action::Attack,
        "attack",
        "Attack",
        Some(Input::Mouse(MouseButton::Left)),
        false,
    ),
    (
        Action::AltAttack,
        "alt_attack",
        "Alt attack",
        Some(Input::Mouse(MouseButton::Right)),
        false,
    ),
    (
        Action::Aim,
        "aim",
        "Aim",
        Some(Input::Mouse(MouseButton::Right)),
        false,
    ),
    (
        Action::Use,
        "use",
        "Use",
        Some(Input::Key(KeyCode::KeyE)),
        false,
    ),
    (
        Action::LockOn,
        "lock_on",
        "Lock-On",
        Some(Input::Mouse(MouseButton::Middle)),
        false,
    ),
    (
        Action::PreviousInteraction,
        "previous_interaction",
        "Swap to previous interaction",
        Some(Input::Key(KeyCode::Comma)),
        false,
    ),
    (
        Action::NextInteraction,
        "next_interaction",
        "Swap to next interaction",
        Some(Input::Key(KeyCode::Period)),
        false,
    ),
    (
        Action::Security,
        "security",
        "Security",
        Some(Input::Key(KeyCode::KeyU)),
        false,
    ),
    (
        Action::SaberStyle,
        "saber_style",
        "Saber style",
        Some(Input::Key(KeyCode::KeyL)),
        false,
    ),
    (
        Action::NextFeat,
        "next_feat",
        "Next feat attack",
        Some(Input::Key(KeyCode::KeyT)),
        false,
    ),
    (
        Action::Bar1,
        "bar_1",
        "Action bar slot 1",
        Some(Input::Key(KeyCode::Digit1)),
        false,
    ),
    (
        Action::Bar2,
        "bar_2",
        "Action bar slot 2",
        Some(Input::Key(KeyCode::Digit2)),
        false,
    ),
    (
        Action::Bar3,
        "bar_3",
        "Action bar slot 3",
        Some(Input::Key(KeyCode::Digit3)),
        false,
    ),
    (
        Action::Bar4,
        "bar_4",
        "Action bar slot 4",
        Some(Input::Key(KeyCode::Digit4)),
        false,
    ),
    (
        Action::Bar5,
        "bar_5",
        "Action bar slot 5",
        Some(Input::Key(KeyCode::Digit5)),
        false,
    ),
    (
        Action::Bar6,
        "bar_6",
        "Action bar slot 6",
        Some(Input::Key(KeyCode::Digit6)),
        false,
    ),
    (
        Action::Bar7,
        "bar_7",
        "Action bar slot 7",
        Some(Input::Key(KeyCode::Digit7)),
        false,
    ),
    (
        Action::Bar8,
        "bar_8",
        "Action bar slot 8",
        Some(Input::Key(KeyCode::Digit8)),
        false,
    ),
    (
        Action::Bar9,
        "bar_9",
        "Action bar slot 9",
        Some(Input::Key(KeyCode::Digit9)),
        false,
    ),
    (
        Action::Bar10,
        "bar_10",
        "Action bar slot 10",
        Some(Input::Key(KeyCode::Digit0)),
        false,
    ),
    (
        Action::Wheel,
        "wheel",
        "Power wheel",
        Some(Input::Key(KeyCode::KeyF)),
        false,
    ),
    (
        Action::BarSetup,
        "bar_setup",
        "Action bar setup",
        None,
        false,
    ),
    (
        Action::Stealth,
        "stealth",
        "Stealth mode",
        Some(Input::Key(KeyCode::KeyX)),
        false,
    ),
    (
        Action::Block,
        "block",
        "Block (Advanced rules)",
        Some(Input::Mouse(MouseButton::Right)),
        false,
    ),
    (
        Action::Kick,
        "kick",
        "Kick",
        Some(Input::Key(KeyCode::KeyG)),
        false,
    ),
    (
        Action::DuelAltAttack,
        "duel_alt_attack",
        "Saber throw/kata/ranged feat",
        Some(Input::Key(KeyCode::KeyR)),
        false,
    ),
    (
        Action::Holster,
        "holster",
        "Draw or holster weapon",
        Some(Input::Key(KeyCode::KeyH)),
        false,
    ),
    (
        Action::Form,
        "next_form",
        "Next Form",
        Some(Input::Key(KeyCode::KeyV)),
        false,
    ),
    (
        Action::SwitchWeapons,
        "switch_weapons",
        "Switch weapons",
        Some(Input::Key(KeyCode::KeyB)),
        false,
    ),
    (
        Action::RightHand,
        "right_hand",
        "Right hand",
        Some(Input::Key(KeyCode::BracketRight)),
        false,
    ),
    (
        Action::LeftHand,
        "left_hand",
        "Left hand",
        Some(Input::Key(KeyCode::BracketLeft)),
        false,
    ),
    (
        Action::Inventory,
        "inventory",
        "Inventory",
        Some(Input::Key(KeyCode::KeyI)),
        false,
    ),
    (Action::Equipment, "equipment", "Equipment", None, false),
    (Action::Character, "character", "Character", None, false),
    (Action::Messages, "messages", "Messages", None, false),
    (
        Action::Journal,
        "journal",
        "Journal",
        Some(Input::Key(KeyCode::KeyJ)),
        false,
    ),
    (
        Action::Map,
        "map",
        "Map",
        Some(Input::Key(KeyCode::KeyM)),
        false,
    ),
    (
        Action::Party,
        "party",
        "Party",
        Some(Input::Key(KeyCode::KeyP)),
        false,
    ),
    (
        Action::Abilities,
        "abilities",
        "Abilities",
        Some(Input::Key(KeyCode::KeyK)),
        false,
    ),
    (
        Action::QuickSave,
        "quick_save",
        "Quick save",
        Some(Input::Key(KeyCode::F5)),
        false,
    ),
    (
        Action::QuickLoad,
        "quick_load",
        "Quick load",
        Some(Input::Key(KeyCode::F9)),
        false,
    ),
    (
        Action::Leader,
        "leader",
        "Switch party leader",
        Some(Input::Key(KeyCode::Tab)),
        false,
    ),
    (
        Action::Solo,
        "solo",
        "Solo mode",
        Some(Input::Key(KeyCode::KeyQ)),
        false,
    ),
    (
        Action::SwitchCombatMode,
        "switch_combat_mode",
        "Switch combat mode",
        Some(Input::Key(KeyCode::F7)),
        false,
    ),
    (
        Action::Follow,
        "follow",
        "Follow the next (watching)",
        Some(Input::Key(KeyCode::KeyN)),
        false,
    ),
    (
        Action::Break,
        "break",
        "Pause",
        Some(Input::Key(KeyCode::KeyZ)),
        false,
    ),
    (
        Action::Ready,
        "ready",
        "Ready to go",
        Some(Input::Key(KeyCode::KeyY)),
        false,
    ),
    (
        Action::View,
        "view",
        "First person",
        Some(Input::Key(KeyCode::F1)),
        false,
    ),
    (
        Action::PhotoMode,
        "photo_mode",
        "Photo mode",
        Some(Input::Key(KeyCode::F2)),
        false,
    ),
    (
        Action::ZoomIn,
        "zoom_in",
        "Camera closer",
        Some(Input::Key(KeyCode::Equal)),
        false,
    ),
    (
        Action::ZoomOut,
        "zoom_out",
        "Camera farther",
        Some(Input::Key(KeyCode::Minus)),
        false,
    ),
    (
        Action::Orbit,
        "orbit",
        "Look around (hold)",
        Some(Input::Key(KeyCode::AltLeft)),
        false,
    ),
    (
        Action::SwapShoulder,
        "swap_shoulder",
        "Swap camera shoulder",
        Some(Input::Key(KeyCode::CapsLock)),
        false,
    ),
    (
        Action::HideInterface,
        "hide_interface",
        "Hide interface",
        None,
        false,
    ),
    (
        Action::LeaveTalk,
        "leave_talk",
        "Leave a conversation",
        Some(Input::Key(KeyCode::KeyL)),
        false,
    ),
    (
        Action::AcceptCall,
        "accept_call",
        "Accept a join request",
        Some(Input::Key(KeyCode::KeyY)),
        false,
    ),
    (
        Action::EndCall,
        "end_call",
        "End a join request",
        Some(Input::Key(KeyCode::KeyN)),
        false,
    ),
    (
        Action::Report,
        "report",
        "Report a bug",
        Some(Input::Key(KeyCode::F12)),
        false,
    ),
    (
        Action::Screenshot,
        "screenshot",
        "Take a screenshot",
        Some(Input::Key(KeyCode::PrintScreen)),
        false,
    ),
    (Action::Console, "console", "Console", None, false),
];

/// Keys a binding may name, by the name the screens and the file use.
const KEYS: [KeyCode; 102] = {
    use KeyCode::*;
    [
        KeyA,
        KeyB,
        KeyC,
        KeyD,
        KeyE,
        KeyF,
        KeyG,
        KeyH,
        KeyI,
        KeyJ,
        KeyK,
        KeyL,
        KeyM,
        KeyN,
        KeyO,
        KeyP,
        KeyQ,
        KeyR,
        KeyS,
        KeyT,
        KeyU,
        KeyV,
        KeyW,
        KeyX,
        KeyY,
        KeyZ,
        Digit0,
        Digit1,
        Digit2,
        Digit3,
        Digit4,
        Digit5,
        Digit6,
        Digit7,
        Digit8,
        Digit9,
        F1,
        F2,
        F3,
        F4,
        F5,
        F6,
        F7,
        F8,
        F9,
        F10,
        F11,
        F12,
        Space,
        Tab,
        Enter,
        Backspace,
        ShiftLeft,
        ShiftRight,
        ControlLeft,
        ControlRight,
        AltLeft,
        AltRight,
        CapsLock,
        BracketLeft,
        BracketRight,
        Comma,
        Period,
        Semicolon,
        Quote,
        Slash,
        Backslash,
        Minus,
        Equal,
        Backquote,
        ArrowUp,
        ArrowDown,
        ArrowLeft,
        ArrowRight,
        Insert,
        Delete,
        Home,
        End,
        PageUp,
        PageDown,
        Numpad0,
        Numpad1,
        Numpad2,
        Numpad3,
        Numpad4,
        Numpad5,
        Numpad6,
        Numpad7,
        Numpad8,
        Numpad9,
        NumpadAdd,
        NumpadSubtract,
        NumpadMultiply,
        NumpadDivide,
        NumpadDecimal,
        NumpadEnter,
        NumLock,
        ScrollLock,
        Pause,
        PrintScreen,
        IntlBackslash,
        ContextMenu,
    ]
};

/// A key's name (`KeyW`).
pub fn key_name(key: KeyCode) -> String {
    format!("{key:?}")
}

/// The key a name names, among those a binding may use.
pub fn key_named(name: &str) -> Option<KeyCode> {
    KEYS.iter().copied().find(|key| key_name(*key) == name)
}

/// What a keyboard-and-mouse binding is on: a key or a mouse button (its
/// side buttons, `Back` and `Forward`, and any further one by number).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Key(KeyCode),
    Mouse(MouseButton),
}

impl Input {
    /// As the settings file keeps it: `KeyW`, `MouseLeft`, `MouseBack`,
    /// `Mouse8`.
    pub fn name(self) -> String {
        match self {
            Input::Key(key) => key_name(key),
            Input::Mouse(MouseButton::Other(n)) => format!("Mouse{n}"),
            Input::Mouse(button) => format!("Mouse{button:?}"),
        }
    }

    /// The input a name names (`Input::name`), among those a binding may
    /// use.
    pub fn named(name: &str) -> Option<Input> {
        if let Some(key) = key_named(name) {
            return Some(Input::Key(key));
        }
        let button = match name.strip_prefix("Mouse")? {
            "Left" => MouseButton::Left,
            "Right" => MouseButton::Right,
            "Middle" => MouseButton::Middle,
            "Back" => MouseButton::Back,
            "Forward" => MouseButton::Forward,
            n => MouseButton::Other(n.parse().ok()?),
        };
        Some(Input::Mouse(button))
    }

    /// Whether the input is down, and whether it went down this frame. A
    /// mouse button reads as up without `mouse`.
    fn state(
        self,
        keys: Option<&ButtonInput<KeyCode>>,
        mouse: Option<&ButtonInput<MouseButton>>,
    ) -> (bool, bool) {
        match self {
            // On macOS, winit reports Caps Lock down as the lock turns on and up
            // as it turns off, so a key bound to it saw only every other
            // press. There each change of the lock is one press of the key,
            // held for that frame only.
            #[cfg(target_os = "macos")]
            Input::Key(KeyCode::CapsLock) => keys.map_or((false, false), |keys| {
                let tapped =
                    keys.just_pressed(KeyCode::CapsLock) || keys.just_released(KeyCode::CapsLock);
                (tapped, tapped)
            }),
            Input::Key(key) => keys.map_or((false, false), |keys| {
                (keys.pressed(key), keys.just_pressed(key))
            }),
            Input::Mouse(button) => mouse.map_or((false, false), |mouse| {
                (mouse.pressed(button), mouse.just_pressed(button))
            }),
        }
    }
}

/// The modifier keys a binding can ask to be held with its key or button.
/// Each is Ctrl, Shift or Alt, and the left and the right key of each count
/// the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods(u8);

/// The keys of each modifier, in the order of `key_mapping::MODIFIERS`.
static MODIFIER_KEYS: std::sync::LazyLock<Vec<[KeyCode; 2]>> = std::sync::LazyLock::new(|| {
    ui::screens::key_mapping::MODIFIERS
        .iter()
        .map(|(_, sides)| sides.map(|side| key_named(side).expect("a modifier key")))
        .collect()
});

impl Mods {
    /// The modifiers held now.
    pub fn held(keys: &ButtonInput<KeyCode>) -> Mods {
        Mods(
            MODIFIER_KEYS
                .iter()
                .enumerate()
                .filter(|(_, sides)| keys.any_pressed(**sides))
                .fold(0, |mods, (bit, _)| mods | 1 << bit),
        )
    }

    /// The names of these modifiers (`Ctrl`, `Shift`, `Alt`), in that order.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        ui::screens::key_mapping::MODIFIERS
            .iter()
            .enumerate()
            .filter(move |(bit, _)| self.0 & 1 << bit != 0)
            .map(|(_, (name, _))| *name)
    }

    /// Whether every modifier of `other` is among these.
    pub(crate) fn covers(self, other: Mods) -> bool {
        self.0 & other.0 == other.0
    }

    /// Builds `Mods` from held Ctrl, Shift, and Alt flags.
    pub(crate) fn from_flags(ctrl: bool, shift: bool, alt: bool) -> Mods {
        Mods(u8::from(ctrl) | (u8::from(shift) << 1) | (u8::from(alt) << 2))
    }
}

/// A keyboard-and-mouse binding: a key or a mouse button, and the modifier
/// keys that must be held with it (none for most bindings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub mods: Mods,
    pub input: Input,
}

impl From<Input> for Binding {
    fn from(input: Input) -> Binding {
        Binding {
            mods: Mods::default(),
            input,
        }
    }
}

impl Binding {
    /// As the settings file keeps it: the modifiers first, each followed by
    /// a plus sign, then the input (`KeyW`, `Shift+MouseRight`,
    /// `Ctrl+Alt+KeyE`).
    pub fn name(self) -> String {
        let mods = self.mods.names().map(|name| format!("{name}+"));
        mods.chain([self.input.name()]).collect()
    }

    /// The binding a name names (`Binding::name`). Each modifier may be
    /// named once, in any order. A modifier key itself (Left Shift) takes no
    /// modifiers.
    pub fn named(name: &str) -> Option<Binding> {
        let mut parts: Vec<&str> = name.split('+').collect();
        let input = Input::named(parts.pop()?)?;
        let mut mods = Mods::default();
        for part in parts {
            let bit = ui::screens::key_mapping::MODIFIERS
                .iter()
                .position(|(name, _)| *name == part)?;
            if mods.0 & 1 << bit != 0 {
                return None;
            }
            mods.0 |= 1 << bit;
        }
        let modifier = |input: Input| {
            MODIFIER_KEYS
                .iter()
                .flatten()
                .any(|key| input == Input::Key(*key))
        };
        (mods == Mods::default() || !modifier(input)).then_some(Binding { mods, input })
    }
}

/// Which key or mouse button does what. An action with no key or mouse
/// button bound has no entry.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct KeyMap(BTreeMap<Action, Binding>);

impl Default for KeyMap {
    fn default() -> KeyMap {
        KeyMap(
            ACTIONS
                .iter()
                .filter_map(|(action, _, _, key, _)| Some((*action, Binding::from((*key)?))))
                .collect(),
        )
    }
}

impl KeyMap {
    /// The defaults, made once: for a system that reads a key with no
    /// settings in place (a headless or scripted run).
    pub fn defaults() -> &'static KeyMap {
        static DEFAULTS: std::sync::LazyLock<KeyMap> = std::sync::LazyLock::new(KeyMap::default);
        &DEFAULTS
    }

    /// The map with `action` on `key` alone (`bar_view`'s probes).
    #[cfg(feature = "probes")]
    pub(crate) fn with_key(mut self, action: Action, key: KeyCode) -> KeyMap {
        self.0.insert(action, Binding::from(Input::Key(key)));
        self
    }

    /// The binding of `action`, if it has one.
    pub fn binding(&self, action: Action) -> Option<Binding> {
        self.0.get(&action).copied()
    }

    /// The key or mouse button bound to `action`, without its modifiers.
    pub fn input(&self, action: Action) -> Option<Input> {
        self.binding(action).map(|binding| binding.input)
    }

    /// The key bound to `action`, if it is a key (not a mouse button).
    pub fn key(&self, action: Action) -> Option<KeyCode> {
        match self.input(action)? {
            Input::Key(key) => Some(key),
            Input::Mouse(_) => None,
        }
    }

    /// Whether `action`'s key went down this frame with its modifiers held.
    /// A binding on a mouse button, and an action with no binding, are never
    /// pressed here.
    pub fn key_pressed(&self, action: Action, keys: &ButtonInput<KeyCode>) -> bool {
        self.binding(action).is_some_and(|binding| {
            matches!(binding.input, Input::Key(_))
                && binding.input.state(Some(keys), None).1
                && Mods::held(keys).covers(binding.mods)
        })
    }

    /// Each action's binding read from the keyboard and, with `mouse`, its
    /// buttons: whether it is held, and whether it went down this frame. A
    /// binding counts while its key or button and all its modifiers are
    /// held. It does not count while another action's binding on the same
    /// key or button, with more modifiers, counts too. So with Shift + Right
    /// mouse bound, Right mouse alone does not also fire.
    /// Every currently bound base key/mouse binding.
    pub fn bindings(&self) -> Vec<Binding> {
        self.0.values().copied().collect()
    }

    pub fn read(
        &self,
        keys: Option<&ButtonInput<KeyCode>>,
        mouse: Option<&ButtonInput<MouseButton>>,
    ) -> Vec<(Action, bool, bool)> {
        self.read_with_extra(keys, mouse, &[])
    }

    /// Like [`KeyMap::read`], also treating `extra` (e.g. active mod bindings)
    /// as candidates for modifier precedence so a mod chord such as `Shift + X`
    /// suppresses a bare base binding on `X`.
    pub fn read_with_extra(
        &self,
        keys: Option<&ButtonInput<KeyCode>>,
        mouse: Option<&ButtonInput<MouseButton>>,
        extra: &[Binding],
    ) -> Vec<(Action, bool, bool)> {
        let held = keys.map_or(Mods::default(), Mods::held);
        let live = |binding: &Binding| {
            let (down, went) = binding.input.state(keys, mouse);
            let on = down && held.covers(binding.mods);
            (on, on && went)
        };
        self.0
            .iter()
            .map(|(action, binding)| {
                let outdone = self.0.values().chain(extra.iter()).any(|other| {
                    other.input == binding.input
                        && other.mods != binding.mods
                        && other.mods.covers(binding.mods)
                        && live(other).0
                });
                let (on, went) = if outdone {
                    (false, false)
                } else {
                    live(binding)
                };
                (*action, on, went)
            })
            .collect()
    }

    /// The binding of `action` as the screens name it (`W`, `1`, `F5`,
    /// `Mouse 5`, `Shift + Right mouse`, a dash for none).
    pub fn shown(&self, action: Action) -> Vec<u8> {
        let name = self.binding(action).map_or_else(String::new, Binding::name);
        ui::screens::key_mapping::key_name(&name).into_bytes()
    }
}

/// The active profile's resolved mod inputs, inserted when a profiled session
/// starts so the controls screen and key sampler see them.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct ActiveModInputs(pub session::mod_hooks::ModInputs);

/// Resolved mod inputs paired with their current keyboard/mouse bindings.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct ModKeyMap {
    pub entries: Vec<(session::mod_hooks::ResolvedModInput, Option<Binding>)>,
}

/// Resolved mod inputs paired with their current gamepad chord bindings.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct ModPadMap {
    pub entries: Vec<(
        session::mod_hooks::ResolvedModInput,
        Option<crate::pad::Chord>,
    )>,
}

impl ModPadMap {
    /// Returns true if `chord` is currently held on `gamepad`.
    pub fn chord_held(chord: crate::pad::Chord, gamepad: &Gamepad) -> bool {
        let mod_ok = chord.modifier.is_none_or(|m| gamepad.pressed(m));
        mod_ok && gamepad.pressed(chord.button)
    }

    /// Returns true if `chord` was just pressed this frame on `gamepad`.
    pub fn chord_just_pressed(chord: crate::pad::Chord, gamepad: &Gamepad) -> bool {
        let mod_ok = chord.modifier.is_none_or(|m| gamepad.pressed(m));
        mod_ok && gamepad.just_pressed(chord.button)
    }
}

impl ModKeyMap {
    /// Reads each bound mod input from the keyboard and optional mouse,
    /// returning `(entry_index, held, just_pressed)` with the same modifier
    /// precedence as [`KeyMap::read`].
    pub fn read(
        &self,
        keys: Option<&ButtonInput<KeyCode>>,
        mouse: Option<&ButtonInput<MouseButton>>,
    ) -> Vec<(usize, bool, bool)> {
        self.read_with_extra(keys, mouse, &[])
    }

    /// Like [`ModKeyMap::read`], also treating `extra` (the base game's
    /// bindings) as candidates for modifier precedence so a base chord such as
    /// `Shift + X` suppresses a bare mod binding on `X`.
    pub fn read_with_extra(
        &self,
        keys: Option<&ButtonInput<KeyCode>>,
        mouse: Option<&ButtonInput<MouseButton>>,
        extra: &[Binding],
    ) -> Vec<(usize, bool, bool)> {
        if self.entries.is_empty() {
            return Vec::new();
        }
        let held = keys.map_or(Mods::default(), Mods::held);
        let live = |binding: &Binding| {
            let (down, went) = binding.input.state(keys, mouse);
            let on = down && held.covers(binding.mods);
            (on, on && went)
        };
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(idx, (_, binding))| {
                let binding = binding.as_ref()?;
                let outdone = self
                    .entries
                    .iter()
                    .filter_map(|(_, b)| b.as_ref())
                    .chain(extra.iter())
                    .any(|other| {
                        other.input == binding.input
                            && other.mods != binding.mods
                            && other.mods.covers(binding.mods)
                            && live(other).0
                    });
                let (on, went) = if outdone {
                    (false, false)
                } else {
                    live(binding)
                };
                Some((idx, on, went))
            })
            .collect()
    }
}

/// Verifies cross-precedence between base [`KeyMap`] and [`ModKeyMap`]: an
/// active mod chord (`Shift + X`) suppresses a bare base binding (`X`), and an
/// active base chord (`Shift + Y`) suppresses a bare mod binding (`Y`).
pub fn check_cross_modifier_precedence() -> Result<(), String> {
    let mut keys = ButtonInput::<KeyCode>::default();
    let shift_x = Binding::named("Shift+KeyX").ok_or("parse Shift+KeyX")?;
    let bare_x = Binding::named("KeyX").ok_or("parse KeyX")?;
    let shift_y = Binding::named("Shift+KeyY").ok_or("parse Shift+KeyY")?;
    let bare_y = Binding::named("KeyY").ok_or("parse KeyY")?;
    let mut key_map = KeyMap::default();
    key_map.0.insert(Action::Use, bare_x);
    key_map.0.insert(Action::Jump, shift_y);
    let mod_keys = ModKeyMap {
        entries: vec![
            (
                session::mod_hooks::ResolvedModInput {
                    mod_id: "m".into(),
                    mod_name: "M".into(),
                    mod_index: 0,
                    input_id: "shift_x".into(),
                    setting_key: "modkey.m.shift_x".into(),
                    name: "Shift X".into(),
                    default_key: None,
                    default_gamepad: None,
                    kind: session::mod_hooks::ResolvedModInputKind::Held { bit: 16 },
                },
                Some(shift_x),
            ),
            (
                session::mod_hooks::ResolvedModInput {
                    mod_id: "m".into(),
                    mod_name: "M".into(),
                    mod_index: 0,
                    input_id: "bare_y".into(),
                    setting_key: "modkey.m.bare_y".into(),
                    name: "Bare Y".into(),
                    default_key: None,
                    default_gamepad: None,
                    kind: session::mod_hooks::ResolvedModInputKind::Held { bit: 17 },
                },
                Some(bare_y),
            ),
        ],
    };
    let mod_bindings: Vec<Binding> = mod_keys.entries.iter().filter_map(|(_, b)| *b).collect();
    let base_bindings = key_map.bindings();

    keys.press(KeyCode::ShiftLeft);
    keys.press(KeyCode::KeyX);
    let base_out = key_map.read_with_extra(Some(&keys), None, &mod_bindings);
    let mod_out = mod_keys.read_with_extra(Some(&keys), None, &base_bindings);
    if base_out.iter().any(|(a, on, _)| *a == Action::Use && *on) {
        return Err("bare base X was not suppressed by active mod Shift+X".into());
    }
    if !mod_out.iter().any(|(i, on, _)| *i == 0 && *on) {
        return Err("mod Shift+X did not fire".into());
    }

    keys.release(KeyCode::KeyX);
    keys.press(KeyCode::KeyY);
    let base_out = key_map.read_with_extra(Some(&keys), None, &mod_bindings);
    let mod_out = mod_keys.read_with_extra(Some(&keys), None, &base_bindings);
    if !base_out.iter().any(|(a, on, _)| *a == Action::Jump && *on) {
        return Err("base Shift+Y did not fire".into());
    }
    if mod_out.iter().any(|(i, on, _)| *i == 1 && *on) {
        return Err("bare mod Y was not suppressed by active base Shift+Y".into());
    }
    Ok(())
}

/// How the mouse turns the view.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct MouseFeel {
    /// Times the default turn.
    pub scale: f32,
    pub invert: bool,
}

impl Default for MouseFeel {
    fn default() -> MouseFeel {
        MouseFeel {
            scale: 1.0,
            invert: false,
        }
    }
}

/// The settings, by key, as kept in the file.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct Settings {
    values: BTreeMap<String, String>,
    path: Option<PathBuf>,
    /// The saber rules held for this run (`HELD_RULES`), until the options
    /// change them.
    held_rules: Option<SaberRules>,
}

/// Each setting the screens change, and its default. KOTOR 2's "Use Small
/// Fonts" (`display.small_fonts`) is among them: KOTOR 2 sets it in its ini
/// file alone, and kjk's Interface page sets it as Text size. The menu's
/// width, whether pictures keep their shape, the text scale, the
/// notifications in the corner and the target block at the top centre are
/// kjk's own Interface settings. The text scale starts at 100%, which is
/// KOTOR 2's own size. Their defaults are what suits kjk's real-time play, where the
/// mouse turns the camera and is not free to click: menus up to 16:9 with
/// pictures kept in shape, notifications that slide in at the corner
/// without pausing the game, and the target block at the top centre with
/// the area name under it. Each can be set back to KOTOR 2's way on the
/// Interface page. The frame rate limit is kjk's own too, on the same page.
/// KOTOR 2 has none, and it starts off. KOTOR 2's feedback options and
/// their defaults are listed by the Feedback page (`ui::feedback::defaults`). A settings file that
/// already holds a value for one keeps it.
/// Which version's graphics defaults a settings file was saved under. A
/// file without it was saved by v0.24.0 or an older version
/// (`retire_v0_24_0_effects`).
const GRAPHICS_REVISION: &str = "display.revision";

/// The defaults v0.24.0 saved for the effects that v0.24.1 turned down.
/// v0.24.0 wrote every setting whenever one changed, so a player who never
/// chose these has them in their file.
const V0_24_0_EFFECTS: [(&str, &str); 5] = [
    ("display.ssr", "full"),
    ("display.volumetrics", "high"),
    ("display.rt_direct", "auto"),
    ("display.rt_gi", "true"),
    ("display.rt_reflections", "true"),
];

const DEFAULTS: [(&str, &str); 90] = [
    ("mouse.sensitivity", "0.50"),
    ("pad.sensitivity", "0.50"),
    (ui::screens::options::ADS_SENSITIVITY, "1"),
    (ui::screens::options::LOOK_CURVE, "nonlinear"),
    ("pad.invert", "false"),
    ("pad.deadzone", "0.13"),
    (ui::screens::options::HOLD_TIME, "200"),
    ("pad.rumble", "true"),
    (ui::screens::options::CROUCH_TOGGLE, "false"),
    ("camera.invert", "false"),
    ("camera.view", "third"),
    ("sound.music", "1.00"),
    ("sound.voice", "1.00"),
    ("sound.effects", "1.00"),
    ("sound.movie", "1.00"),
    ("display.gamma", "0.50"),
    ("display.grass", "true"),
    ("display.mode", "window"),
    ("display.size", ""),
    ("display.vsync", "true"),
    (ui::screens::options::FRAME_LIMIT, "0"),
    ("display.msaa", "4"),
    (ui::screens::options::SHARPENING, "0.35"),
    ("display.frame_gen", "off"),
    ("display.preset", "custom"),
    (GRAPHICS_REVISION, "1"),
    ("display.shadows", "high"),
    ("display.lighting", "classic"),
    ("display.tonemap", "agx"),
    ("display.bloom", "1.00"),
    ("display.exposure_bias", "0.0"),
    ("display.dark_room_light", "0.00"),
    ("display.pbr", "true"),
    ("display.pbr_specular", "1.00"),
    (EFFECTS, "high"),
    (AMBIENT_OCCLUSION, "off"),
    ("display.ao_strength", "1.00"),
    ("display.contact_shadows", "true"),
    ("display.water", "enhanced"),
    ("display.ssr", "off"),
    ("display.ssr_strength", "1.00"),
    ("display.volumetrics", "low"),
    ("display.volumetrics_strength", "1.00"),
    ("display.soft_particles", "true"),
    ("display.rt_direct", "off"),
    ("display.rt_gi", "false"),
    ("display.rt_gi_strength", "1.00"),
    ("display.rt_reflections", "false"),
    ("display.overlay_key", "off"),
    (ANISOTROPY, "16"),
    (CLOTH, "medium"),
    (ui::draw::SmallFonts::SETTING, "auto"),
    (ui::draw::TextScale::SETTING, ui::draw::TextScale::DEFAULT),
    (ui::draw::MenuWidth::SETTING, "16x9"),
    (ui::draw::IMAGE_ASPECT, "true"),
    (ui::draw::CORNER_NOTICES, "true"),
    (ui::draw::TARGET_TOP, "true"),
    (ui::draw::RETICLE_AWAY, "false"),
    (ui::draw::RETICLE_MELEE, "false"),
    (ui::draw::RETICLE_BLASTER, "true"),
    (ui::draw::RETICLE_BLASTER_ADS, "true"),
    (ui::draw::RETICLE_FORCE, "false"),
    (ui::draw::RETICLE_GRENADE, "true"),
    (ui::draw::RETICLE_FIRST_PERSON, "true"),
    (ui::draw::LOW_HEALTH_VIGNETTE, "true"),
    (ui::draw::STIM_EFFECT, "true"),
    (ui::draw::FORCE_VIGNETTE, "true"),
    (ui::draw::INTERACTION_STEPPING, "true"),
    (ui::draw::INTERACT_RETICLE, "true"),
    (ui::draw::ENEMY_RETICLE, "false"),
    (ui::draw::INTERACT_RETICLE_STYLE, "vanilla"),
    (ui::draw::ENEMY_RETICLE_STYLE, "vanilla"),
    (ui::draw::LOCK_RETICLE_STYLE, "dot"),
    (AUTOSAVE, "true"),
    (
        ui::screens::options::CHEATS,
        ui::screens::options::CHEATS_DEFAULT,
    ),
    (COLLISION, "limited"),
    (DAMAGE_PARTY, ui::screens::options::DAMAGE_NORMAL),
    (DAMAGE_ENEMIES, ui::screens::options::DAMAGE_NORMAL),
    (SABER_RULES, "advanced"),
    (STANCE_SETS, "true"),
    (DUEL_BARS, "false"),
    (DUEL_WARNING, "false"),
    (DUEL_SLOW_MOTION, "true"),
    (DISMEMBERMENT, "full"),
    (DISMEMBER_HITSTOP, "true"),
    (CAMERA_SHAKE, "true"),
    (ui::screens::options::JOIN_TALKS, "true"),
    (ui::screens::options::SHOW_REPLIES, "true"),
    (HILT_SINGLE, ""),
    (HILT_DOUBLE, ""),
];

/// The hilts KOTOR's single- and double-bladed lightsabers are drawn with
/// (`weapons::Sabers::with_hilts`): KOTOR's own when empty.
const HILT_SINGLE: &str = "saber.hilt.single";
const HILT_DOUBLE: &str = "saber.hilt.double";
/// The camera's options page (`camera_tune`): its Default puts every camera
/// setting back.
pub(crate) const CAMERA_PAGE: &str = "options_camera";
/// The default camera's page: its Default puts the default camera back.
pub(crate) const DEFAULT_CAMERA_PAGE: &str = "options_camera_default";
/// The melee camera's page: its Default puts the melee camera back.
pub(crate) const MELEE_CAMERA_PAGE: &str = "options_camera_melee";
/// The guns' camera page: its Default puts their camera back.
pub(crate) const GUN_CAMERA_PAGE: &str = "options_camera_guns";

/// The key of Effects Quality (`effects_quality`).
const EFFECTS: &str = "display.effects";

/// The key of Ambient Occlusion (`ambient_occlusion`).
const AMBIENT_OCCLUSION: &str = "display.ambient_occlusion";

/// The key of Anisotropic Filtering (`scene::set_anisotropy`).
const ANISOTROPY: &str = ui::screens::options::ANISOTROPY_KEY;
/// The key of Cloth physics (`loose_parts::ClothPhysics`).
const CLOTH: &str = "display.cloth";

/// The key of Autosave (saving on each module entered, `sim_host::autosave`).
pub(crate) const AUTOSAVE: &str = "game.autosave";

/// The key of Collision (`session::Collision`): how freely characters may
/// climb the world. A session keeps the collision it started with.
pub(crate) const COLLISION: &str = ui::screens::options::COLLISION;

/// The keys of Damage taken by party and Damage taken by enemies
/// (`sim::combat::damage::Taken`), in percent.
const DAMAGE_PARTY: &str = ui::screens::options::DAMAGE_PARTY;
const DAMAGE_ENEMIES: &str = ui::screens::options::DAMAGE_ENEMIES;

/// The keys of the duel options (`DuelOptions`).
const SABER_RULES: &str = "game.saber_rules";
/// The key that the screens' copy of the settings sets to `true` while the
/// run holds saber rules from the command line (`values_shown`). The game
/// never saves it.
pub const SABER_RULES_HELD: &str = "game.saber_rules_held";
const DUEL_BARS: &str = "game.duel_bars";
const DUEL_WARNING: &str = "game.duel_warning";
const DUEL_SLOW_MOTION: &str = "game.duel_slow_motion";
const DISMEMBERMENT: &str = "game.dismemberment";
const DISMEMBER_HITSTOP: &str = "game.dismember_hitstop";
const CAMERA_SHAKE: &str = "game.camera_shake";

/// How often slashing killing blows dismember enemies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DismemberMode {
    Off,
    Classic,
    #[default]
    Full,
}

impl DismemberMode {
    pub fn named(value: &str) -> Self {
        match value {
            "off" => Self::Off,
            "classic" => Self::Classic,
            _ => Self::Full,
        }
    }
}
/// Whether characters use Movie Duels' stances and guards
/// (`stance_sets::wanted`): `true` or `false`, true while unset.
pub(crate) const STANCE_SETS: &str = "game.stance_sets";

/// Whether a session played here chooses targeted blocks, by
/// `KJK_TARGETED_BLOCKS` alone (`Settings::targeted_blocks`). A headless
/// run, which has no settings, reads it here too.
pub(crate) fn targeted_blocks_from_env() -> bool {
    targeted_blocks_by(std::env::var_os("KJK_TARGETED_BLOCKS").as_deref())
}

/// `targeted_blocks_from_env` with `env` the value of
/// `KJK_TARGETED_BLOCKS`, if it is set. Only the value 1 turns targeted
/// blocks on.
fn targeted_blocks_by(env: Option<&std::ffi::OsStr>) -> bool {
    env.is_some_and(|value| value == "1")
}

/// The saber rules `kjk play --saber-rules` (or `kjk host`) holds for its
/// run over the setting, unsaved, until the options change it.
static HELD_RULES: std::sync::OnceLock<SaberRules> = std::sync::OnceLock::new();

/// Holds `rules` for this run over the setting (`HELD_RULES`); before the
/// settings are first read.
pub fn hold_saber_rules(rules: SaberRules) {
    let _ = HELD_RULES.set(rules);
}

/// Whether Movie Duels is installed beside Jedi Academy with its
/// characters' skeletons and its hilts (`movie_duels_found`). Its stances
/// and some of its hilts are offered only then. The Advanced rules need
/// none of its files.
pub fn movie_duels() -> bool {
    movie_duels_found() == vfs::MovieDuels::Installed
}

/// How much of Movie Duels is installed beside Jedi Academy
/// (`vfs::Install::movie_duels_found`), looked for once a run.
pub fn movie_duels_found() -> vfs::MovieDuels {
    static FOUND: std::sync::OnceLock<vfs::MovieDuels> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| {
        crate::discover()
            .get(vfs::Game::JediAcademy)
            .map_or(vfs::MovieDuels::Absent, vfs::Install::movie_duels_found)
    })
}

/// The duel options as the settings have them: the rules a session played
/// here plays by, and how the duel modes show (`duel_view`, `sim_host`).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DuelOptions {
    pub rules: SaberRules,
    /// Whether a session played here chooses targeted blocks
    /// (`SimWorld::targeted`).
    pub targeted: bool,
    /// The Stamina bar over saber users' heads.
    pub bars: bool,
    /// A character whose swing cannot be blocked drawn red.
    pub warning: bool,
    /// A perfect block slows the world for a moment (alone only).
    pub slow_motion: bool,
    /// How often slashing killing blows slice enemies along the swing plane.
    pub dismemberment: DismemberMode,
    /// Brief impact hit-stop on dramatic dismemberments (alone only).
    pub dismember_hitstop: bool,
    /// Camera impact shakes on perfect blocks and dismemberments.
    pub camera_shake: bool,
}

/// Fixes the collision of the session about to start (`session::collision`)
/// as the options have it now. A joined player takes the host's instead
/// (`net_join`).
pub fn fix_session_collision() {
    session::set_collision(Settings::read().collision());
}

/// Each part of the mix and the setting of its slider.
const VOLUMES: [(Bus, &str); 4] = [
    (Bus::Music, "sound.music"),
    (Bus::Voice, "sound.voice"),
    (Bus::Effects, "sound.effects"),
    (Bus::Movie, "sound.movie"),
];

/// The key of this install's host id (`Settings::host_id`).
pub(crate) const HOST_ID: &str = "host.id";

/// The key of the layout of the key bindings a file was saved with, and
/// the layout now: 2 moved the medpac, stim and shield to the number row,
/// H holstering; 3 made the attacks bindings of their own, the mouse's
/// reversed buttons (`mouse.reverse`) becoming theirs swapped; 4 put the
/// action bar's slots on the number row and the power wheel on F in place
/// of the item and power keys (`RETIRED`), which moved the hands and the
/// next feat attack. Layout 5 moved the controller's chords (`PAD_MOVED`)
/// and made LB the only layer button, with the action bar's slots on it.
/// Layout 6 added the action bar's slots 7 to 10 on the keys 7, 8, 9 and 0
/// (`ADDED_SLOTS`). Layout 7 added Aim (`aim_on_alt`, `ADDED_7`). Layout 8
/// made Feat attack and Saber throw and kata one action (`one_alt_feat`).
/// Layout 9 added Swap to previous interaction and Swap to next interaction
/// (`ADDED_9`), on the comma and the period and on the D-pad's left and
/// right, which had turned the target's interaction without a binding.
/// Layout 10 added Lock-On (`ADDED_10`), on the middle mouse button and the
/// right stick's click. Swap camera shoulder lost the middle mouse button,
/// and Saber style and the camera's orbit lost the right stick's click. All
/// three have no default binding now. Layout 11 takes those buttons for
/// Lock-On in a file that layout 10 left with Lock-On unbound, because the
/// three still held them (`lock_on_buttons`). Layout 12 gave those three new defaults
/// (`ADDED_12`): Swap camera shoulder on the left Ctrl, and on the
/// controller the camera's orbit on LB with the D-pad's left and Saber
/// style on LB with its right. A file that leaves one unbound takes it,
/// unless another action holds it there. Layout 13 split Crouch in two: Crouch (hold)
/// on the left Ctrl and Crouch (toggle) on C, where Crouch was, with Swap
/// camera shoulder moved to Caps Lock to free the left Ctrl (`ADDED_13`). Layout 14
/// put the controller's stick dead zone in whole percents, 0% to 100%, the
/// old Medium (15%, the default then) on the new default, 13%
/// (`dead_zone_percent`). It put the ADS look speed in whole percents
/// too, 0% to 150% (`ads_percent`). And it moved Camera Follow from Loose, its
/// default then, to Tight.
/// Layout 15 gave LB with the D-pad's right to Kick, as `main` binds it,
/// and moved Saber style off it onto the camera's orbit chord, LB with the
/// D-pad's left, which the two share (`ADDED_15`).
/// Layout 16 gave the controller held chords (`pad::Chord::held`): the
/// power wheel moved to RB held, Lock-On from the right stick's click to RB
/// clicked, and Saber style off the orbit's chord back to the right stick's
/// click (`ADDED_16`). The orbit stays on LB with the D-pad's left.
const KEY_LAYOUT: (&str, &str) = ("keys.layout", "16");

/// The controller chords layout 16 moved, each with the default it had
/// before, in the order they move: the power wheel frees RB clicked for
/// Lock-On, and Lock-On frees the right stick's click for Saber style.
const ADDED_16: [(&str, &str); 3] = [
    ("wheel", "RightTrigger"),
    ("lock_on", "RightThumb"),
    ("saber_style", "LB+DPadLeft"),
];

/// The settings' names of the actions layout 9 added.
const ADDED_9: [&str; 2] = ["previous_interaction", "next_interaction"];

/// The settings' names of the actions layout 10 added.
const ADDED_10: [&str; 1] = ["lock_on"];

/// The actions layout 12 gave a default binding, which layout 10 had left
/// with none: each with the devices it gained one on.
const ADDED_12: [(&str, &[&str]); 3] = [
    ("swap_shoulder", &["key."]),
    ("orbit", &["pad."]),
    ("saber_style", &["pad."]),
];

/// The keys layout 13 moved, each with the default it had before: Swap
/// camera shoulder off the left Ctrl, Crouch (hold) off C, and Crouch
/// (toggle), new, on C.
const ADDED_13: [(&str, &str); 3] = [
    ("swap_shoulder", "ControlLeft"),
    ("crouch", "KeyC"),
    ("crouch_toggle", ""),
];

/// The controller chords layout 15 moved, each with the default it had
/// before: Saber style off LB with the D-pad's right, and Kick, which had
/// no chord in older files, onto it.
const ADDED_15: [(&str, &str); 2] = [("saber_style", "LB+DPadRight"), ("kick", UNBOUND)];

/// The settings' names of the action bar slots that layout 6 added.
const ADDED_SLOTS: [&str; 4] = ["bar_7", "bar_8", "bar_9", "bar_10"];

/// The settings' names of the actions layout 7 added.
const ADDED_7: [&str; 1] = ["aim"];

/// The settings' names of the action that layout 8 kept and of the action it
/// merged into that one: saber throw and kata, and the feat attack.
const MERGED_8: (&str, &str) = ("duel_alt_attack", "feat_attack");

/// The chords layout 5 moved, each by its old default. LB alone blocks and
/// RB alone opens the power wheel. LB with A, B, X and Y uses the first four
/// bar slots, which were on RB. The D-pad's up alone is the next feat attack
/// and its down alone draws or holsters the weapon. LB with the D-pad's up
/// switches weapons, and LB with its down opens the security screen.
const PAD_MOVED: [(&str, &str); 10] = [
    ("pad.wheel", "DPadUp"),
    ("pad.block", "LB+RightTrigger2"),
    ("pad.bar_1", "RB+South"),
    ("pad.bar_2", "RB+East"),
    ("pad.bar_3", "RB+West"),
    ("pad.bar_4", "RB+North"),
    ("pad.holster", "LB+South"),
    ("pad.security", "LB+West"),
    ("pad.switch_weapons", "LB+North"),
    ("pad.next_feat", "LB+DPadUp"),
];

/// The bindings layout 4 moved, by their old default: a file of an older
/// layout still on one gets the new default.
const MOVED: [(&str, &str); 4] = [
    ("key.right_hand", "Digit1"),
    ("key.left_hand", "Digit2"),
    ("key.next_feat", "Digit6"),
    ("pad.next_feat", "LB+RightTrigger"),
];

/// The settings' names of the actions whose default layout 4 set: the
/// action bar's, which it added, and those it moved (`MOVED`).
const PLACED: [&str; 11] = [
    "bar_1",
    "bar_2",
    "bar_3",
    "bar_4",
    "bar_5",
    "bar_6",
    "wheel",
    "bar_setup",
    "right_hand",
    "left_hand",
    "next_feat",
];

/// The settings' names of the actions layout 4 removed: the selected power
/// and the keys that chose it, and the item keys.
const RETIRED: [&str; 8] = [
    "power",
    "next_power",
    "previous_power",
    "medpac",
    "stim",
    "shield",
    "grenade",
    "lay_mine",
];

/// The pages a reset of `page` resets. "options_graphics" names the
/// graphics menu as one page, as it was before it had tabs, and resets all
/// three of them.
fn reset_pages(page: &str) -> Vec<&str> {
    match page {
        "options_graphics" => vec![
            "options_graphics_display",
            "options_graphics_quality",
            "options_graphics_lighting",
        ],
        page => vec![page],
    }
}

/// Every page `page_keys` names, for the probe that resets each
/// (`page_resets_probe`). A page added to `page_keys` belongs here too.
#[cfg(feature = "probes")]
const RESET_PAGES: [&str; 15] = [
    "options_gameplay",
    "options_sabers",
    "options_mouse",
    "options_controller",
    "options_aim_assist",
    "options_aim_hip",
    "options_aim_ads",
    "options_sound",
    "options_graphics_display",
    "options_graphics_quality",
    "options_graphics_lighting",
    "options_interface",
    "options_health_fx",
    "options_reticle",
    "display",
];

/// What a page's Default button puts back.
fn page_keys(page: &str) -> &'static [&'static str] {
    match page {
        "options_gameplay" => &[AUTOSAVE, COLLISION],
        "options_sabers" => &[
            SABER_RULES,
            DUEL_BARS,
            DUEL_WARNING,
            DUEL_SLOW_MOTION,
            DISMEMBERMENT,
            DISMEMBER_HITSTOP,
            CAMERA_SHAKE,
            HILT_SINGLE,
            HILT_DOUBLE,
            STANCE_SETS,
            DAMAGE_PARTY,
            DAMAGE_ENEMIES,
            ui::screens::options::JOIN_TALKS,
        ],
        "options_mouse" => &["mouse.sensitivity", "camera.invert"],
        "options_controller" => &[
            "pad.sensitivity",
            ui::screens::options::ADS_SENSITIVITY,
            ui::screens::options::LOOK_CURVE,
            "pad.invert",
            "pad.deadzone",
            ui::screens::options::HOLD_TIME,
            "pad.rumble",
            ui::screens::options::CROUCH_TOGGLE,
            crate::aim_assist::ON,
        ],
        "options_aim_assist" => &crate::aim_assist::TUNING_KEYS,
        "options_aim_hip" => &crate::aim_assist::HIP_KEYS,
        "options_aim_ads" => &crate::aim_assist::ADS_KEYS,
        "options_sound" => &["sound.music", "sound.voice", "sound.effects", "sound.movie"],
        // The graphics menu's tabs (`ui::screens::graphics`). The window's
        // mode and size are kept, as the Display tab only applies them.
        "options_graphics_display" => &[
            "display.vsync",
            ui::screens::options::FRAME_LIMIT,
            "display.gamma",
            "display.overlay_key",
        ],
        "options_graphics_quality" => &[
            "display.preset",
            "display.lighting",
            "display.msaa",
            ui::screens::options::SHARPENING,
            "display.frame_gen",
            "display.shadows",
            AMBIENT_OCCLUSION,
            "display.ao_strength",
            EFFECTS,
            "display.grass",
            ANISOTROPY,
            CLOTH,
        ],
        "options_graphics_lighting" => &[
            "display.tonemap",
            "display.bloom",
            "display.exposure_bias",
            "display.dark_room_light",
            "display.pbr",
            "display.pbr_specular",
            "display.water",
            "display.ssr",
            "display.ssr_strength",
            "display.contact_shadows",
            "display.volumetrics",
            "display.volumetrics_strength",
            "display.soft_particles",
            "display.rt_direct",
            "display.rt_gi",
            "display.rt_gi_strength",
            "display.rt_reflections",
        ],
        "options_interface" => &[
            ui::draw::MenuWidth::SETTING,
            ui::draw::IMAGE_ASPECT,
            ui::draw::SmallFonts::SETTING,
            ui::draw::TextScale::SETTING,
            ui::draw::CORNER_NOTICES,
            ui::draw::TARGET_TOP,
        ],
        "options_health_fx" => &[
            ui::draw::LOW_HEALTH_VIGNETTE,
            ui::draw::STIM_EFFECT,
            ui::draw::FORCE_VIGNETTE,
        ],
        "options_reticle" => &[
            ui::draw::INTERACTION_STEPPING,
            ui::draw::INTERACT_RETICLE,
            ui::draw::INTERACT_RETICLE_STYLE,
            ui::draw::ENEMY_RETICLE,
            ui::draw::ENEMY_RETICLE_STYLE,
            ui::draw::LOCK_RETICLE_STYLE,
            ui::draw::RETICLE_AWAY,
            ui::draw::RETICLE_MELEE,
            ui::draw::RETICLE_BLASTER,
            ui::draw::RETICLE_BLASTER_ADS,
            ui::draw::RETICLE_FORCE,
            ui::draw::RETICLE_GRENADE,
            ui::draw::RETICLE_FIRST_PERSON,
        ],
        // The window's mode and size alone: a start that did not get going
        // with them (`display::recover`), `kjk --reset-display`.
        "display" => &["display.mode", "display.size"],
        _ => &[],
    }
}

/// The setting holding the folder the player chose for `game` (`setup`).
pub(crate) fn install_key(game: vfs::Game) -> String {
    format!("install.{}", game.key())
}

/// The setting naming Jedi Academy's mod folder (`MD`), the variable
/// `KJK_JA_MOD`'s stand-in (`chosen_installs`).
pub(crate) const JA_MOD: &str = "ja.mod";

/// The settings file's values alone, as kept (no defaults); nothing when
/// it does not read. What loading reads before any app (`discover`, the
/// view's options), saving nothing.
pub(crate) fn stored() -> BTreeMap<String, String> {
    file()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<BTreeMap<String, String>>(&text).ok())
        .unwrap_or_else(BTreeMap::new)
}

/// The folders the player chose for the games, by their variables' names
/// (`KJK_KOTOR1`, …), and Jedi Academy's mod folder (`ja.mod`, as
/// `KJK_JA_MOD`), read from the settings file alone: `discover` reads them
/// before any app, and saves nothing.
pub fn chosen_installs() -> std::collections::HashMap<String, String> {
    let values = stored();
    let installs = vfs::Game::ALL
        .into_iter()
        .map(|game| (install_key(game), game.env_var()));
    installs
        .chain([(JA_MOD.to_string(), vfs::JA_MOD_VAR)])
        .filter_map(|(key, var)| Some((var.to_string(), values.get(&key)?.clone())))
        .collect()
}

/// The folder for this program's settings: the platform's own place.
pub(crate) fn folder() -> Option<PathBuf> {
    store::kjk_folder(|name| std::env::var(name).ok())
}

/// The settings' file: the folder's `settings.json`, or the one
/// `KJK_SETTINGS` names (scripted runs, tests).
pub(crate) fn file() -> Option<PathBuf> {
    std::env::var_os("KJK_SETTINGS")
        .map(PathBuf::from)
        .or_else(|| folder().map(|folder| folder.join("settings.json")))
}

/// The key whose value, a JSON map of settings, sets each of them as it
/// is, with no preset bundling or naming. Undo in the "Keep these
/// settings?" box puts the settings back with it (`graphics_guard`).
pub const RESTORE: &str = "restore";

/// The key that holds, while the "Keep these settings?" box asks, each
/// setting its Undo would put back, with the value to put back and the
/// value the box asks about. A start that finds it puts back each setting
/// that still holds the value asked about, so a game killed while the box
/// asked does not keep a change the player never kept (`graphics_guard`).
/// A setting changed since, by an older build that kept the note, stays.
pub const UNDO_ON_START: &str = "display.undo_on_start";

/// Graphics keys managed by `display.preset`; changing any of them manually
/// flips `display.preset` to `"custom"`.
const BUNDLED_GRAPHICS_KEYS: [&str; 17] = [
    "display.msaa",
    "display.lighting",
    "display.bloom",
    "display.pbr",
    "display.shadows",
    "display.contact_shadows",
    AMBIENT_OCCLUSION,
    "display.rt_direct",
    "display.rt_gi",
    "display.rt_reflections",
    "display.water",
    "display.ssr",
    "display.volumetrics",
    "display.soft_particles",
    EFFECTS,
    "display.grass",
    ANISOTROPY,
];

/// Puts back in `read` the settings a "Keep these settings?" box left
/// unanswered when the game stopped (`UNDO_ON_START`). Returns whether it
/// changed `read`.
fn undo_unkept(read: &mut BTreeMap<String, String>) -> bool {
    let Some(values) = read.remove(UNDO_ON_START) else {
        return false;
    };
    match serde_json::from_str::<BTreeMap<String, (String, String)>>(&values) {
        Ok(note) => {
            for (key, (back, asked)) in note {
                if read.get(&key) == Some(&asked) {
                    read.insert(key, back);
                }
            }
        }
        Err(error) => warn!("{UNDO_ON_START}: {error}"),
    }
    true
}

impl Settings {
    fn default_values() -> BTreeMap<String, String> {
        let mut values: BTreeMap<String, String> = DEFAULTS
            .iter()
            .copied()
            .chain(camera_tune::defaults())
            .chain(crate::aim_assist::DEFAULTS)
            .chain(ui::feedback::defaults())
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        for (_, name, _, key, _) in ACTIONS {
            let key = key.map_or_else(|| UNBOUND.to_string(), Input::name);
            values.insert(format!("key.{name}"), key);
        }
        values.insert(KEY_LAYOUT.0.into(), KEY_LAYOUT.1.into());
        values
    }

    /// The defaults alone: no file, no path, nothing saved.
    pub fn defaults() -> Settings {
        Settings {
            values: Settings::default_values(),
            path: None,
            held_rules: HELD_RULES.get().copied(),
        }
    }

    /// The settings in the user's file, over the defaults. A file that does
    /// not read gives the defaults and a warning, and is kept aside as
    /// `settings.json.bad` (`store::set_aside`). A file with no host id gets
    /// one, made at random and saved.
    pub fn load() -> Settings {
        Settings::load_from(file())
    }

    /// `load` from the file at `path` (none: the defaults, kept nowhere).
    pub fn load_from(path: Option<PathBuf>) -> Settings {
        let mut settings = Settings::defaults();
        let mut changed = false;
        if let Some(path) = &path
            && let Ok(bytes) = std::fs::read(path)
        {
            match serde_json::from_slice::<BTreeMap<String, String>>(&bytes) {
                Ok(mut read) => {
                    // First, so that moving bindings onto the current layout
                    // never sees them and moves no other binding off them.
                    changed = pad_unshown(&mut read);
                    changed |= undo_unkept(&mut read)
                        | relayout(&mut read)
                        | retire_mda(&mut read, movie_duels_found() != vfs::MovieDuels::Absent)
                        | block_on_alt(&mut read);
                    changed |= one_shadow_setting(&mut read)
                        | retire_duel_stances(&mut read)
                        | migrate_ambient_occlusion(&mut read)
                        | retire_v0_24_0_effects(&mut read)
                        | retire_coop_unpause(&mut read);
                    changed |= camera_tune::retire_same(&mut read);
                    settings.values.extend(read);
                    changed |= settings.refresh_preset();
                    settings.name_aim_preset();
                }
                // The file is kept aside for the player, and the defaults
                // are saved in its place below (they have no host id).
                Err(error) => match store::set_aside(path) {
                    Ok(aside) => warn!(
                        "{}: {error}; the defaults stand, and the file was kept as {}",
                        path.display(),
                        aside.display()
                    ),
                    Err(why) => warn!(
                        "{}: {error}; the defaults stand, and the file could not be kept aside: {why}",
                        path.display()
                    ),
                },
            }
        }
        settings.path = path;
        if !settings.values.contains_key(HOST_ID) {
            let key = crate::solo::random_key();
            let id = key[..8].iter().map(|byte| format!("{byte:02x}")).collect();
            settings.values.insert(HOST_ID.into(), id);
            changed = true;
        }
        if changed {
            settings.save();
        }
        settings
    }

    /// The file the settings are kept in, if any.
    pub(crate) fn path(&self) -> Option<&std::path::Path> {
        self.path.as_deref()
    }

    /// Every value set, by key.
    pub fn values(&self) -> &BTreeMap<String, String> {
        &self.values
    }

    /// The value set for `key`, if any.
    pub fn value(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    /// This install's host id: its players' copies of its saves say it,
    /// telling them from another host's (`saves::copies::Received::host`).
    pub fn host_id(&self) -> &str {
        self.values.get(HOST_ID).map_or("", String::as_str)
    }

    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        // Written whole beside its place and renamed into it: a program
        // that stops while writing leaves the old settings, not half of them.
        let text = serde_json::to_string_pretty(&self.values).expect("strings serialize");
        if let Err(error) = store::write_atomically(path, text.as_bytes()) {
            warn!("{}: {error}", path.display());
        }
    }

    /// An aim assist preset the file names that no longer exists (Halo,
    /// taken out) is named again by what its values match, Custom when
    /// none. Only the values read change: the file is kept as saved until
    /// the player next changes a setting.
    fn name_aim_preset(&mut self) {
        let known = self.value(crate::aim_assist::PRESET).is_none_or(|name| {
            name == "custom" || crate::aim_assist::preset_values(name).is_some()
        });
        if !known {
            let preset = crate::aim_assist::preset_named(|name| self.value(name));
            self.values
                .insert(crate::aim_assist::PRESET.into(), preset.into());
        }
    }

    /// Sets a saved Classic, Low, Medium or High preset's settings as this
    /// version bundles them. v0.24.1 lowered Medium's and High's reflections
    /// and volumetrics, and a file saved under v0.24.0 still held the old
    /// values under the preset's name. The lighting and the anti-aliasing
    /// stay as saved. Ultra is left alone: its bundle depends on the graphics
    /// card, which is not known yet when the file loads. Whether a setting
    /// changed.
    fn refresh_preset(&mut self) -> bool {
        let Some(preset) = self.value("display.preset").map(str::to_owned) else {
            return false;
        };
        if !matches!(preset.as_str(), "classic" | "low" | "medium" | "high") {
            return false;
        }
        let saved = self.values.clone();
        self.apply_graphics_preset(&preset);
        for key in ["display.lighting", "display.msaa"] {
            if let Some(value) = saved.get(key) {
                self.values.insert(key.into(), value.clone());
            }
        }
        self.values != saved
    }

    /// Whether each of `keys` the preset bundles still holds the preset's
    /// value. Custom holds whatever they hold.
    fn preset_holds(&self, keys: &[&str]) -> bool {
        let mut preset = Settings {
            values: self.values.clone(),
            path: None,
            held_rules: None,
        };
        let named = self.value("display.preset").unwrap_or("custom");
        !preset.apply_graphics_preset(named)
            || (keys.iter())
                .filter(|key| BUNDLED_GRAPHICS_KEYS.contains(key))
                .all(|key| preset.value(key) == self.value(key))
    }

    /// Applies a curated graphics preset (`classic`, `low`, `medium`, `high`,
    /// `ultra`); `"custom"` changes nothing else.
    ///
    /// Ultra traces rays only where the card can. On any other card it sets
    /// Shadows to High and leaves the ray-traced effects off, as High does.
    /// Medium, High and Ultra turn on ambient occlusion, which runs only under
    /// a temporal anti-aliasing mode, so they set TAA unless the player has
    /// already chosen a temporal mode. Classic and Low turn on nothing that
    /// needs one, so they keep the player's anti-aliasing.
    fn apply_graphics_preset(&mut self, preset: &str) -> bool {
        let rays = crate::ray_structures::available();
        let (ultra_shadows, ultra_rt_direct, ultra_rt) = if rays {
            ("ultra", "auto", "true")
        } else {
            ("high", "off", "false")
        };
        let enhanced_lighting = if self.lightmaps_picked() || crate::lighting_bakes::next_area() {
            crate::lighting_bakes::SETTING_VALUE
        } else {
            "enhanced"
        };
        let bundle: [(&str, &str); 16] = match preset {
            "classic" => [
                ("display.lighting", "classic"),
                ("display.bloom", "1.00"),
                ("display.pbr", "true"),
                ("display.shadows", "high"),
                ("display.contact_shadows", "true"),
                (AMBIENT_OCCLUSION, "off"),
                ("display.rt_direct", "off"),
                ("display.rt_gi", "false"),
                ("display.rt_reflections", "false"),
                ("display.water", "classic"),
                ("display.ssr", "off"),
                ("display.volumetrics", "off"),
                ("display.soft_particles", "true"),
                (EFFECTS, "high"),
                ("display.grass", "true"),
                (ANISOTROPY, "16"),
            ],
            "low" => [
                ("display.lighting", enhanced_lighting),
                ("display.bloom", "1.00"),
                ("display.pbr", "false"),
                ("display.shadows", "low"),
                ("display.contact_shadows", "false"),
                (AMBIENT_OCCLUSION, "off"),
                ("display.rt_direct", "off"),
                ("display.rt_gi", "false"),
                ("display.rt_reflections", "false"),
                ("display.water", "classic"),
                ("display.ssr", "off"),
                ("display.volumetrics", "off"),
                ("display.soft_particles", "false"),
                (EFFECTS, "low"),
                ("display.grass", "true"),
                (ANISOTROPY, "8"),
            ],
            "medium" => [
                ("display.lighting", enhanced_lighting),
                ("display.bloom", "1.00"),
                ("display.pbr", "true"),
                ("display.shadows", "high"),
                ("display.contact_shadows", "true"),
                (AMBIENT_OCCLUSION, "medium"),
                ("display.rt_direct", "off"),
                ("display.rt_gi", "false"),
                ("display.rt_reflections", "false"),
                ("display.water", "enhanced"),
                ("display.ssr", "off"),
                ("display.volumetrics", "low"),
                ("display.soft_particles", "true"),
                (EFFECTS, "high"),
                ("display.grass", "true"),
                (ANISOTROPY, "16"),
            ],
            "high" => [
                ("display.lighting", enhanced_lighting),
                ("display.bloom", "1.00"),
                ("display.pbr", "true"),
                ("display.shadows", "high"),
                ("display.contact_shadows", "true"),
                (AMBIENT_OCCLUSION, "high"),
                ("display.rt_direct", "off"),
                ("display.rt_gi", "false"),
                ("display.rt_reflections", "false"),
                ("display.water", "enhanced"),
                ("display.ssr", "half"),
                ("display.volumetrics", "low"),
                ("display.soft_particles", "true"),
                (EFFECTS, "high"),
                ("display.grass", "true"),
                (ANISOTROPY, "16"),
            ],
            "ultra" => [
                ("display.lighting", enhanced_lighting),
                ("display.bloom", "1.00"),
                ("display.pbr", "true"),
                ("display.shadows", ultra_shadows),
                ("display.contact_shadows", "true"),
                (AMBIENT_OCCLUSION, "high"),
                ("display.rt_direct", ultra_rt_direct),
                ("display.rt_gi", ultra_rt),
                ("display.rt_reflections", ultra_rt),
                ("display.water", "enhanced"),
                ("display.ssr", "full"),
                ("display.volumetrics", "high"),
                ("display.soft_particles", "true"),
                (EFFECTS, "high"),
                ("display.grass", "true"),
                (ANISOTROPY, "16"),
            ],
            _ => return false,
        };
        for (name, val) in bundle {
            self.values.insert(name.into(), val.into());
        }
        let antialias = crate::temporal::Antialias::named(self.value("display.msaa").unwrap_or(""));
        if !matches!(preset, "classic" | "low") && !antialias.temporal() {
            let taa = crate::temporal::Antialias::Taa.name();
            self.values.insert("display.msaa".into(), taa.into());
        }
        true
    }

    /// `key` set to `value`; `reset` puts a page's settings (or `keys`, or
    /// the pad's chords, `pad`) back. Keys must name a key a binding may
    /// use, chords a chord (or `none`).
    pub fn apply(&mut self, key: &str, value: &str) {
        // The controller binds no Crouch (toggle) (`PAD_UNSHOWN`).
        if pad_action(key).is_some_and(|action| PAD_UNSHOWN.contains(&action)) {
            warn!("{key}: the controller has one Crouch, which Toggle crouch makes toggle");
            return;
        }
        // A chord on an unbound chord modifier (`none+South`, as a swap in
        // the key mapping moves one) is kept on the button the modifier was.
        let kept;
        let value = match value.strip_prefix(UNBOUND_MODIFIER_PREFIX) {
            Some(button) if pad_action(key).is_some() => {
                let Some(chord) = crate::pad::Chord::named(button) else {
                    warn!("{value}: not a chord a binding may use");
                    return;
                };
                kept = crate::pad::Chord {
                    modifier: Some(self.modifier_button()),
                    ..chord
                }
                .name();
                kept.as_str()
            }
            _ => value,
        };
        if key == UNDO_ON_START {
            if value.is_empty() {
                self.values.remove(key);
            } else {
                self.values.insert(key.into(), value.into());
            }
            self.save();
            return;
        }
        if key == RESTORE {
            match serde_json::from_str::<BTreeMap<String, String>>(value) {
                Ok(values) => {
                    let (graphics, other): (BTreeMap<_, _>, BTreeMap<_, _>) =
                        values.into_iter().partition(|(key, _)| {
                            ui::screens::graphics::keys().any(|known| known == key)
                        });
                    if !other.is_empty() {
                        warn!("{RESTORE}: {:?} are not graphics settings", other.keys());
                    }
                    self.values.extend(graphics);
                    self.save();
                }
                Err(error) => warn!("{RESTORE}: {error}"),
            }
            return;
        }
        if key == "display.preset" {
            if self.apply_graphics_preset(value) || value == "custom" {
                self.values.insert(key.into(), value.into());
                self.save();
            }
            return;
        }
        // Aim assist's preset sets its tuning (Custom moves none); a tuning
        // value changed names the preset it matches again.
        if key == crate::aim_assist::PRESET {
            for (name, set) in crate::aim_assist::preset_values(value)
                .into_iter()
                .flatten()
            {
                self.values.insert(name.into(), set.into());
            }
            self.values.insert(key.into(), value.into());
            self.save();
            return;
        }
        if crate::aim_assist::in_preset(key) {
            self.values.insert(key.into(), value.into());
            let preset = crate::aim_assist::preset_named(|name| self.value(name));
            self.values
                .insert(crate::aim_assist::PRESET.into(), preset.into());
            self.save();
            return;
        }
        // A camera's preset sets its sliders (Custom, the cycle's last,
        // moves none); a slider moved names its camera's preset again.
        if let Some(profile) = camera_tune::preset_of(key) {
            for (name, share) in profile.preset_values(value).into_iter().flatten() {
                self.values.insert(name.into(), share.into());
            }
            self.values.insert(key.into(), value.into());
            self.save();
            return;
        }
        if let Some(profile) = camera_tune::slider_of(key) {
            self.values.insert(key.into(), value.into());
            let preset = profile.preset_named(|name| self.value(name));
            self.values.insert(profile.preset.into(), preset.into());
            self.save();
            return;
        }
        // A controller preset puts every pad binding and the chord modifier
        // back to their defaults, then sets the preset's own bindings.
        if key == PAD_PRESET {
            let Some(bindings) = pad_preset_bindings(value) else {
                warn!("{value}: no controller preset of that name");
                return;
            };
            self.values.remove(PAD_MODIFIER);
            self.values.remove(PAD_MODIFIER_UNBOUND);
            for (_, name, ..) in ACTIONS {
                self.values.remove(&format!("pad.{name}"));
            }
            self.values
                .retain(|name, _| !name.starts_with(MODPAD_PREFIX));
            for (name, chord) in bindings {
                self.values.insert(format!("pad.{name}"), (*chord).into());
            }
            self.save();
            return;
        }
        // A held chord on the chord modifier is refused: the modifier only
        // makes chords, so it has no click or hold of its own.
        if pad_action(key).is_some()
            && crate::pad::Chord::named(value).is_some_and(|chord| {
                chord.held
                    && chord.modifier.is_none()
                    && Some(chord.button) == self.pads().modifier()
            })
        {
            warn!("{value}: the chord modifier cannot be held for an action");
            return;
        }
        let defaults = Settings::default_values();
        match (key, value) {
            ("reset", "keys") => {
                for (name, default) in defaults.iter().filter(|(name, _)| name.starts_with("key."))
                {
                    self.values.insert(name.clone(), default.clone());
                }
                self.values
                    .retain(|name, _| !name.starts_with(MODKEY_PREFIX));
            }
            ("reset", "pad") => {
                self.values.remove(PAD_MODIFIER);
                self.values.remove(PAD_MODIFIER_UNBOUND);
                for (_, name, ..) in ACTIONS {
                    self.values.remove(&format!("pad.{name}"));
                }
                self.values
                    .retain(|name, _| !name.starts_with(MODPAD_PREFIX));
            }
            (
                "reset",
                page @ (CAMERA_PAGE | DEFAULT_CAMERA_PAGE | MELEE_CAMERA_PAGE | GUN_CAMERA_PAGE),
            ) => {
                let reset: Vec<_> = match page {
                    DEFAULT_CAMERA_PAGE => camera_tune::DEFAULT.defaults().collect(),
                    MELEE_CAMERA_PAGE => camera_tune::MELEE.defaults().collect(),
                    GUN_CAMERA_PAGE => camera_tune::GUNS.defaults().collect(),
                    _ => camera_tune::defaults().collect(),
                };
                for (name, default) in reset {
                    self.values.insert(name.into(), default.into());
                }
            }
            ("reset", ui::feedback::PAGE) => {
                for name in ui::feedback::reset_keys() {
                    self.values.insert(name.to_string(), defaults[name].clone());
                }
            }
            ("reset", page) => {
                let keys: Vec<&str> = reset_pages(page)
                    .into_iter()
                    .flat_map(|page| page_keys(page).iter().copied())
                    .collect();
                if keys.contains(&SABER_RULES) {
                    self.held_rules = None;
                }
                for name in &keys {
                    self.values
                        .insert(name.to_string(), defaults[*name].clone());
                }
                if !self.preset_holds(&keys) {
                    self.values.insert("display.preset".into(), "custom".into());
                }
                // Aim assist's preset names what its values now match: a
                // tier's page put back on its own can leave the other tier
                // a preset's, which is Custom.
                if keys.iter().any(|key| crate::aim_assist::in_preset(key)) {
                    let preset = crate::aim_assist::preset_named(|name| self.value(name));
                    self.values
                        .insert(crate::aim_assist::PRESET.into(), preset.into());
                }
            }
            (name, key)
                if (name.starts_with("key.") || name.starts_with(MODKEY_PREFIX))
                    && key != UNBOUND
                    && Binding::named(key).is_none() =>
            {
                warn!("{key}: not a key a binding may use");
                return;
            }
            (name, button) if name == PAD_MODIFIER => {
                // Unbound, the modifier keeps its button for its chords, which
                // wait unbound until a modifier is chosen again. Unbound on a
                // named button (`none+LeftTrigger`, as Cancel in the key
                // mapping puts it back), that button is chosen first, so the
                // chords wait on it as they did.
                if let Some(was) = button.strip_prefix(UNBOUND_MODIFIER_PREFIX) {
                    self.apply(PAD_MODIFIER, was);
                    self.values
                        .insert(PAD_MODIFIER_UNBOUND.into(), "true".into());
                    self.save();
                    return;
                }
                if button == UNBOUND {
                    self.values
                        .insert(PAD_MODIFIER_UNBOUND.into(), "true".into());
                    self.save();
                    return;
                }
                let Some(new_mod) = modifier_named(button) else {
                    warn!("{button}: not a button a pad modifier may use");
                    return;
                };
                let old_mod = self.modifier_button();
                if new_mod != old_mod {
                    self.migrate_pad_modifier(old_mod, new_mod);
                }
                self.values
                    .insert(PAD_MODIFIER.into(), crate::pad::button_name(new_mod));
                self.values.remove(PAD_MODIFIER_UNBOUND);
            }
            (name, chord)
                if (pad_action(name).is_some() || name.starts_with(MODPAD_PREFIX))
                    && chord != UNBOUND
                    && mod_pad_chord(chord).is_none() =>
            {
                warn!("{chord}: not a chord a binding may use");
                return;
            }
            (name, value) => {
                if name == SABER_RULES {
                    self.held_rules = None;
                }
                self.values.insert(name.to_string(), value.to_string());
                if BUNDLED_GRAPHICS_KEYS.contains(&name) {
                    self.values.insert("display.preset".into(), "custom".into());
                }
            }
        }
        self.save();
    }

    /// Whether setting `key` is `true`.
    pub fn on(&self, key: &str) -> bool {
        self.values.get(key).is_some_and(|value| value == "true")
    }

    /// The keys and mouse buttons: the defaults, with a file's
    /// `key.<action>` over them (a binding's name, `Binding::name`, or
    /// `none` to leave the action with no key).
    pub fn keys(&self) -> KeyMap {
        KeyMap(
            ACTIONS
                .iter()
                .filter_map(|(action, name, _, default, _)| {
                    let default = default.map(Binding::from);
                    let binding = match self.values.get(&format!("key.{name}")) {
                        Some(key) if key == UNBOUND => None,
                        Some(key) => Binding::named(key).or(default),
                        None => default,
                    };
                    Some((*action, binding?))
                })
                .collect(),
        )
    }

    pub fn mouse(&self) -> MouseFeel {
        let sensitivity = self
            .values
            .get("mouse.sensitivity")
            .and_then(|value| value.parse::<f32>().ok())
            .unwrap_or(0.5)
            .clamp(0.0, 1.0);
        MouseFeel {
            // A quarter to twice the default, the default halfway.
            scale: if sensitivity < 0.5 {
                0.25 + 1.5 * sensitivity
            } else {
                2.0 * sensitivity
            },
            invert: self
                .values
                .get("camera.invert")
                .is_some_and(|v| v == "true"),
        }
    }

    /// Whether the player unbound the controller's chord modifier
    /// (`PadMap::without_modifier`).
    fn modifier_unbound(&self) -> bool {
        self.on(PAD_MODIFIER_UNBOUND)
    }

    /// The configured controller chord modifier button (`LeftTrigger` / LB
    /// by default). While it is unbound, the button it was, which its chords
    /// still name.
    pub(crate) fn modifier_button(&self) -> bevy::input::gamepad::GamepadButton {
        self.values
            .get(PAD_MODIFIER)
            .and_then(|value| modifier_named(value))
            .unwrap_or(crate::pad::DEFAULT_MODIFIER)
    }

    /// Swaps `old_mod` and `new_mod` in every action's chord, so the new
    /// modifier takes over the old one's chords and the old one takes the
    /// actions the new one had. With LT as the new modifier, `LB+South`
    /// becomes `LT+South`, Solo's `LB+LT` becomes `LT+LB`, Block moves from
    /// LB to LT, and the alternate attack and Aim move from LT to LB. Each
    /// button changes places with one other button, so no two actions end up
    /// on one chord that were not on one before.
    fn migrate_pad_modifier(
        &mut self,
        old_mod: bevy::input::gamepad::GamepadButton,
        new_mod: bevy::input::gamepad::GamepadButton,
    ) {
        let swap = |button| match button {
            button if button == old_mod => new_mod,
            button if button == new_mod => old_mod,
            button => button,
        };
        let current = self.pads_kept();
        for (action, name, ..) in ACTIONS {
            let Some(chord) = current.chord(action) else {
                continue;
            };
            let moved = crate::pad::Chord {
                modifier: chord.modifier.map(swap),
                button: swap(chord.button),
                held: chord.held,
            };
            if moved != chord {
                self.values.insert(format!("pad.{name}"), moved.name());
            }
        }
    }

    /// The pad's chords: the defaults, with a file's `pad.<action>` over
    /// them (a chord's name, `Chord::name`, or `none` to unbind it).
    /// The controller preset the pad's bindings and chord modifier match
    /// (`PAD_PRESETS`), if any.
    pub fn pad_preset(&self) -> Option<&'static str> {
        let pads = self.pads();
        PAD_PRESETS.iter().find_map(|(name, bindings)| {
            let preset = crate::pad::PadMap::with_modifier(
                crate::pad::DEFAULT_MODIFIER,
                bindings.iter().filter_map(|(action, chord)| {
                    let action = pad_action(&format!("pad.{action}"))?;
                    Some((action, crate::pad::Chord::named(chord)))
                }),
            );
            preset.same_bindings(&pads).then_some(*name)
        })
    }

    pub fn pads(&self) -> crate::pad::PadMap {
        let pads = self.pads_kept().with_hold_ms(self.hold_ms());
        if self.modifier_unbound() {
            pads.without_modifier()
        } else {
            pads
        }
    }

    /// How long (ms) a controller button must be held for a held chord to
    /// act, as the controller options set it (`HOLD_TIME`).
    fn hold_ms(&self) -> f32 {
        self.values
            .get(ui::screens::options::HOLD_TIME)
            .and_then(|value| value.parse::<f32>().ok())
            .filter(|ms| ms.is_finite())
            .unwrap_or(crate::pad::HOLD_MS)
    }

    /// `pads` as the settings keep them: a chord on the chord modifier
    /// still bound while the modifier is unbound.
    fn pads_kept(&self) -> crate::pad::PadMap {
        crate::pad::PadMap::with_modifier_held(
            self.modifier_button(),
            !self.modifier_unbound(),
            ACTIONS.iter().filter_map(|(action, name, ..)| {
                // The controller has one Crouch, which the controller
                // options' "Toggle crouch" makes hold or toggle, so a Crouch
                // (toggle) an older file binds on it is left unbound.
                if PAD_UNSHOWN.contains(action) {
                    return None;
                }
                let value = self.values.get(&format!("pad.{name}"))?;
                let chord = crate::pad::Chord::named(value);
                if chord.is_none() && value != UNBOUND {
                    warn!("pad.{name}: {value} names no chord; the default stands");
                    return None;
                }
                Some((*action, chord))
            }),
        )
    }

    /// How the pad turns the view: 0.4 to 1.6 times the default rate, the
    /// default halfway; its sticks' dead zone as the options set it.
    pub fn pad(&self) -> crate::pad::PadFeel {
        let on = |key: &str| self.values.get(key).is_none_or(|value| value != "false");
        crate::pad::PadFeel {
            turn: crate::pad::TURN * (0.4 + 1.2 * self.fraction("pad.sensitivity", 0.5)),
            invert: self.values.get("pad.invert").is_some_and(|v| v == "true"),
            dead: self
                .values
                .get("pad.deadzone")
                .and_then(|value| value.parse::<f32>().ok())
                .map_or(crate::pad::PadFeel::default().dead, |dead| {
                    dead.clamp(0.0, 1.0)
                }),
            rumble: on("pad.rumble"),
            crouch_toggle: self
                .values
                .get(ui::screens::options::CROUCH_TOGGLE)
                .is_some_and(|value| value == "true"),
            ads: self
                .values
                .get(ui::screens::options::ADS_SENSITIVITY)
                .and_then(|value| value.parse::<f32>().ok())
                .filter(|ads| ads.is_finite())
                .map_or(crate::pad::ADS, |ads| ads.clamp(0.0, 1.5)),
            curve: crate::pad::LookCurve::named(
                self.values
                    .get(ui::screens::options::LOOK_CURVE)
                    .map_or("nonlinear", String::as_str),
            ),
        }
    }

    /// Aim assist's tuning as the controller options set it
    /// (`aim_assist::AimAssistTune`).
    pub fn aim_assist(&self) -> crate::aim_assist::AimAssistTune {
        crate::aim_assist::AimAssistTune::read(|key| self.values.get(key).map(String::as_str))
    }

    /// KOTOR's "Tutorial Popups" option (on by default, as the game's): a
    /// tutorial window a script shows comes up (`script_screens`).
    pub fn tutorials(&self) -> bool {
        ui::feedback::on(&self.values, ui::feedback::TUTORIALS)
    }

    /// The saber rules a session played here plays by: those held for the
    /// run (`--saber-rules`), else the setting's: Advanced when unset or not
    /// a name.
    pub fn saber_rules(&self) -> SaberRules {
        self.held_rules.unwrap_or_else(|| {
            self.values
                .get(SABER_RULES)
                .and_then(|name| SaberRules::named(name))
                .unwrap_or(SaberRules::DuelAdvanced)
        })
    }

    /// Whether a session played here chooses targeted blocks. Targeted
    /// blocks are switched off, and the options page has no row for them.
    /// A value stored in the settings file is ignored. A developer turns
    /// them on by starting the game with `KJK_TARGETED_BLOCKS=1`. They
    /// apply only under the Advanced rules (`SimWorld::targeted`).
    pub fn targeted_blocks(&self) -> bool {
        targeted_blocks_from_env()
    }

    /// The defaults with the file's values over them, as `load` has them,
    /// saving nothing (`stored`).
    pub(crate) fn read() -> Settings {
        let mut settings = Settings::defaults();
        settings.values.extend(stored());
        settings
    }

    /// The duel options (`DuelOptions`).
    pub fn duel(&self) -> DuelOptions {
        DuelOptions {
            rules: self.saber_rules(),
            targeted: self.targeted_blocks(),
            bars: self.on(DUEL_BARS),
            warning: self.on(DUEL_WARNING),
            slow_motion: self.on(DUEL_SLOW_MOTION),
            dismemberment: self
                .value(DISMEMBERMENT)
                .map_or(DismemberMode::Full, DismemberMode::named),
            dismember_hitstop: self.on(DISMEMBER_HITSTOP),
            camera_shake: self.on(CAMERA_SHAKE),
        }
    }

    /// The settings as the screens show them: the saber rules held for the
    /// run in the setting's place. While the run holds saber rules,
    /// `SABER_RULES_HELD` is `true`, so the Switch Combat Mode key knows not
    /// to save a combat mode that the held rules chose.
    pub fn values_shown(&self) -> BTreeMap<String, String> {
        let mut shown = self.values.clone();
        shown.remove(UNDO_ON_START);
        if let Some(rules) = self.held_rules {
            shown.insert(SABER_RULES.into(), rules.name().into());
            shown.insert(SABER_RULES_HELD.into(), "true".into());
        }
        shown
    }

    /// The player looks through its own eyes (`play_view::CameraMode`).
    pub fn first_person(&self) -> bool {
        self.values.get("camera.view").is_some_and(|v| v == "first")
    }

    /// The third-person camera the options ask for.
    pub fn camera(&self) -> camera_tune::CameraTune {
        camera_tune::CameraTune::from_settings(|key| self.value(key))
    }

    /// Keeps whether the player looks through its own eyes.
    pub fn keep_first_person(&mut self, first: bool) {
        self.apply("camera.view", if first { "first" } else { "third" });
    }

    /// A slider's setting, 0 to 1 (`default` when unset or not a number).
    fn fraction(&self, key: &str, default: f32) -> f32 {
        self.values
            .get(key)
            .and_then(|value| value.parse::<f32>().ok())
            .unwrap_or(default)
            .clamp(0.0, 1.0)
    }

    /// Each part of the mix's volume: the slider squared, so its middle is
    /// a quarter (-12 dB), as loud sounds half as loud.
    pub fn volumes(&self) -> Volumes {
        Volumes(
            VOLUMES
                .iter()
                .map(|(bus, key)| (*bus, self.fraction(key, 1.0).powi(2)))
                .collect(),
        )
    }

    /// How the window is shown.
    pub fn display(&self) -> Display {
        let get = |key: &str| self.values.get(key).map_or("", String::as_str);
        Display {
            mode: DisplayMode::named(get("display.mode")),
            size: crate::display::size_named(get("display.size")),
            vsync: get("display.vsync") != "false",
            frame_limit: ui::screens::options::frame_limit(get(ui::screens::options::FRAME_LIMIT)),
            antialias: crate::temporal::Antialias::named(get("display.msaa")),
            sharpening: self.fraction(ui::screens::options::SHARPENING, crate::sharpen::MEDIUM),
            gamma: crate::display::gamma(self.fraction("display.gamma", 0.5)),
            grass: get("display.grass") != "false",
            frame_gen: crate::frame_gen::env_override()
                .unwrap_or_else(|| crate::frame_gen::FrameGenMode::named(get("display.frame_gen"))),
        }
    }

    /// What casts characters' shadows (the options' Shadows).
    pub fn shadows(&self) -> crate::shadows::ShadowSettings {
        let value = self.values.get("display.shadows");
        crate::shadows::ShadowSettings::named(value.map_or("high", String::as_str))
    }

    /// The collision a session started now builds its areas with (the
    /// options' Collision).
    pub fn collision(&self) -> session::Collision {
        self.values
            .get(COLLISION)
            .and_then(|name| session::Collision::named(name))
            .unwrap_or(session::Collision::Limited)
    }

    /// The share of the normal damage the party and the enemies take in a
    /// game started or loaded now (the options' damage multipliers). A value
    /// that is not a number counts as the normal damage.
    pub fn damage_taken(&self) -> sim::combat::damage::Taken {
        let percent = |key: &str| {
            self.values
                .get(key)
                .and_then(|value| value.trim().parse::<u16>().ok())
                .unwrap_or_else(|| sim::combat::damage::Taken::default().party())
        };
        sim::combat::damage::Taken::new(percent(DAMAGE_PARTY), percent(DAMAGE_ENEMIES))
    }

    /// The original game's lighting, or kjk's own with glow (the options'
    /// Lighting), for the area drawn now (`lighting_bakes::chosen`).
    ///
    /// `KJK_LIGHTING` (`rolloff::forced`, `kjk --lighting`) lights the run
    /// as it says in place of the options, without changing them.
    pub fn lighting(&self) -> crate::rolloff::LightingMode {
        self.lighting_for(crate::lighting_bakes::chosen())
    }

    /// The lighting for an area that loaded with Enhanced Lightmaps when
    /// `lightmaps`. Such an area keeps Enhanced Lightmaps until the next
    /// area replaces it, whatever the options say now. It holds the baked
    /// lightmaps, which Classic or plain Enhanced would show at the wrong
    /// light. An area that loaded without them shows a change to Enhanced
    /// Lightmaps as plain Enhanced until the next area loads.
    fn lighting_for(&self, lightmaps: bool) -> crate::rolloff::LightingMode {
        if lightmaps {
            return crate::rolloff::LightingMode::Baked;
        }
        if let Some(forced) = crate::rolloff::forced() {
            return crate::rolloff::LightingMode::named(forced);
        }
        let value = self.values.get("display.lighting");
        crate::rolloff::LightingMode::named(value.map_or("classic", String::as_str))
    }

    /// Whether the options' Lighting is at Enhanced Lightmaps.
    fn lightmaps_picked(&self) -> bool {
        self.value("display.lighting") == Some(crate::lighting_bakes::SETTING_VALUE)
    }

    /// Whether particles are drawn at the frame's size or half of it (the
    /// options' Effects Quality).
    pub fn effects(&self) -> crate::effects_quality::EffectsQuality {
        let value = self.values.get(EFFECTS);
        crate::effects_quality::EffectsQuality::named(value.map_or("high", String::as_str))
    }

    /// Live reactive visual settings built from the saved values without env overrides.
    pub(crate) fn visual_settings_without_env(&self) -> crate::visual_settings::VisualSettings {
        use crate::visual_settings::{
            BLOOM_BASE, OverlayKey, SsrQuality, TonemapMode, VisualSettings, VolumetricsQuality,
        };
        let get = |key: &str| self.values.get(key).map(String::as_str);
        let bool_or = |key: &str, default: bool| {
            let Some(v) = get(key).map(|s| s.trim().to_ascii_lowercase()) else {
                return default;
            };
            match v.as_str() {
                "false" | "off" | "0" => false,
                "true" | "on" | "1" => true,
                _ => default,
            }
        };
        let f32_or = |key: &str, default: f32, min: f32, max: f32| -> f32 {
            get(key)
                .and_then(|v| v.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .map_or(default, |v| v.clamp(min, max))
        };
        let bloom_scale = f32_or("display.bloom", 1.0, 0.0, 2.5);
        VisualSettings {
            tonemap: get("display.tonemap").map_or(TonemapMode::AgX, TonemapMode::named),
            bloom_strength: (BLOOM_BASE * bloom_scale).clamp(0.0, 0.30),
            exposure_bias: f32_or("display.exposure_bias", 0.0, -1.0, 1.0),
            dark_room_light: f32_or("display.dark_room_light", 0.0, 0.0, 2.0),
            pbr: bool_or("display.pbr", true),
            pbr_specular: f32_or("display.pbr_specular", 1.0, 0.25, 1.50),
            ao_quality: self.ambient_occlusion(),
            ao_strength: f32_or("display.ao_strength", 1.0, 0.25, 1.50),
            contact_shadows: bool_or("display.contact_shadows", true),
            modern_water: get("display.water").is_none_or(|v| {
                let v = v.trim();
                !v.eq_ignore_ascii_case("classic")
                    && !v.eq_ignore_ascii_case("off")
                    && !v.eq_ignore_ascii_case("false")
                    && v != "0"
            }),
            ssr_quality: get("display.ssr").map_or(SsrQuality::Full, SsrQuality::named),
            ssr_strength: f32_or("display.ssr_strength", 1.0, 0.25, 1.50),
            volumetrics_quality: get("display.volumetrics")
                .map_or(VolumetricsQuality::High, VolumetricsQuality::named),
            volumetrics_strength: f32_or("display.volumetrics_strength", 1.0, 0.0, 2.0),
            soft_particles: bool_or("display.soft_particles", true),
            rt_direct: crate::material::rt_direct_mode_from(true, get("display.rt_direct")),
            rt_gi: bool_or("display.rt_gi", true),
            rt_gi_strength: f32_or("display.rt_gi_strength", 1.0, 0.0, 3.0),
            rt_reflections: bool_or("display.rt_reflections", true),
            overlay_key: get("display.overlay_key").map_or(OverlayKey::Off, OverlayKey::named),
        }
    }

    /// Live reactive visual settings with startup `KJK_*` overrides applied.
    pub fn visual_settings(&self) -> crate::visual_settings::VisualSettings {
        self.visual_settings_without_env()
            .with_env(crate::visual_settings::EnvOverrides::global())
    }

    /// Whether the room's light is darkened where something stands close to
    /// a surface (the options' Ambient Occlusion).
    pub fn ambient_occlusion(&self) -> crate::ambient_occlusion::AmbientOcclusion {
        let value = self.values.get(AMBIENT_OCCLUSION);
        crate::ambient_occlusion::AmbientOcclusion::named(value.map_or("off", String::as_str))
    }

    /// How many samples a texture seen at a shallow angle takes (the
    /// options' Anisotropic Filtering): 1 (off), 2, 4, 8 or 16. A value
    /// that is not one of these counts as 16.
    pub fn anisotropy(&self) -> u16 {
        self.values
            .get(ANISOTROPY)
            .and_then(|value| value.parse().ok())
            .filter(|samples| [1, 2, 4, 8, 16].contains(samples))
            .unwrap_or(16)
    }

    /// Which robes and capes the robe solver moves (the options' Cloth
    /// physics).
    pub(crate) fn cloth(&self) -> crate::loose_parts::ClothPhysics {
        let value = self.values.get(CLOTH);
        crate::loose_parts::ClothPhysics::named(value.map_or("medium", String::as_str))
    }

    /// The key rows the key mapping shows, each with its binding's name
    /// (empty where none is bound).
    pub fn rows(&self) -> Vec<KeyRow> {
        let map = self.keys();
        ACTIONS
            .iter()
            .map(|(action, name, label, _, movement)| KeyRow {
                action: name.to_string(),
                label: label.to_string(),
                key: map.binding(*action).map_or_else(String::new, Binding::name),
                movement: *movement,
                shares: shares(*action),
            })
            .collect()
    }

    /// The resolved bindings for each mod input in `inputs`, applying saved
    /// `modkey.<mod>.<input>` overrides over each mod's `default_key`.
    pub fn mod_keys(&self, inputs: &session::mod_hooks::ModInputs) -> ModKeyMap {
        ModKeyMap {
            entries: inputs
                .entries
                .iter()
                .map(|entry| {
                    let default = entry.default_key.as_deref().and_then(mod_key_binding);
                    let binding = match self.values.get(&entry.setting_key) {
                        Some(key) if key == UNBOUND => None,
                        Some(key) => Binding::named(key).or(default),
                        None => default,
                    };
                    (entry.clone(), binding)
                })
                .collect(),
        }
    }

    /// As [`Self::rows`], appending each mod's keys under a section heading
    /// carrying the mod's display name.
    pub fn rows_with_mods(&self, inputs: &session::mod_hooks::ModInputs) -> Vec<KeyRow> {
        let mut rows = self.rows();
        let mod_keys = self.mod_keys(inputs);
        let mut last_mod: Option<&str> = None;
        for (entry, binding) in &mod_keys.entries {
            if last_mod != Some(entry.mod_id.as_str()) {
                last_mod = Some(entry.mod_id.as_str());
                rows.push(KeyRow {
                    action: String::new(),
                    label: entry.mod_name.clone(),
                    key: String::new(),
                    movement: false,
                    shares: Vec::new(),
                });
            }
            rows.push(KeyRow {
                action: entry.setting_key.clone(),
                label: entry.name.clone(),
                key: binding.map_or_else(String::new, Binding::name),
                movement: false,
                shares: Vec::new(),
            });
        }
        rows
    }

    /// The resolved gamepad chord bindings for each mod input in `inputs`,
    /// applying saved `modpad.<mod>.<input>` overrides over each mod's
    /// `default_gamepad`.
    pub fn mod_pads(&self, inputs: &session::mod_hooks::ModInputs) -> ModPadMap {
        ModPadMap {
            entries: inputs
                .entries
                .iter()
                .map(|entry| {
                    let default = entry.default_gamepad.as_deref().and_then(mod_pad_chord);
                    let key = mod_pad_setting_key(entry);
                    let binding = match self.values.get(&key) {
                        Some(raw) if raw == UNBOUND => None,
                        Some(raw) => mod_pad_chord(raw).or(default),
                        None => default,
                    };
                    (entry.clone(), binding)
                })
                .collect(),
        }
    }

    /// As [`Self::pad_rows`], appending each mod's gamepad bindings under a
    /// section heading carrying the mod's display name.
    pub fn pad_rows_with_mods(&self, inputs: &session::mod_hooks::ModInputs) -> Vec<KeyRow> {
        let mut rows = self.pad_rows();
        let mod_pads = self.mod_pads(inputs);
        let mut last_mod: Option<&str> = None;
        for (entry, chord) in &mod_pads.entries {
            if last_mod != Some(entry.mod_id.as_str()) {
                last_mod = Some(entry.mod_id.as_str());
                rows.push(KeyRow {
                    action: String::new(),
                    label: entry.mod_name.clone(),
                    key: String::new(),
                    movement: false,
                    shares: Vec::new(),
                });
            }
            rows.push(KeyRow {
                action: mod_pad_setting_key(entry),
                label: entry.name.clone(),
                key: chord.map_or_else(String::new, crate::pad::Chord::name),
                movement: false,
                shares: Vec::new(),
            });
        }
        rows
    }

    /// The pad's rows the key mapping's controller tab shows: the chord
    /// modifier button first, then every action but the stick's (moving, and
    /// walking by how far it is pushed), its chord's name (`LB+South`; empty
    /// where none is bound). While the chord modifier is unbound, its row
    /// names the button it was after `UNBOUND_MODIFIER_PREFIX`, and a chord
    /// on it is named as `UNBOUND_MODIFIER_PREFIX` and its
    /// button (`none+South`).
    /// where none is bound).
    pub fn pad_rows(&self) -> Vec<KeyRow> {
        let map = self.pads_kept();
        let unbound = self.modifier_unbound();
        let modifier = self.modifier_button();
        let named = |chord: crate::pad::Chord| {
            if unbound && chord.modifier == Some(modifier) {
                let alone = crate::pad::Chord {
                    modifier: None,
                    ..chord
                };
                format!("{UNBOUND_MODIFIER_PREFIX}{}", alone.name())
            } else {
                chord.name()
            }
        };
        std::iter::once(KeyRow {
            action: ui::screens::key_mapping::PAD_MODIFIER.to_string(),
            label: "Chord modifier".to_string(),
            key: format!(
                "{}{}",
                if unbound { UNBOUND_MODIFIER_PREFIX } else { "" },
                crate::pad::button_name(modifier)
            ),
            movement: false,
            shares: Vec::new(),
        })
        .chain(
            ACTIONS
                .iter()
                .filter(|(action, ..)| !STICK.contains(action) && !PAD_UNSHOWN.contains(action))
                .map(|(action, name, label, _, movement)| KeyRow {
                    action: name.to_string(),
                    // One Crouch, held or toggled as the controller options
                    // say (`PAD_UNSHOWN`).
                    label: if *action == Action::Crouch {
                        "Crouch".to_string()
                    } else {
                        label.to_string()
                    },
                    key: map.chord(*action).map_or_else(String::new, named),
                    movement: *movement,
                    shares: shares(*action),
                }),
        )
        .collect()
    }
}

/// The actions the controller binds none of, besides the stick's: Crouch
/// (toggle), since the controller's one Crouch holds or toggles as the
/// controller options' "Toggle crouch" says.
const PAD_UNSHOWN: [Action; 1] = [Action::CrouchToggle];

/// The actions the left stick does, which no pad chord binds.
const STICK: [Action; 5] = [
    Action::Forward,
    Action::Backward,
    Action::Left,
    Action::Right,
    Action::Walk,
];

/// The actions that may keep one binding, as the defaults have them: their
/// moments never meet (a ready check's Ready and a join request's Accept;
/// following while watching and ending a join request) or a screen takes
/// one (Leave, on a conversation or a watched pazaak table), or a tap is
/// one and a hold the other (Saber style tapped and the camera's orbit held
/// on one chord a player gives both, `pad::TAP_ON_ORBIT`), or what is in
/// hand picks one (the right mouse button blocks under the duel rules with
/// a lit lightsaber, and is the alternate attack otherwise,
/// `sim_host::share_button`). The weapon in hand also picks between Aim
/// and the actions on the right mouse button, because a blaster ignores
/// the alternate attack and only a blade blocks. A rebinding swaps with every other action on the binding asked
/// for.
pub(crate) const SHARES: [[Action; 2]; 8] = [
    [Action::AltAttack, Action::Block],
    [Action::Aim, Action::AltAttack],
    [Action::Aim, Action::Block],
    [Action::SaberStyle, Action::LeaveTalk],
    [Action::SaberStyle, Action::Orbit],
    [Action::Crouch, Action::LeaveTalk],
    [Action::Ready, Action::AcceptCall],
    [Action::Follow, Action::EndCall],
];

/// The settings' names of the actions `action` may share a binding with.
fn shares(action: Action) -> Vec<String> {
    SHARES
        .iter()
        .filter(|pair| pair.contains(&action))
        .flat_map(|pair| pair.iter().filter(|other| **other != action))
        .filter_map(|other| {
            ACTIONS
                .iter()
                .find(|(action, ..)| action == other)
                .map(|(_, name, ..)| name.to_string())
        })
        .collect()
}

/// The setting holding the controller's chord modifier button.
const PAD_MODIFIER: &str = "pad.modifier";
/// The setting set (`true`) while the controller's chord modifier is
/// unbound. `PAD_MODIFIER` keeps the button it was meanwhile.
const PAD_MODIFIER_UNBOUND: &str = "pad.modifier_unbound";
/// How the key mapping names a chord on an unbound chord modifier.
use ui::screens::key_mapping::UNBOUND_MODIFIER_PREFIX;

/// The setting a controller preset is chosen by (`key_mapping::PAD_PRESETS`).
/// It is never kept: the bindings it sets are.
pub(crate) const PAD_PRESET: &str = ui::screens::key_mapping::PAD_PRESET;

/// Each controller preset's bindings that differ from the defaults, by
/// action name. Every preset in `key_mapping::PAD_PRESETS` has a row.
/// - `default`: the defaults. A click of RB locks on, a hold of RB opens
///   the power wheel, and the right stick's click changes the saber style.
/// - `souls_like`: the default's two clicks the other way round, as action
///   games after Dark Souls have them. The right stick's click locks on,
///   and a click of RB changes the saber style. A hold of RB still opens
///   the power wheel.
/// - `wheel_first`: the defaults before layout 16. The right stick's click
///   locks on, and a click of RB opens the power wheel. LB with the
///   D-pad's left clicked changes the saber style, and held (`Chord::held`)
///   it orbits, where layout 15 told the two apart by the camera's turn.
/// - `wheel_first_alt`: `wheel_first` with Saber style and Lock-On swapped.
///   The right stick's click changes the saber style (its default), and LB
///   with the D-pad's left clicked locks on. Held, that chord still orbits.
const PAD_PRESETS: [(&str, &[(&str, &str)]); 4] = [
    ("default", &[]),
    (
        "souls_like",
        &[("lock_on", "RightThumb"), ("saber_style", "RightTrigger")],
    ),
    (
        "wheel_first",
        &[
            ("lock_on", "RightThumb"),
            ("wheel", "RightTrigger"),
            ("saber_style", "LB+DPadLeft"),
            ("orbit", "LB+DPadLeft:Hold"),
        ],
    ),
    (
        "wheel_first_alt",
        &[
            ("lock_on", "LB+DPadLeft"),
            ("wheel", "RightTrigger"),
            ("orbit", "LB+DPadLeft:Hold"),
        ],
    ),
];

/// Whether the game has bindings for the controller preset `name`.
#[cfg(feature = "probes")]
pub(crate) fn pad_preset_known(name: &str) -> bool {
    pad_preset_bindings(name).is_some()
}

/// A controller preset's bindings that differ from the defaults.
fn pad_preset_bindings(name: &str) -> Option<&'static [(&'static str, &'static str)]> {
    PAD_PRESETS
        .iter()
        .find(|(preset, _)| *preset == name)
        .map(|(_, bindings)| *bindings)
}

/// The single pad button `name` names if it may serve as the chord modifier
/// (any button in `BUTTONS` except `Start`, which cancels remapping and opens
/// the pause menu).
fn modifier_named(name: &str) -> Option<bevy::input::gamepad::GamepadButton> {
    let chord = crate::pad::Chord::named(name)?;
    (chord.modifier.is_none()
        && !chord.held
        && chord.button != bevy::input::gamepad::GamepadButton::Start)
        .then_some(chord.button)
}

/// The action a `pad.<name>` setting binds, if it names one (not the pad's
/// feel: `pad.sensitivity`, …).
fn pad_action(setting: &str) -> Option<Action> {
    let name = setting.strip_prefix("pad.")?;
    ACTIONS
        .iter()
        .find(|(_, action, ..)| *action == name)
        .map(|(action, ..)| *action)
}

/// The key mapping's rows as the defaults have them: the keyboard's and
/// the mouse's, and the pad's (`kjk gui screen options_keymap`).
pub fn key_rows() -> (Vec<KeyRow>, Vec<KeyRow>) {
    let settings = Settings::defaults();
    (settings.rows(), settings.pad_rows())
}

/// Each action's label and its default key or button as the key mapping
/// shows it (`W`, `Space`, `Left mouse`), in the mapping's order: the
/// controls the rulebook's `[Action]` names (`kjk rules`).
pub fn key_bindings() -> Vec<(String, String)> {
    Settings::defaults()
        .rows()
        .into_iter()
        .map(|row| (row.label, ui::screens::key_mapping::key_name(&row.key)))
        .collect()
}

/// A file's Shadows and Soft Shadows check boxes brought to the one
/// Shadows setting. Shadows off is `off`. Shadows on with Soft Shadows off
/// is `low`, and with it on is `high`. Whether the file held the check
/// boxes.
fn one_shadow_setting(read: &mut BTreeMap<String, String>) -> bool {
    let soft = read.remove("display.soft_shadows");
    let now = match (
        read.get("display.shadows").map(String::as_str),
        soft.as_deref(),
    ) {
        (Some("false"), _) => "off",
        (Some("true") | None, Some("false")) => "low",
        (Some("true"), _) => "high",
        (_, soft) => return soft.is_some(),
    };
    read.insert("display.shadows".into(), now.into());
    true
}

/// Drops v0.24.0's defaults for reflections, volumetrics and the three
/// ray-traced settings from a file saved before `GRAPHICS_REVISION`
/// existed, so this version's lower defaults stand. It drops them only
/// when the preset is Custom and all five still hold v0.24.0's defaults,
/// which is how a file looks when the player chose none of them. True for
/// every such file, so that it is saved with the revision and is not
/// looked at again.
fn retire_v0_24_0_effects(read: &mut BTreeMap<String, String>) -> bool {
    if read.contains_key(GRAPHICS_REVISION) {
        return false;
    }
    let custom = read
        .get("display.preset")
        .is_none_or(|preset| preset == "custom");
    let untouched = V0_24_0_EFFECTS
        .iter()
        .all(|(key, value)| read.get(*key).map(String::as_str) == Some(*value));
    if custom && untouched {
        for (key, _) in V0_24_0_EFFECTS {
            read.remove(key);
        }
    }
    true
}

/// Drops the controller bindings of the actions the controller binds none
/// of (`PAD_UNSHOWN`: Crouch (toggle), which "Toggle crouch" replaces)
/// from an older file. A binding left there would hold a button no row
/// shows, and moving bindings onto the current layout would move a shown
/// binding off it.
fn pad_unshown(read: &mut BTreeMap<String, String>) -> bool {
    let mut dropped = false;
    for (action, name, ..) in ACTIONS {
        if PAD_UNSHOWN.contains(&action) {
            dropped |= read.remove(&format!("pad.{name}")).is_some();
        }
    }
    dropped
}

/// Drops the retired `game.coop_unpause` key from older settings files.
fn retire_coop_unpause(read: &mut BTreeMap<String, String>) -> bool {
    read.remove("game.coop_unpause").is_some()
}

/// Migrates legacy binary `display.ambient_occlusion = "on"` to `"high"`.
fn migrate_ambient_occlusion(read: &mut BTreeMap<String, String>) -> bool {
    if read
        .get(AMBIENT_OCCLUSION)
        .is_some_and(|v| v.eq_ignore_ascii_case("on"))
    {
        read.insert(AMBIENT_OCCLUSION.into(), "high".into());
        return true;
    }
    false
}

/// Drops a saved `game.duel_stances`. The stances come with MDA, so the
/// setting that once turned them on no longer exists. True when it dropped
/// one.
pub(crate) fn retire_duel_stances(read: &mut BTreeMap<String, String>) -> bool {
    read.remove("game.duel_stances").is_some()
}

/// A saved `game.saber_rules` naming one of the Advanced rules' retired
/// names (`SaberRules::RETIRED_NAMES`) is rewritten to `advanced` when Movie
/// Duels is installed, which is what those names played, and to `ja`
/// otherwise, which is what they played without it. Whether it was.
fn retire_mda(read: &mut BTreeMap<String, String>, movie_duels: bool) -> bool {
    let Some(set) = read.get_mut(SABER_RULES) else {
        return false;
    };
    if !SaberRules::RETIRED_NAMES
        .iter()
        .any(|old| set.eq_ignore_ascii_case(old))
    {
        return false;
    }
    let now = match movie_duels {
        true => SaberRules::DuelAdvanced,
        false => SaberRules::Ja,
    };
    *set = now.name().into();
    true
}

/// The stick dead zone a file of a layout before 14 saved, in whole percents
/// from 0% to 100% as the controller page steps it (`0.1` for 10%): the old
/// Medium, 15% and the default then, takes the default now, 13%.
fn dead_zone_percent(read: &mut BTreeMap<String, String>) {
    let Some(saved) = read.get("pad.deadzone") else {
        return;
    };
    let percent = if saved == "0.15" {
        13.0
    } else {
        match saved.parse::<f32>() {
            Ok(dead) if dead.is_finite() => (dead * 100.0).round().clamp(0.0, 100.0),
            _ => return,
        }
    };
    read.insert("pad.deadzone".into(), format!("{}", percent / 100.0));
}

/// The ADS look speed a file of a layout before 14 saved, in whole percents
/// from 0% to 150% as the controller page steps it now (`0.85` for 85%).
fn ads_percent(read: &mut BTreeMap<String, String>) {
    let key = ui::screens::options::ADS_SENSITIVITY;
    let Some(ads) = read.get(key).and_then(|saved| saved.parse::<f32>().ok()) else {
        return;
    };
    if ads.is_finite() {
        let percent = (ads * 100.0).round().clamp(0.0, 150.0);
        read.insert(key.into(), format!("{}", percent / 100.0));
    }
}

/// A file with no binding for Block (one written before it existed) that
/// has the alternate attack on another button than the default puts Block
/// on that button too, so the two share it as the defaults do (a reversed
/// mouse's alternate attack is on the left button). Whether it did.
fn block_on_alt(read: &mut BTreeMap<String, String>) -> bool {
    // A file of the pre-release v0.17.1-md-rc.1 holds Block on R, its
    // default then. R is now the duel rules' alternate attack, which such
    // a file does not name, so its Block moves as an unnamed one does.
    let on_old_default = read.get("key.block").is_some_and(|key| key == "KeyR")
        && !read.contains_key("key.duel_alt_attack");
    if read.contains_key("key.block") && !on_old_default {
        return false;
    }
    let Some(alt) = read.get("key.alt_attack").cloned() else {
        return false;
    };
    read.insert("key.block".into(), alt);
    true
}

/// A file's settings brought to the bindings' layout now: those that moved
/// and it kept on their old default dropped (the new default stands), and
/// the layout set. Whether it was of an older layout.
fn relayout(read: &mut BTreeMap<String, String>) -> bool {
    let (key, layout) = KEY_LAYOUT;
    let saved: u32 = read
        .get(key)
        .and_then(|saved| saved.parse().ok())
        .unwrap_or(1);
    if read.get(key).is_some_and(|saved| saved == layout) {
        return false;
    }
    let original = read.clone();
    if saved < 3
        && read
            .remove("mouse.reverse")
            .is_some_and(|reversed| reversed == "true")
    {
        read.insert("key.attack".into(), "MouseRight".into());
        read.insert("key.alt_attack".into(), "MouseLeft".into());
    }
    // Layouts 7 and 8 run as one step. Test builds of this work wrote
    // layout 6 for a file with Aim and Feat attack, and layout 7 for a file
    // with Feat attack already merged. So a file of layout 7 has had both
    // steps. A file of layout 6 is either the action bar's layout 6 or such
    // a test build's, and it gets both steps. Aim is only put on the
    // alternate attack where the file names no Aim, so a test build's file
    // keeps its Aim.
    if saved < 7 {
        aim_on_alt(read);
        one_alt_feat(read);
    }
    if saved < 4 {
        bar_layout(read);
    }
    if saved < 5 {
        pad_layout(read);
    }
    if saved < 11 {
        lock_on_buttons(read);
    }
    if saved < 12 {
        for (name, prefixes) in ADDED_12 {
            // Unbound by layout 10, it is named `none`: dropped, it takes
            // its default below where that is free.
            for prefix in prefixes {
                let setting = format!("{prefix}{name}");
                if read.get(&setting).is_some_and(|value| value == UNBOUND) {
                    read.remove(&setting);
                }
            }
            place_defaults(read, |placed| placed == name, prefixes);
        }
    }
    if saved < 14 {
        dead_zone_percent(read);
        ads_percent(read);
        // Camera Follow's default moved from Loose to Tight when follow
        // stopped smoothing turns: a file still on Loose takes Tight.
        if read
            .get(crate::camera_tune::TRACKING)
            .is_some_and(|value| value == "ja")
        {
            read.insert(crate::camera_tune::TRACKING.into(), "tight".into());
        }
    }
    if saved < 15 {
        // Each still on its old default chord takes its new one, Saber style
        // first so that LB with the D-pad's right is free for Kick. A chord
        // the player chose is kept.
        for (name, old) in ADDED_15 {
            let setting = format!("pad.{name}");
            if read.get(&setting).is_some_and(|value| value == old) {
                read.remove(&setting);
            }
            place_defaults(read, |placed| placed == name, &["pad."]);
        }
    }
    if saved < 13 {
        // Each still on its old default key takes its new one, the shoulder
        // first so that the left Ctrl is free for Crouch (hold), and Crouch
        // (hold) before Crouch (toggle) takes C. A key the player chose is
        // kept.
        for (name, old) in ADDED_13 {
            let setting = format!("key.{name}");
            if read.get(&setting).is_some_and(|value| value == old) {
                read.remove(&setting);
            }
            place_defaults(read, |placed| placed == name, &["key."]);
        }
    }
    // A slot that layout 6 added takes its default key, unless another
    // action of the file is on that key. Then the slot is left unbound. The
    // test builds' files of layouts 6 and 7 name no slots 7 to 10, so the
    // step runs for them too. A file that names the slots keeps them.
    let placed = |name: &str| {
        (saved < 7 && (ADDED_7.contains(&name) || name == MERGED_8.0))
            || (saved < 8 && ADDED_SLOTS.contains(&name))
            || (saved < 9 && ADDED_9.contains(&name))
            || (saved < 10 && ADDED_10.contains(&name))
    };
    place_defaults(read, placed, &["key.", "pad."]);
    // Last, because the older steps place today's defaults, and those
    // already have Saber style on the right stick's click. Each chord still
    // on its old default takes its new one, in the order of `ADDED_16`.
    // So does one that an older step of this same move left unbound because
    // the old default of another action was still on its new chord. A chord
    // the player chose, or unbound, is kept.
    if saved < 16 {
        for (name, old) in ADDED_16 {
            let setting = format!("pad.{name}");
            let reopened = read.get(&setting).is_some_and(|value| {
                value == old
                    || (value == UNBOUND && original.get(&setting).is_none_or(|was| was != UNBOUND))
            });
            if reopened {
                read.remove(&setting);
            }
            place_defaults(read, |placed| placed == name, &["pad."]);
        }
    }
    read.insert(key.into(), layout.into());
    true
}

/// A file of a layout before 8 brings Feat attack and Saber throw and kata
/// to the one action that replaced them (`MERGED_8`). Each device (`key.`,
/// `pad.`) is brought on its own. The merged action keeps the binding of
/// Saber throw and kata where the file names one that is not unbound.
/// Otherwise it takes the binding of Feat attack where the file names one
/// that is not unbound. Otherwise the file's setting is dropped, and
/// `place_defaults` later gives the merged action its default unless another
/// action of the file is on it. The file's Feat attack settings are dropped
/// in every case.
fn one_alt_feat(read: &mut BTreeMap<String, String>) {
    let (kept, merged) = MERGED_8;
    for prefix in ["key.", "pad."] {
        let kept = format!("{prefix}{kept}");
        let bound = |value: Option<String>| value.filter(|value| value != UNBOUND);
        let feat = bound(read.remove(&format!("{prefix}{merged}")));
        match (bound(read.get(&kept).cloned()), feat) {
            (Some(_), _) => {}
            (None, Some(feat)) => {
                read.insert(kept, feat);
            }
            (None, None) => {
                read.remove(&kept);
            }
        }
    }
}

/// A file of a layout before 7 puts Aim where it has the alternate attack,
/// on each device on which it binds the alternate attack to a key or chord
/// and names no Aim. So a reversed mouse aims with its left button, as it
/// uses the alternate attack there. It runs before the older layouts' steps,
/// so that a chord they drop is dropped for both actions.
fn aim_on_alt(read: &mut BTreeMap<String, String>) {
    for prefix in ["key.", "pad."] {
        let aim = format!("{prefix}aim");
        let alt = read
            .get(&format!("{prefix}alt_attack"))
            .filter(|alt| *alt != UNBOUND)
            .cloned();
        if let Some(alt) = alt.filter(|_| !read.contains_key(&aim)) {
            read.insert(aim, alt);
        }
    }
}

/// A file of a layout before 4 brought to it. The removed actions' bindings
/// are dropped, and so are the moved ones it kept on their old default.
/// A chord on RB, which layout 4 held for the action bar's layer, is
/// dropped too. Last, an action whose default this layout set (`PLACED`)
/// and that the file does not bind takes its default key
/// (`place_defaults`). The chords are placed by `pad_layout`.
fn bar_layout(read: &mut BTreeMap<String, String>) {
    read.retain(|setting, _| {
        let action = setting
            .strip_prefix("key.")
            .or_else(|| setting.strip_prefix("pad."));
        !action.is_some_and(|action| RETIRED.contains(&action))
    });
    for (name, old) in MOVED {
        if read.get(name).is_some_and(|saved| saved == old) {
            read.remove(name);
        }
    }
    read.retain(|setting, chord| !(pad_action(setting).is_some() && crate::pad::names_rb(chord)));
    place_defaults(read, |name| PLACED.contains(&name), &["key."]);
}

/// A file of layout 4 brought to 5, which moved the controller's chords
/// (`PAD_MOVED`). The file's chords that no longer name a chord are
/// dropped. Those are the chords with RB held, because RB is no layer now.
/// A moved action's chord that the file kept on its old default is dropped
/// too. So is any other chord of the file that is now a moved action's new
/// default, such as an old LB chord on LB with A, which is now the first
/// bar slot's. Last, every action the file does not bind takes its default
/// chord, unless another action of the file is on it (`place_defaults`).
/// Then it is left unbound.
fn pad_layout(read: &mut BTreeMap<String, String>) {
    let pads = crate::pad::PadMap::defaults();
    let moved_to: Vec<(&str, String)> = PAD_MOVED
        .iter()
        .filter_map(|(setting, _)| {
            let chord = pads.chord(pad_action(setting)?)?;
            Some((*setting, chord.name()))
        })
        .collect();
    let dropped: Vec<String> = read
        .iter()
        .filter(|(setting, value)| {
            let Some(action) = pad_action(setting) else {
                return false;
            };
            let sharing = shares(action);
            let on_moved = moved_to.iter().any(|(other, chord)| {
                *other != setting.as_str()
                    && chord == *value
                    && !sharing
                        .iter()
                        .any(|name| other.strip_prefix("pad.") == Some(name.as_str()))
            });
            value.as_str() != UNBOUND
                && (crate::pad::Chord::named(value).is_none()
                    || PAD_MOVED.contains(&(setting.as_str(), value.as_str()))
                    || on_moved)
        })
        .map(|(setting, _)| setting.clone())
        .collect();
    for setting in &dropped {
        read.remove(setting);
    }
    place_defaults(read, |_| true, &["pad."]);
}

/// Lock-On takes the buttons layout 10 gave it from the actions that held
/// them by default: the middle mouse button from Swap camera shoulder, and
/// the right stick's click from Saber style and the camera's orbit. Only an
/// action still on that old default loses it; one the player moved keeps
/// its binding. Lock-On takes a button only while it has none of its own
/// (unbound, or not named yet) and no other action holds the button.
/// Without this, layout 10 left Lock-On unbound in every older file, as its
/// buttons were still taken.
fn lock_on_buttons(read: &mut BTreeMap<String, String>) {
    let takes = [
        ("key.", "MouseMiddle", &["swap_shoulder"][..]),
        ("pad.", "RightThumb", &["saber_style", "orbit"][..]),
    ];
    for (prefix, button, from) in takes {
        let lock = format!("{prefix}lock_on");
        let unbound = read.get(&lock).is_none_or(|value| value == UNBOUND);
        if !unbound {
            continue;
        }
        for name in from {
            let setting = format!("{prefix}{name}");
            if read.get(&setting).is_some_and(|value| value == button) {
                read.insert(setting, UNBOUND.into());
            }
        }
        let held = read
            .iter()
            .any(|(other, value)| value == button && other.starts_with(prefix) && *other != lock);
        if !held {
            read.insert(lock, button.into());
        }
    }
}

/// Gives each action that `placed` names, and that the file does not bind
/// on a device of `prefixes` (`key.`, `pad.`), its default key or chord, but
/// only if no other action of the file is on that binding. Otherwise the
/// action is left unbound, so that no two actions end on one binding unless
/// `SHARES` lets them share it. A setting that names no action, such as
/// `key.lightning` from a file older than the single Force button, never
/// takes a binding.
fn place_defaults(
    read: &mut BTreeMap<String, String>,
    placed: impl Fn(&str) -> bool,
    prefixes: &[&str],
) {
    let pads = crate::pad::PadMap::defaults();
    for &(action, name, _, key, _) in ACTIONS.iter().filter(|(_, name, ..)| placed(name)) {
        let defaults = [
            ("key.", key.map(Input::name)),
            ("pad.", pads.chord(action).map(crate::pad::Chord::name)),
        ];
        for (prefix, default) in defaults {
            let setting = format!("{prefix}{name}");
            let Some(default) =
                default.filter(|_| prefixes.contains(&prefix) && !read.contains_key(&setting))
            else {
                continue;
            };
            let sharing = shares(action);
            let taken = read.iter().any(|(other, value)| {
                *value == default
                    && other.strip_prefix(prefix).is_some_and(|other| {
                        ACTIONS.iter().any(|(_, name, ..)| *name == other)
                            && !sharing.iter().any(|name| name == other)
                    })
            });
            if taken {
                read.insert(setting, UNBOUND.into());
            }
        }
    }
}

pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        let mut settings = Settings::load();
        // A window's run whose last start did not get going with the
        // display it tried opens in a window, and says so.
        let windowed = !app
            .world()
            .get_resource::<crate::scene::Headless>()
            .is_some_and(|headless| headless.0);
        if windowed && let Some(reset) = crate::display::recover(&mut settings) {
            app.insert_resource(reset);
        }
        crate::scene::set_anisotropy(settings.anisotropy());
        let initial_mods = app
            .world()
            .get_resource::<ActiveModInputs>()
            .cloned()
            .unwrap_or_else(ActiveModInputs::default);
        let mod_keys = settings.mod_keys(&initial_mods.0);
        let mod_pads = settings.mod_pads(&initial_mods.0);
        app.insert_resource(settings.keys())
            .insert_resource(mod_keys)
            .insert_resource(mod_pads)
            .insert_resource(settings.mouse())
            .insert_resource(settings.pads())
            .insert_resource(settings.pad())
            .insert_resource(settings.aim_assist())
            .insert_resource(settings.volumes())
            .insert_resource(settings.display())
            .insert_resource(settings.shadows())
            .insert_resource(settings.duel())
            .insert_resource(settings.lighting())
            .insert_resource(settings.effects())
            .insert_resource(settings.ambient_occlusion())
            .insert_resource(settings.cloth())
            .insert_resource(settings.visual_settings())
            .insert_resource(settings.camera())
            .insert_resource(settings)
            .add_systems(Startup, show)
            .add_systems(
                Update,
                (
                    apply.after(crate::ui_view::Stepped),
                    sync_mod_inputs,
                    follow_area.before(crate::scene::spawn_scene),
                ),
            );
    }
}

/// The settings as the screens show them.
fn show(settings: Res<Settings>, mod_inputs: Option<Res<ActiveModInputs>>, ui: Option<ResMut<Ui>>) {
    if let Some(mut ui) = ui {
        let empty = session::mod_hooks::ModInputs::default();
        let inputs = mod_inputs.as_deref().map_or(&empty, |m| &m.0);
        settings.shown_with_mods(&mut ui, inputs);
    }
}

/// Refreshes [`ModKeyMap`] and the controls screen whenever [`ActiveModInputs`]
/// is inserted or updated (e.g. when a profiled session starts after startup).
fn sync_mod_inputs(
    settings: Res<Settings>,
    mod_inputs: Option<Res<ActiveModInputs>>,
    mut mod_keys: ResMut<ModKeyMap>,
    mut mod_pads: ResMut<ModPadMap>,
    ui: Option<ResMut<Ui>>,
) {
    let Some(mod_inputs) = mod_inputs.filter(|res| res.is_changed()) else {
        return;
    };
    *mod_keys = settings.mod_keys(&mod_inputs.0);
    *mod_pads = settings.mod_pads(&mod_inputs.0);
    if let Some(mut ui) = ui {
        settings.shown_with_mods(&mut ui, &mod_inputs.0);
    }
}

impl Settings {
    /// `ui`'s copy of the settings brought up to date. `ui` counts each
    /// time a setting in its copy changes (`Ui::settings_revision`).
    pub(crate) fn shown(&self, ui: &mut Ui) {
        self.shown_with_mods(ui, &session::mod_hooks::ModInputs::default());
    }

    pub(crate) fn shown_with_mods(&self, ui: &mut Ui, mod_inputs: &session::mod_hooks::ModInputs) {
        let shown = self.values_shown();
        if ui.vm.settings != shown {
            ui.vm.settings = shown;
            ui.settings_revision = ui.settings_revision.wrapping_add(1);
        }
        ui.vm.movie_duels = movie_duels();
        ui.vm.movie_duels_incomplete =
            matches!(movie_duels_found(), vfs::MovieDuels::Incomplete { .. });
        ui.vm.keys = self.rows_with_mods(mod_inputs);
        ui.vm.pad_keys = self.pad_rows_with_mods(mod_inputs);
        ui.vm.pad_preset = self.pad_preset().unwrap_or("").to_string();
    }
}

/// The screens' setting changes, applied, saved and shown back.
pub(crate) fn apply(
    (mut intents, scene): (ResMut<UiIntents>, Option<Res<crate::scene::SceneContent>>),
    mut settings: ResMut<Settings>,
    (mut keys, mut mod_keys, mod_inputs, mut mouse): (
        ResMut<KeyMap>,
        ResMut<ModKeyMap>,
        Option<Res<ActiveModInputs>>,
        ResMut<MouseFeel>,
    ),
    (mut pads, mut pad, mut mod_pads, mut assist): (
        ResMut<crate::pad::PadMap>,
        ResMut<crate::pad::PadFeel>,
        ResMut<ModPadMap>,
        ResMut<crate::aim_assist::AimAssistTune>,
    ),
    (mut volumes, mut display, mut camera): (
        ResMut<Volumes>,
        ResMut<Display>,
        ResMut<camera_tune::CameraTune>,
    ),
    (mut shadows, mut lighting, mut effects, mut duel): (
        ResMut<crate::shadows::ShadowSettings>,
        ResMut<crate::rolloff::LightingMode>,
        ResMut<crate::effects_quality::EffectsQuality>,
        ResMut<DuelOptions>,
    ),
    (mut occlusion, mut cloth, mut visual, ui): (
        ResMut<crate::ambient_occlusion::AmbientOcclusion>,
        ResMut<crate::loose_parts::ClothPhysics>,
        ResMut<crate::visual_settings::VisualSettings>,
        Option<ResMut<Ui>>,
    ),
) {
    let mut changed = false;
    intents.0.retain(|intent| match intent {
        Intent::Setting(key, value) => {
            settings.apply(key, value);
            changed = true;
            false
        }
        _ => true,
    });
    if changed {
        let empty = session::mod_hooks::ModInputs::default();
        let inputs = mod_inputs.as_deref().map_or(&empty, |m| &m.0);
        *keys = settings.keys();
        *mod_keys = settings.mod_keys(inputs);
        *mod_pads = settings.mod_pads(inputs);
        *mouse = settings.mouse();
        pads.set_if_neq(settings.pads());
        pad.set_if_neq(settings.pad());
        assist.set_if_neq(settings.aim_assist());
        volumes.set_if_neq(settings.volumes());
        display.set_if_neq(settings.display());
        shadows.set_if_neq(settings.shadows());
        duel.set_if_neq(settings.duel());
        crate::lighting_bakes::note_picked(settings.lightmaps_picked(), scene.is_some());
        lighting.set_if_neq(settings.lighting());
        effects.set_if_neq(settings.effects());
        occlusion.set_if_neq(settings.ambient_occlusion());
        visual.set_if_neq(settings.visual_settings());
        crate::scene::set_anisotropy(settings.anisotropy());
        cloth.set_if_neq(settings.cloth());
        camera.set_if_neq(settings.camera());
        if let Some(mut ui) = ui {
            settings.shown_with_mods(&mut ui, inputs);
        }
    }
}

/// When a new area is drawn, makes the game's lighting the lighting that
/// the area loaded with (`LoadedScene::lightmaps`). If that changes whether
/// the shaders hold the fitted lights (`fitted_lights::in_shaders`), every
/// material is prepared again, so that each one takes the shaders that
/// match.
fn follow_area(
    scene: Option<Res<crate::scene::SceneContent>>,
    settings: Res<Settings>,
    mut lighting: ResMut<crate::rolloff::LightingMode>,
    materials: Option<ResMut<Assets<crate::material::OdysseyMaterial>>>,
) {
    let Some(scene) = scene.filter(|scene| scene.is_changed()) else {
        return;
    };
    let fitted = crate::fitted_lights::in_shaders();
    crate::lighting_bakes::note_shown(scene.0.lightmaps);
    crate::fitted_lights::note_scene_mode(scene.0.lighting_mode);
    if crate::fitted_lights::in_shaders() != fitted
        && let Some(mut materials) = materials
    {
        // Each material borrowed for change is prepared again.
        for _ in materials.iter_mut() {}
    }
    lighting.set_if_neq(settings.lighting());
}

#[cfg(feature = "probes")]
pub fn binding_probes() -> sim::probe::Checks {
    probes::checks()
}

/// The settings' file as a start reads it (issue 279): one that does not
/// read is kept aside and the defaults are saved in its place.
#[cfg(feature = "probes")]
pub fn file_probes() -> sim::probe::Checks {
    let mut checks = probes::file_checks();
    checks.push(("graphics presets and reset", graphics_preset_probe()));
    checks.push(("every page resets", page_resets_probe()));
    checks.push((
        "aim assist preset after a page reset",
        aim_preset_reset_probe(),
    ));
    checks.push((
        "graphics change undone",
        crate::graphics_guard::undo_probe(),
    ));
    checks.push((
        "graphics change undone when the game stops",
        crate::graphics_guard::undo_at_exit_probe(),
    ));
    checks.extend(crate::graphics_guard::flow_probes());
    checks.push((
        "anti-aliasing values the graphics menu knows",
        antialias_values_probe(),
    ));
    checks.push(("lighting choice follows the areas", lighting_choice_probe()));
    checks.push(("v0.24.0's saved effects", stale_effects_probe()));
    checks
}

/// The graphics menu splits every value of `display.msaa` into a method
/// and a tier (`ui::screens::graphics`). It knows exactly the values the
/// game has (`temporal::choices`).
#[cfg(feature = "probes")]
fn antialias_values_probe() -> Result<String, String> {
    let game: Vec<&str> = crate::temporal::choices().map(|(_, value)| value).collect();
    let mut menu = ui::antialias::VALUES.to_vec();
    let mut sorted = game.clone();
    sorted.sort_unstable();
    menu.sort_unstable();
    if sorted == menu {
        Ok(format!("{} values", game.len()))
    } else {
        Err(format!(
            "the game has {game:?}, and the menu knows {menu:?}"
        ))
    }
}

/// What a file saved under v0.24.0 holds once this version has read it:
/// the file's preset and the keys it changes from v0.24.0's defaults, then
/// the reflections and the ray-traced light expected afterwards.
#[cfg(feature = "probes")]
fn stale_effects_probe() -> Result<String, String> {
    /// A file's preset, its changes, and the reflections and ray-traced
    /// light expected.
    type Case = (
        &'static str,
        &'static [(&'static str, &'static str)],
        &'static str,
        &'static str,
    );
    let cases: [Case; 5] = [
        ("custom", &[], "off", "false"),
        ("custom", &[("display.ssr", "half")], "half", "true"),
        ("custom", &[(GRAPHICS_REVISION, "1")], "full", "true"),
        ("medium", &[("display.ssr", "half")], "off", "false"),
        ("ultra", &[], "full", "true"),
    ];
    for (preset, changes, ssr, rt_gi) in cases {
        let mut read: BTreeMap<String, String> = V0_24_0_EFFECTS
            .iter()
            .chain([("display.preset", preset), ("display.lighting", "baked")].iter())
            .chain(changes)
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        retire_v0_24_0_effects(&mut read);
        let mut settings = Settings::defaults();
        settings.values.extend(read);
        settings.refresh_preset();
        let got = (
            settings.value("display.ssr"),
            settings.value("display.rt_gi"),
            settings.value("display.lighting"),
        );
        if got != (Some(ssr), Some(rt_gi), Some("baked")) {
            return Err(format!("{preset} with {changes:?}: {got:?}"));
        }
    }
    Ok(format!("{} files", cases.len()))
}

#[cfg(feature = "probes")]
/// Aim assist's Preset row after a page's Default: COD with the Hip Fire
/// or Aim Down Sights page put back is Custom (the other tier is still
/// COD's), with the Tuning page put back it is Default, and a hip value
/// moved and put back names Default again. A file naming a preset taken out
/// (Halo) reads as the preset its values match, Custom when none.
fn aim_preset_reset_probe() -> Result<String, String> {
    use crate::aim_assist::PRESET;
    let after = |preset: &str, page: &str| {
        let mut s = Settings::defaults();
        s.apply(PRESET, preset);
        s.apply("reset", page);
        s.value(PRESET).unwrap_or("unset").to_string()
    };
    let hip = after("cod", "options_aim_hip");
    let ads = after("cod", "options_aim_ads");
    let tuning = after("cod", "options_aim_assist");
    let back = {
        let mut s = Settings::defaults();
        s.apply(crate::aim_assist::HIP_FRICTION, "0.5");
        let moved = s.value(PRESET).unwrap_or("unset").to_string();
        s.apply("reset", "options_aim_hip");
        (moved, s.value(PRESET).unwrap_or("unset").to_string())
    };
    let old = {
        let mut s = Settings::defaults();
        s.values.insert(PRESET.into(), "halo".into());
        s.name_aim_preset();
        let fine = s.value(PRESET).map(str::to_string);
        s.values.insert(PRESET.into(), "halo".into());
        s.values
            .insert(crate::aim_assist::HIP_FRICTION.into(), "0.5".into());
        s.name_aim_preset();
        (fine, s.value(PRESET).map(str::to_string))
    };
    let right = hip == "custom"
        && ads == "custom"
        && tuning == "default"
        && back == ("custom".to_string(), "default".to_string())
        && old == (Some("default".into()), Some("custom".into()));
    let said = format!(
        "COD then Hip Fire's Default: {hip}, Aim Down Sights': {ads}, Tuning's: {tuning};          a hip value moved and put back: {back:?}; Halo read with Default's values, then with one moved: {old:?}"
    );
    if right { Ok(said) } else { Err(said) }
}

#[cfg(feature = "probes")]
/// Every key each page's Default button puts back has a default, so the
/// reset never looks one up in vain (a missing default panicked the
/// Reticle Settings page's Default). Each page's reset is then applied and
/// leaves its keys at their defaults. Every page in `page_keys` must be in
/// `RESET_PAGES`: the probe checks that each listed page has keys.
fn page_resets_probe() -> Result<String, String> {
    let defaults = Settings::default_values();
    let missing: Vec<String> = RESET_PAGES
        .iter()
        .flat_map(|page| page_keys(page).iter().map(move |key| (page, key)))
        .filter(|(_, key)| !defaults.contains_key(**key))
        .map(|(page, key)| format!("{page}: {key}"))
        .collect();
    let empty: Vec<&str> = RESET_PAGES
        .iter()
        .copied()
        .filter(|page| page_keys(page).is_empty())
        .collect();
    if !missing.is_empty() || !empty.is_empty() {
        return Err(format!("no default for {missing:?}; no keys for {empty:?}"));
    }
    let mut wrong = Vec::new();
    for page in RESET_PAGES {
        let mut s = Settings::defaults();
        for key in page_keys(page) {
            s.values.insert((*key).to_string(), "changed".into());
        }
        s.apply("reset", page);
        wrong.extend(
            page_keys(page)
                .iter()
                .filter(|key| s.value(key) != defaults.get(**key).map(String::as_str))
                .map(|key| format!("{page}: {key}")),
        );
    }
    sim::probe::check(
        wrong.is_empty(),
        format!("{} pages reset, not put back {wrong:?}", RESET_PAGES.len()),
    )
}

#[cfg(feature = "probes")]
fn graphics_preset_probe() -> Result<String, String> {
    let mut s = Settings::defaults();
    s.apply("display.preset", "low");
    // A preset keeps Enhanced Lightmaps on a machine whose saved settings
    // chose them, so the lighting Low sets depends on the machine.
    let low_lighting = if crate::lighting_bakes::chosen() {
        crate::lighting_bakes::SETTING_VALUE
    } else {
        "enhanced"
    };
    let low_ok = s.value("display.preset") == Some("low")
        && s.value("display.lighting") == Some(low_lighting)
        && s.value("display.pbr") == Some("false")
        && s.value("display.ssr") == Some("off")
        && s.value("display.volumetrics") == Some("off")
        && s.value(AMBIENT_OCCLUSION) == Some("off")
        && s.value("display.contact_shadows") == Some("false")
        && s.value("display.soft_particles") == Some("false")
        && s.value("display.shadows") == Some("low")
        && s.value("display.msaa") == Some("4");

    // Ultra traces rays only where the card can, and turns on TAA in place
    // of 4x anti-aliasing.
    s.apply("display.preset", "ultra");
    let (shadows, rt_direct, rt) = if crate::ray_structures::available() {
        ("ultra", "auto", "true")
    } else {
        ("high", "off", "false")
    };
    let ultra_ok = s.value("display.preset") == Some("ultra")
        && s.value("display.shadows") == Some(shadows)
        && s.value("display.rt_direct") == Some(rt_direct)
        && s.value("display.rt_gi") == Some(rt)
        && s.value("display.rt_reflections") == Some(rt)
        && s.value("display.msaa") == Some("taa");

    // Anti-aliasing chosen by hand names Custom. A preset chosen after it
    // leaves the anti-aliasing as it is in three cases. The High preset
    // leaves a temporal mode, the Classic preset leaves any mode, and the
    // Medium preset leaves FSR.
    s.apply("display.msaa", "dlaa");
    let antialias_flip = s.value("display.preset") == Some("custom");
    s.apply("display.preset", "high");
    let temporal_kept = s.value("display.msaa") == Some("dlaa");
    s.apply("display.msaa", "2");
    s.apply("display.preset", "classic");
    let classic_kept = s.value("display.msaa") == Some("2");
    s.apply("display.msaa", "fsr_balanced");
    s.apply("display.preset", "medium");
    let fsr_kept = s.value("display.msaa") == Some("fsr_balanced");
    let antialias_ok = antialias_flip && temporal_kept && classic_kept && fsr_kept;

    // Respects baked lighting when active.
    s.apply("display.lighting", crate::lighting_bakes::SETTING_VALUE);
    let custom_flip_ok = s.value("display.preset") == Some("custom");
    s.apply("display.preset", "high");
    let baked_kept = s.value("display.lighting") == Some(crate::lighting_bakes::SETTING_VALUE)
        && s.value("display.ssr") == Some("half")
        && s.value(AMBIENT_OCCLUSION) == Some("high");

    // "custom" changes nothing else.
    s.apply("display.preset", "custom");
    let custom_noop = s.value("display.preset") == Some("custom")
        && s.value("display.ssr") == Some("half")
        && s.value(AMBIENT_OCCLUSION) == Some("high");

    // Choosing a tonemapper keeps the preset name and survives preset changes.
    s.apply("display.preset", "high");
    s.apply("display.tonemap", "off");
    let tonemap_no_flip = s.value("display.preset") == Some("high");
    s.apply("display.preset", "ultra");
    let tonemap_kept = tonemap_no_flip && s.value("display.tonemap") == Some("off");

    // Resetting the graphics menu's tabs restores defaults without touching
    // display.mode/size.
    s.apply("display.mode", "borderless");
    s.apply("display.size", "1920x1080");
    for tab in ["display", "quality", "lighting"] {
        s.apply("reset", &format!("options_graphics_{tab}"));
    }
    let reset_ok = s.value("display.preset") == Some("custom")
        && s.value("display.lighting") == Some("classic")
        && s.value("display.tonemap") == Some("agx")
        && s.value("display.mode") == Some("borderless")
        && s.value("display.size") == Some("1920x1080");

    // "options_graphics", the menu before it had tabs, resets all three.
    s.apply("display.preset", "ultra");
    s.apply("display.tonemap", "off");
    s.apply("display.gamma", "0.60");
    s.apply("reset", "options_graphics");
    let whole_reset_ok = s.value("display.lighting") == Some("classic")
        && s.value("display.tonemap") == Some("agx")
        && s.value("display.gamma") == Settings::defaults().value("display.gamma")
        && s.value("display.size") == Some("1920x1080");

    sim::probe::check(
        low_ok
            && ultra_ok
            && antialias_ok
            && custom_flip_ok
            && baked_kept
            && custom_noop
            && tonemap_kept
            && reset_ok
            && whole_reset_ok,
        format!(
            "low={low_ok} ultra={ultra_ok} antialias={antialias_ok} custom_flip={custom_flip_ok} baked={baked_kept} custom_noop={custom_noop} tonemap_kept={tonemap_kept} reset={reset_ok} whole_reset={whole_reset_ok}"
        ),
    )
}

/// A change to or from Enhanced Lightmaps on the main menu applies at
/// once. During play, the area drawn keeps the lighting it loaded with, and
/// the next area to load takes the change. Without a download installed,
/// no area loads with the lightmaps. No game files are read.
#[cfg(feature = "probes")]
fn lighting_choice_probe() -> Result<String, String> {
    use crate::lighting_bakes::{Choice, SETTING_VALUE};
    use crate::rolloff::LightingMode::{Baked, Classic};
    /// One step the player takes: the Lighting option set to a value with
    /// or without an area drawn, or the next area loaded and drawn.
    enum Step {
        Set(&'static str, bool),
        NextArea,
    }
    use Step::{NextArea, Set};
    /// Each step, whether the area drawn has the lightmaps after it, and
    /// the lighting after it.
    type Steps = &'static [(Step, bool, crate::rolloff::LightingMode)];
    // Each run is whether a download is installed, then its steps.
    let runs: [(bool, Steps); 2] = [
        (
            true,
            &[
                (Set(SETTING_VALUE, false), true, Baked),
                (NextArea, true, Baked),
                (Set("classic", true), true, Baked),
                (NextArea, false, Classic),
                (Set(SETTING_VALUE, true), false, Baked),
                (NextArea, true, Baked),
                (Set("classic", true), true, Baked),
                (Set(SETTING_VALUE, true), true, Baked),
                (NextArea, true, Baked),
            ],
        ),
        (
            false,
            &[
                (Set(SETTING_VALUE, false), false, Baked),
                (NextArea, false, Baked),
                (Set("classic", false), false, Classic),
            ],
        ),
    ];
    let mut wrong = Vec::new();
    for (installed, steps) in runs {
        let mut settings = Settings::defaults();
        let mut choice = Choice {
            wanted: false,
            drawn: false,
        };
        for (number, (step, drawn, lighting)) in steps.iter().enumerate() {
            choice = match step {
                Set(value, area_drawn) => {
                    settings.apply("display.lighting", value);
                    choice.picked(settings.lightmaps_picked(), installed, *area_drawn)
                }
                NextArea => choice.shown(choice.wanted),
            };
            let now = settings.lighting_for(choice.drawn);
            if choice.drawn != *drawn || now != *lighting {
                wrong.push(format!(
                    "installed {installed}, step {number}: lightmaps {} and {now:?}",
                    choice.drawn
                ));
            }
        }
    }
    sim::probe::check(wrong.is_empty(), format!("wrong steps: {wrong:?}"))
}

#[cfg(feature = "probes")]
#[path = "settings_probes.rs"]
mod probes;
