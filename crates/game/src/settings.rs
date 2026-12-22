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
    /// A single blade's next style (`sim::buttons::SABER_STYLE`). With a
    /// single pistol out, it switches the pistol between one hand and two
    /// instead (`grip_view`).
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
    /// Held: A, B, X and Y use the action bar's second set of slots (5
    /// to 8) on a controller (`pad::SECOND_SET`). It does nothing of its
    /// own, and the keyboard has no key for it (`KEY_UNSHOWN`).
    SecondSet,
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
    /// A tap puts the weapon in hand in the low ready or takes it out, and
    /// a hold puts it away. With the weapon away, a press draws it
    /// (`holster_view`, `sim::action::Action::Holster`).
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
    /// While the seat watches: follow the previous party member.
    FollowPrevious,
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
    /// character, not the character (`camera_tune::Orbit`). Through the own
    /// eyes it turns the head alone (free look).
    Orbit,
    /// A second key that does what Orbit does. It has no key until the
    /// player binds one.
    FreeLook,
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
    /// While the power wheel is open: its highlight a step back or on, as
    /// the mouse wheel steps it (`pad::WHEEL_ONLY`). They act nowhere else,
    /// so their chords may be any other action's too. The keyboard has no
    /// binding for them (`KEY_UNSHOWN`): the mouse wheel steps there.
    PreviousPower,
    NextPower,
    /// While the power wheel is open: Swap to previous and next interaction
    /// (which also switch the lock), in place of those two, which act only
    /// outside it on a controller (`pad::WHEEL_ONLY`). The keyboard has no
    /// binding for them (`KEY_UNSHOWN`): its own swaps work in the wheel.
    WheelPreviousInteraction,
    WheelNextInteraction,
    /// While the power wheel is open: lead through the next party member
    /// who can act (as Switch leader does outside it), the wheel staying
    /// open on their powers (`wheel_view::Wheel::led`). The keyboard has no
    /// binding for it (`KEY_UNSHOWN`).
    WheelNextCharacter,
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

fn pad_button_shorthand(raw: &str) -> Option<GamepadButton> {
    if let Some(chord) = crate::pad::Chord::named(raw)
        && chord.modifier.is_none()
    {
        return Some(chord.button);
    }
    match raw {
        "A" | "Cross" => Some(GamepadButton::South),
        "B" | "Circle" => Some(GamepadButton::East),
        "X" | "Square" => Some(GamepadButton::West),
        "Y" | "Triangle" => Some(GamepadButton::North),
        "LB" | "L1" => Some(GamepadButton::LeftTrigger),
        "RB" | "R1" => Some(GamepadButton::RightTrigger),
        "LT" | "L2" => Some(GamepadButton::LeftTrigger2),
        "RT" | "R2" => Some(GamepadButton::RightTrigger2),
        "LS" | "L3" | "LeftStickPress" => Some(GamepadButton::LeftThumb),
        "RS" | "R3" | "RightStickPress" => Some(GamepadButton::RightThumb),
        "Back" | "View" | "Share" => Some(GamepadButton::Select),
        "Menu" | "Options" => Some(GamepadButton::Start),
        _ => None,
    }
}

/// Parses a mod input's `default_gamepad` (or saved `modpad.*` value) into a
/// [`crate::pad::Chord`]. Accepts full `Chord::named` strings (`RightThumb`,
/// `LB+South`, `DPadUp`) as well as common controller shorthands (`R3`, `L3`,
/// `LB`, `RB`, `LT`, `RT`, `L2`, `R2`, `Back`, `View`, `Menu`, `A`, `B`, `X`,
/// `Y`, `Cross`, `Circle`, `Square`, `Triangle`, and `LB+B`, `LB+X` combos).
pub fn mod_pad_chord(raw: &str) -> Option<crate::pad::Chord> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == UNBOUND {
        return None;
    }
    if let Some(chord) = crate::pad::Chord::named(trimmed) {
        return Some(chord);
    }
    if let Some((mod_raw, btn_raw)) = trimmed.split_once('+') {
        let modifier = pad_button_shorthand(mod_raw.trim())?;
        let button = pad_button_shorthand(btn_raw.trim())?;
        return (modifier != button).then_some(crate::pad::Chord {
            modifier: Some(modifier),
            button,
            held: false,
        });
    }
    let button = pad_button_shorthand(trimmed)?;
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
pub(crate) const ACTIONS: [(Action, &str, &str, Option<Input>, bool); 76] = [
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
        "Saber style or pistol grip",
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
    (Action::SecondSet, "second_set", "Second set", None, false),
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
        Action::PreviousPower,
        "previous_power",
        "Previous power",
        None,
        false,
    ),
    (Action::NextPower, "next_power", "Next power", None, false),
    (
        Action::WheelPreviousInteraction,
        "wheel_previous_interaction",
        "Previous interaction (wheel)",
        None,
        false,
    ),
    (
        Action::WheelNextInteraction,
        "wheel_next_interaction",
        "Next interaction (wheel)",
        None,
        false,
    ),
    (
        Action::WheelNextCharacter,
        "wheel_next_character",
        "Next character (wheel)",
        None,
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
        "Low ready or holster weapon",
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
        Action::FollowPrevious,
        "follow_previous",
        "Follow the previous (watching)",
        None,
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
        "Free look (hold)",
        Some(Input::Key(KeyCode::AltLeft)),
        false,
    ),
    (
        Action::FreeLook,
        "free_look",
        "Free look (second key)",
        None,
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
/// Its "With guns" overrides (`pad::GunMode`) beside: each action's binding
/// while the body the player moves has a gun equipped (`KeyMap::gunned`).
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct KeyMap(BTreeMap<Action, Binding>, BTreeMap<Action, Binding>);

impl Default for KeyMap {
    fn default() -> KeyMap {
        KeyMap(
            ACTIONS
                .iter()
                .filter_map(|(action, _, _, key, _)| Some((*action, Binding::from((*key)?))))
                .collect(),
            KEY_GUN
                .iter()
                .map(|(action, input)| (*action, Binding::from(*input)))
                .collect(),
        )
    }
}

/// The keyboard's "With guns" overrides by default (`KeyMap::gun`): none.
/// The keyboard and mouse keep one set of bindings for now; the settings
/// read `key_gun.<action>` (`gun_value`) so that a later layer needs no
/// new format, but no screen shows or sets them.
pub(crate) const KEY_GUN: [(Action, Input); 0] = [];

impl KeyMap {
    /// `action`'s "With guns" override: its binding, or `None` where it
    /// keeps its own.
    pub fn gun_binding(&self, action: Action) -> Option<Binding> {
        self.1.get(&action).copied()
    }

    /// The map as it acts with a gun (`pad::GunMode`), as
    /// `pad::PadMap::gunned` makes the controller's: each override on its
    /// binding, and every other action on a binding an override takes
    /// left unbound (`pad::gun_displaces`).
    pub fn gunned(&self) -> KeyMap {
        let mut map = KeyMap(self.0.clone(), BTreeMap::new());
        let claimed: Vec<(Action, Binding)> = (self.1.iter())
            .map(|(action, binding)| (*action, *binding))
            .collect();
        map.0.retain(|action, binding| {
            self.1.contains_key(action)
                || !claimed.iter().any(|(over, taken)| {
                    taken == binding && crate::pad::gun_displaces(*over, *action)
                })
        });
        for (action, binding) in &self.1 {
            map.0.insert(*action, *binding);
        }
        map
    }

    /// `read_with_extra`, each binding by the map of the mode its key or
    /// button went down in (`kept`, by input): with a gun (`gunned`) or
    /// not. A key not held acts by the mode now (`gun`).
    pub fn read_layered(
        &self,
        keys: Option<&ButtonInput<KeyCode>>,
        mouse: Option<&ButtonInput<MouseButton>>,
        extra: &[Binding],
        gun: bool,
        kept: &mut Vec<(Input, bool)>,
    ) -> Vec<(Action, bool, bool)> {
        if self.1.is_empty() && kept.is_empty() {
            return self.read_with_extra(keys, mouse, extra);
        }
        let gunned = self.gunned();
        kept.retain(|(input, _)| input.state(keys, mouse).0);
        for binding in self.0.values().chain(gunned.0.values()) {
            let went = binding.input.state(keys, mouse).1;
            if went && !kept.iter().any(|(input, _)| *input == binding.input) {
                kept.push((binding.input, gun));
            }
        }
        let mode = |input: Input| {
            (kept.iter())
                .find(|(kept, _)| *kept == input)
                .map_or(gun, |(_, gun)| *gun)
        };
        let base = self.read_with_extra(keys, mouse, extra);
        let with_gun = gunned.read_with_extra(keys, mouse, extra);
        let mut read: BTreeMap<Action, (bool, bool)> = BTreeMap::new();
        for (map, gunned, results) in [(self, false, base), (&gunned, true, with_gun)] {
            for (action, on, went) in results {
                let acts = map.input(action).is_some_and(|input| mode(input) == gunned);
                let entry = read.entry(action).or_default();
                entry.0 |= on && acts;
                entry.1 |= went && acts;
            }
        }
        read.into_iter()
            .map(|(action, (on, went))| (action, on, went))
            .collect()
    }
    /// The defaults, made once: for a system that reads a key with no
    /// settings in place (a headless or scripted run).
    pub fn defaults() -> &'static KeyMap {
        static DEFAULTS: std::sync::LazyLock<KeyMap> = std::sync::LazyLock::new(KeyMap::default);
        &DEFAULTS
    }

    /// The map with `action` on `key` alone (`bar_view`'s probes).
    #[cfg(feature = "probes")]
    pub fn with_key(mut self, action: Action, key: KeyCode) -> KeyMap {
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
    /// Returns true if `chord` is currently held on `gamepad` without being
    /// shadowed by the pad's modifier layer (`pad_modifier`).
    pub fn chord_held_with_modifier(
        chord: crate::pad::Chord,
        gamepad: &Gamepad,
        pad_modifier: Option<GamepadButton>,
    ) -> bool {
        let mod_ok = match chord.modifier {
            Some(m) => gamepad.pressed(m),
            None => pad_modifier
                .is_none_or(|modifier| chord.button == modifier || !gamepad.pressed(modifier)),
        };
        mod_ok && gamepad.pressed(chord.button)
    }

    /// Returns true if `chord` was just pressed this frame on `gamepad`
    /// without being shadowed by the pad's modifier layer (`pad_modifier`).
    pub fn chord_just_pressed_with_modifier(
        chord: crate::pad::Chord,
        gamepad: &Gamepad,
        pad_modifier: Option<GamepadButton>,
    ) -> bool {
        let mod_ok = match chord.modifier {
            Some(m) => gamepad.pressed(m),
            None => pad_modifier
                .is_none_or(|modifier| chord.button == modifier || !gamepad.pressed(modifier)),
        };
        mod_ok && gamepad.just_pressed(chord.button)
    }

    /// Returns true if `chord` is currently held on `gamepad`.
    pub fn chord_held(chord: crate::pad::Chord, gamepad: &Gamepad) -> bool {
        Self::chord_held_with_modifier(chord, gamepad, Some(crate::pad::DEFAULT_MODIFIER))
    }

    /// Returns true if `chord` was just pressed this frame on `gamepad`.
    pub fn chord_just_pressed(chord: crate::pad::Chord, gamepad: &Gamepad) -> bool {
        Self::chord_just_pressed_with_modifier(chord, gamepad, Some(crate::pad::DEFAULT_MODIFIER))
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
    /// The controller's bindings Discard goes back to
    /// (`ui::screens::pad_unsaved`): as they were when the controller menu
    /// opened, or when a preset was last saved or applied. It is not kept
    /// in the file.
    pad_snapshot: Option<BTreeMap<String, String>>,
    /// The Layout tab's edits not yet saved, and the custom presets saved
    /// from them but not applied (`PadEdits`). Neither is kept in the file.
    pad_edits: PadEdits,
    /// The combat mode held for this run (`HELD_COMBAT_MODE`), until the
    /// options change it.
    held_combat_mode: Option<String>,
}

/// The Layout tab's edits (`ui::screens::pad_presets`) while the controller
/// menu is open. The menu opening (`PAD_SNAPSHOT`) forgets them.
#[derive(Debug, Clone, Default, PartialEq)]
struct PadEdits {
    /// The edits not yet saved: the preset edited, by its settings name,
    /// and its bindings with the edits (`PAD_PRESET_EDIT`). Neither the
    /// preset nor the bindings in use change until they are saved
    /// (`PAD_PENDING_SAVE`).
    pending: Option<(String, BTreeMap<String, String>)>,
    /// The custom presets edits were saved into that the bindings in use
    /// did not take, by their numbers, the last saved last. A preset
    /// applied since (`PAD_PRESET`) is not among them.
    unapplied: Vec<usize>,
    /// The menu's last save (`ViewModel::pad_saved`).
    saved: Option<(u32, PadSaved, String)>,
    /// The preset whose page the Layout tab shows (`PAD_PAGE`), which the
    /// Bindings tab shows too.
    shown: String,
    /// The bindings screens show the "With guns" bindings
    /// (`ui::screens::key_mapping::GUN_VIEW`, `ViewModel::gun_view`).
    gun_view: bool,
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

const DEFAULTS: [(&str, &str); 96] = [
    ("mouse.sensitivity", "0.50"),
    ("pad.sensitivity", "0.50"),
    (ui::screens::options::ADS_SENSITIVITY, "1"),
    (ui::screens::options::LOOK_CURVE, "nonlinear"),
    ("pad.invert", "false"),
    ("pad.deadzone", "0.13"),
    (ui::screens::options::HOLD_TIME, "200"),
    ("pad.rumble", "true"),
    (ui::screens::options::CROUCH_TOGGLE, "false"),
    (
        ui::screens::options::PAD_TYPE,
        ui::screens::options::PAD_TYPE_AUTO,
    ),
    (ui::screens::options::INPUT_DEVICES, "auto"),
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
    ("display.low_latency", "on"),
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
    (AIM_SIGHTS, "true"),
    (PISTOL_GRIP, "one"),
    (LOW_READY_AUTO, "4"),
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

/// Whether [Aim] raises a gun to the eye in the first-person view
/// (`fp_hands::sights_on`): `true` or `false`, true while unset.
const AIM_SIGHTS: &str = ui::screens::options::AIM_SIGHTS;
/// How a single pistol is held in the first-person view, at the hip and at
/// the sights alike (`fp_hands::pistol_grip`): `two` or `one`, one while
/// unset.
const PISTOL_GRIP: &str = ui::screens::options::PISTOL_GRIP;
/// How many seconds a player's own gun waits, out of a fight, before it
/// goes to the low ready by itself (`fp_hands::low_ready_after_ms`): `4`,
/// `6`, `8`, `10` or `off`, 4 while unset.
const LOW_READY_AUTO: &str = ui::screens::options::LOW_READY_AUTO;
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

/// The combat mode `kjk play --combat-mode` holds for its run over the
/// setting, unsaved, until the options change it.
static HELD_COMBAT_MODE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Holds `mode` for this run over the `game.combat_mode` setting
/// (`HELD_COMBAT_MODE`); call before settings are first read.
pub fn hold_combat_mode(mode: String) {
    let _ = HELD_COMBAT_MODE.set(mode);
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
/// too, 0% to 150% (`ads_percent`). The release candidates of v0.26.0 also
/// moved Camera Follow from Loose to Tight here. Tight is the default, and
/// `camera_tune::retire_old_defaults` moves a file of v0.25.0 still on
/// Loose to it.
/// Layout 15 gave LB with the D-pad's right to Kick, as `main` binds it,
/// and moved Saber style off it onto the camera's orbit chord, LB with the
/// D-pad's left, which the two share (`ADDED_15`).
/// Layout 16 gave the controller held chords (`pad::Chord::held`): the
/// power wheel moved to RB held, Lock-On from the right stick's click to RB
/// clicked, and Saber style off the orbit's chord back to the right stick's
/// click (`ADDED_16`). The orbit stays on LB with the D-pad's left.
/// Layout 17 moved Kick from LB with the D-pad's right to LB with RB
/// clicked (`MOVED_17`, `kick_on_bumpers`), which leaves LB with the D-pad's
/// right free.
/// Layout 18 added Previous power and Next power (`ADDED_18`), which step
/// the open power wheel, on the D-pad's down and up, in place of LB's
/// press, which steps it no more there and blocks, and the wheel's own
/// Previous and Next interaction, on the D-pad's left and right, which swap
/// the interaction there in place of the usual two. They share their
/// buttons with the actions outside the wheel (`shares`), so every
/// file takes them, a saved custom preset too: one that names none of them has
/// them on their defaults (`with_custom`), and no step changes it.
/// Layout 19 moved seven controller chords (`MOVED_19`): Kick to RB
/// clicked, Lock-On to the right stick's click, Saber style to the D-pad's
/// down, Draw or holster to LB with the D-pad's down clicked, the orbit to
/// it held, Security to LB with the D-pad's left and Follow to LB with the
/// D-pad's right. It cut the presets to Default
/// and Quick Saber Style Swap. Bindings in use that were the defaults of
/// layout 18 take the new ones; any others keep every binding as it was
/// (`new_defaults`), and a removed preset they came from is forgotten.
/// Layout 20 made the controller's new defaults (`MOVED_20`): Select
/// tapped is Equipment and held the map (the inventory has no button),
/// the D-pad's up tapped switches weapons and held holsters, its down held
/// is the next Form, LB with RB tapped is Next feat, LB with the left
/// stick's click Solo, LB with the D-pad's up View tapped and Free look
/// held, LB with its down Swap shoulder tapped and Switch combat mode held,
/// LB with Select held the action bar's setup, and with a gun LB with the
/// right stick's click swaps the shoulder. It cut the presets to Default
/// and LT Block. Bindings in use that were the defaults of layout 19 take
/// the new ones; any others keep every binding as it was
/// (`new_defaults_20`). Bindings that were, or came from, a removed preset
/// (the two Quick Saber Style Swaps) are kept as a saved custom preset of
/// that name in the first empty slot (`carry_removed`).
const KEY_LAYOUT: (&str, &str) = ("keys.layout", "20");

/// The controller bindings layout 20 moved or gave a default, each by its
/// setting's name as a preset names it (`preset_key`) with the default it
/// had before (`none` for none, `same` for no "With guns" binding).
const MOVED_20: [(&str, &str); 14] = [
    ("inventory", "Select"),
    ("equipment", "none"),
    ("map", "none"),
    ("switch_weapons", "LB+DPadUp"),
    ("holster", "LB+DPadDown"),
    ("next_form", "LB+LeftThumb"),
    ("next_feat", "DPadUp"),
    ("solo", "LB+LeftTrigger2"),
    ("view", "none"),
    ("orbit", "LB+DPadDown:Hold"),
    ("swap_shoulder", "none"),
    ("switch_combat_mode", "none"),
    ("bar_setup", "none"),
    ("pad_gun.swap_shoulder", "same"),
];

/// A removed built-in preset (`REMOVED_20`): its name, its bindings and
/// the name of the saved preset that keeps it.
type Removed = (
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static str,
);

/// The built-in presets layout 20 removed, by their settings names, with
/// their bindings over layout 19's defaults and the name a file keeps
/// them by as a saved custom preset (`carry_removed`), short enough for a
/// preset's name (`PRESET_NAME_LONGEST`).
const REMOVED_20: [Removed; 2] = [
    (
        "quick_saber_style",
        &[
            ("lock_on", "RightTrigger"),
            ("kick", "LB+RightTrigger"),
            ("saber_style", "RightThumb"),
            ("holster", "DPadDown"),
            ("pad_gun.saber_style", "same"),
        ],
        "Quick Saber Swap",
    ),
    (
        "quick_saber_swap_alt",
        &[
            ("lock_on", "RightThumb"),
            ("kick", "LB+RightTrigger"),
            ("saber_style", "RightTrigger"),
            ("holster", "DPadDown"),
        ],
        "Quick Saber Swap Alt",
    ),
];

/// The controller chords layout 19 moved, each with the default it had
/// before (`new_defaults`).
const MOVED_19: [(&str, &str); 7] = [
    ("lock_on", "RightTrigger"),
    ("kick", "LB+RightTrigger"),
    ("saber_style", "RightThumb"),
    ("orbit", "LB+DPadLeft"),
    ("follow", "LB+RightThumb"),
    ("holster", "DPadDown"),
    ("security", "LB+DPadDown"),
];

/// The settings' names of the actions layout 18 added.
const ADDED_18: [&str; 4] = [
    "previous_power",
    "next_power",
    "wheel_previous_interaction",
    "wheel_next_interaction",
];

/// The controller chord layout 17 moved: Kick, with the default it had
/// before.
const MOVED_17: (&str, &str) = ("kick", "LB+DPadRight");

/// The presets of layouts 16 to 18 whose power wheel was a click of RB,
/// where Kick stays on its chord before layout 17 (`kick_on_bumpers`), by
/// their settings names. Layout 19 removed them.
const KICK_KEPT_17: [&str; 2] = ["wheel_first", "wheel_first_alt"];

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
            AIM_SIGHTS,
            LOW_READY_AUTO,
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
            ui::screens::options::PAD_TYPE,
            crate::aim_assist_tune::ON,
            ui::screens::options::INPUT_DEVICES,
        ],
        "options_aim_assist" => &crate::aim_assist_tune::TUNING_KEYS,
        "options_aim_hip" => &crate::aim_assist_tune::HIP_KEYS,
        "options_aim_ads" => &crate::aim_assist_tune::ADS_KEYS,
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
            "display.low_latency",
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
        // with them (`crate::display::recover`), `kjk --reset-display`.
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
            .chain(crate::aim_assist_tune::DEFAULTS)
            .chain(ui::feedback::defaults())
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        for (_, name, _, key, _) in ACTIONS {
            let key = key.map_or_else(|| UNBOUND.to_string(), Input::name);
            values.insert(format!("key.{name}"), key);
        }
        values.insert(KEY_LAYOUT.0.into(), KEY_LAYOUT.1.into());
        values.insert(
            camera_tune::REVISION.0.into(),
            camera_tune::REVISION.1.into(),
        );
        values
    }

    /// The defaults alone: no file, no path, nothing saved.
    /// The keyboard's and the mouse's bindings and the mouse's settings as
    /// the defaults have them (`ui::vm::ViewModel::key_defaults`,
    /// `mouse_defaults`), for Mouse and Keyboard's Default and its rows.
    pub fn keys_defaults() -> (Vec<KeyRow>, Vec<(String, String)>) {
        let defaults = Settings::defaults();
        let mouse = [
            ui::screens::key_mapping::MOUSE_SENSITIVITY,
            ui::screens::key_mapping::MOUSE_INVERT,
        ]
        .into_iter()
        .filter_map(|key| Some((key.to_string(), defaults.value(key)?.to_string())))
        .collect();
        (defaults.rows(), mouse)
    }

    pub fn defaults() -> Settings {
        Settings {
            values: Settings::default_values(),
            path: None,
            held_rules: HELD_RULES.get().copied(),
            pad_snapshot: None,
            pad_edits: PadEdits::default(),
            held_combat_mode: HELD_COMBAT_MODE.get().cloned(),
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
                    // The controller bindings as the file has them, to tell the
                    // actions the steps below leave without a button.
                    let before: BTreeMap<String, String> = (read.iter())
                        .filter(|(key, _)| key.starts_with("pad."))
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect();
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
                        | retire_coop_unpause(&mut read)
                        | retire_pad_customs(&mut read)
                        | clean_pad_names(&mut read);
                    changed |= camera_tune::retire_same(&mut read)
                        | camera_tune::retire_old_defaults(&mut read);
                    changed |= note_pad_unbound(&before, &mut read);
                    settings.values.extend(read);
                    changed |= settings.stray_modifier();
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
        let known = self
            .value(crate::aim_assist_tune::PRESET)
            .is_none_or(|name| {
                name == "custom" || crate::aim_assist_tune::preset_values(name).is_some()
            });
        if !known {
            let preset = crate::aim_assist_tune::preset_named(|name| self.value(name));
            self.values
                .insert(crate::aim_assist_tune::PRESET.into(), preset.into());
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
            pad_snapshot: None,
            pad_edits: PadEdits::default(),
            held_combat_mode: None,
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
        let rays = crate::render_options::available();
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

    /// `key` set to `value` (`apply_change`). A change to the controller's
    /// bindings also notes the preset they match, before and after it, as
    /// the preset the bindings come from (`pad_base_name`). That preset is
    /// kept in the file (`PAD_BASE`) and written only when it changes.
    pub fn apply(&mut self, key: &str, value: &str) {
        // The bindings screens' switch to the "With guns" bindings: no
        // binding changes.
        if key == GUN_VIEW {
            self.pad_edits.gun_view = value == "true";
            return;
        }
        // The Layout tab's page, for the Bindings tab: no binding changes.
        if key == PAD_PAGE {
            self.pad_edits.shown = value.to_string();
            return;
        }
        // Mouse and Keyboard's Save: its edits are in the settings
        // already, and kept. Noted for its note and the pad's pulse.
        if key == KEYS_SAVED {
            self.note_saved(PadSaved::Keys, "");
            self.save();
            return;
        }
        // A preset applied is the one both tabs show.
        if key == PAD_PRESET {
            self.pad_edits.shown = value.to_string();
        }
        let pad = key == "reset"
            || key.starts_with("pad.")
            || key.starts_with(PAD_GUN_PREFIX)
            || key.starts_with(MODPAD_PREFIX);
        if !pad {
            self.apply_change(key, value);
            return;
        }
        // A change may apply others on its way, as a preset's edit does
        // (by `apply_change`, so that only this outer change notes the
        // preset), and the preset noted before it is put back when the
        // bindings match none after it.
        let before = match self.value(PAD_BASE) {
            Some(base) if !base.is_empty() => base.to_string(),
            _ => self.pad_preset_name(),
        };
        self.apply_change(key, value);
        let matched = self.pad_preset_name();
        let base = if matched.is_empty() { before } else { matched };
        if self.value(PAD_BASE).unwrap_or("") != base {
            if base.is_empty() {
                self.values.remove(PAD_BASE);
            } else {
                self.values.insert(PAD_BASE.into(), base);
            }
            self.save();
        }
    }

    /// The controller preset the bindings in use come from
    /// (`ui::vm::ViewModel::pad_base`): the preset they match, else the
    /// one they last matched before a binding was changed (`PAD_BASE`,
    /// kept across a restart), while it is still a preset, else Default.
    /// A file from before the preset was kept gives Default. The Layout
    /// tab shows the bindings in use on this preset's page.
    pub fn pad_base_name(&self) -> String {
        let matched = self.pad_preset_name();
        if !matched.is_empty() {
            return matched;
        }
        let base = self.value(PAD_BASE).unwrap_or("");
        let known = pad_preset_bindings(base).is_some()
            || ui::screens::key_mapping::custom_number(base)
                .is_some_and(|number| self.pad_custom_saved(number));
        if known {
            base.to_string()
        } else {
            PAD_PRESETS[0].0.to_string()
        }
    }

    /// `key` set to `value`; `reset` puts a page's settings (or `keys`, or
    /// the pad's chords, `pad`) back. Keys must name a key a binding may
    /// use, chords a chord (or `none`).
    fn apply_change(&mut self, key: &str, value: &str) {
        // The controller binds no Crouch (toggle), nor a join request's
        // answers, nor Free look's second key (`PAD_UNSHOWN`).
        if pad_action(key).is_some_and(|action| PAD_UNSHOWN.contains(&action)) {
            warn!(
                "{key}: the controller binds none of it (Toggle crouch; Ready's and Quick save's chords answer a join request; Free look's second key is Orbit's more buttons)"
            );
            return;
        }
        // A chord on an unbound chord modifier (`none+South`, as a swap in
        // the key mapping moves one) is kept on the button the modifier was.
        // An action's several buttons (`pad.jump = South,RightThumb`) each
        // so, the same one named once and at most `MAX_BUTTONS` kept.
        let kept;
        let value = if pad_action(key).is_some() && value != UNBOUND {
            let modifier = self.modifier_button();
            let mut chords: Vec<String> = Vec::new();
            for part in value.split(GUN_SEPARATOR) {
                let chord = match part.strip_prefix(UNBOUND_MODIFIER_PREFIX) {
                    Some(button) => crate::pad::Chord::named(button).map(|chord| {
                        crate::pad::Chord {
                            modifier: Some(modifier),
                            ..chord
                        }
                        .name()
                    }),
                    None => Some(part.to_string()),
                };
                let Some(chord) = chord else {
                    warn!("{value}: not a chord a binding may use");
                    return;
                };
                if !chords.contains(&chord) && chords.len() < crate::pad::MAX_BUTTONS {
                    chords.push(chord);
                }
            }
            kept = chords.join(&GUN_SEPARATOR.to_string());
            kept.as_str()
        } else {
            value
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
        if key == crate::aim_assist_tune::PRESET {
            for (name, set) in crate::aim_assist_tune::preset_values(value)
                .into_iter()
                .flatten()
            {
                self.values.insert(name.into(), set.into());
            }
            self.values.insert(key.into(), value.into());
            self.save();
            return;
        }
        if crate::aim_assist_tune::in_preset(key) {
            self.values.insert(key.into(), value.into());
            let preset = crate::aim_assist_tune::preset_named(|name| self.value(name));
            self.values
                .insert(crate::aim_assist_tune::PRESET.into(), preset.into());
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
        // A controller preset puts the game's own pad bindings and the
        // chord modifier back to their defaults, then sets the preset's
        // own bindings. Mods' bindings stay as they are.
        if key == PAD_PRESET {
            let saved = ui::screens::key_mapping::custom_number(value)
                .filter(|number| self.pad_custom_saved(*number))
                .map(|number| self.pad_custom(number));
            let built_in = pad_preset_bindings(value);
            if saved.is_none() && built_in.is_none() {
                warn!("{value}: no controller preset of that name");
                return;
            }
            // A saved preset holds every binding of the game's own
            // actions as it was saved.
            let mods = self.mod_pad_bindings();
            self.set_pad_bindings(saved.unwrap_or_else(BTreeMap::new));
            self.values.extend(mods);
            for (name, chord) in built_in.unwrap_or(&[]) {
                self.values.insert(preset_key(name), (*chord).into());
            }
            self.pad_snapshot = Some(self.pad_bindings());
            self.forget_unapplied(value);
            self.save();
            return;
        }
        // The controller's bindings saved into the custom preset's slot
        // the value names, over what it held.
        if key == PAD_PRESET_SAVE {
            let Some(number) = ui::screens::key_mapping::custom_number(value) else {
                warn!("{value}: no custom controller preset to save into");
                return;
            };
            let over = self.pad_custom_saved(number);
            self.note_saved(if over { PadSaved::Over } else { PadSaved::As }, value);
            let bindings = self.pad_bindings();
            self.set_pad_custom(number, &bindings);
            self.pad_snapshot = Some(bindings);
            self.forget_unapplied(value);
            self.save();
            return;
        }
        // An edit on the Layout tab: the preset named on the first line
        // (built-in or saved) takes each change after it as the bindings
        // in use would, into the edits not yet saved (`PadEdits::pending`).
        // Further edits of the same preset add to them. Neither the preset
        // nor the bindings in use change. A mod's binding belongs to no
        // preset, so a change to one is made in use at once, as on the
        // Bindings list.
        if key == PAD_PRESET_EDIT {
            let mut lines = value.lines();
            let Some(target) = lines.next() else {
                warn!("a controller preset's edit names its preset");
                return;
            };
            let kept = (self.pad_edits.pending.as_ref())
                .filter(|(preset, _)| preset == target)
                .map(|(_, bindings)| bindings.clone());
            let Some(base) = kept.or_else(|| self.preset_bindings(target)) else {
                warn!("{target}: no controller preset of that name to edit");
                return;
            };
            let mut edited = Settings::defaults();
            edited.set_pad_bindings(base);
            for (name, value) in lines.filter_map(|line| line.split_once('\t')) {
                if name.starts_with(MODPAD_PREFIX) {
                    self.apply_change(name, value);
                } else if name == PAD_MODIFIER
                    || pad_action(name).is_some()
                    || pad_gun_action(name).is_some()
                {
                    edited.apply_change(name, value);
                }
            }
            let mut bindings = edited.pad_bindings();
            bindings.retain(|name, _| !name.starts_with(MODPAD_PREFIX));
            // Edits changed back to what the preset holds leave nothing
            // waiting: the page is the preset's own again, with nothing to
            // save or ask about.
            let stored = self.preset_bindings(target).map(|mut stored| {
                stored.retain(|name, _| !name.starts_with(MODPAD_PREFIX));
                stored
            });
            self.pad_edits.pending =
                (stored.as_ref() != Some(&bindings)).then(|| (target.to_string(), bindings));
            return;
        }
        // The edits not yet saved, saved into the custom preset the value
        // names, over what it held. The bindings in use take them where
        // the preset edited or the one saved into was in use; else the
        // preset saved into is noted as not applied
        // (`PadEdits::unapplied`).
        if key == PAD_PENDING_SAVE {
            let Some(number) = ui::screens::key_mapping::custom_number(value) else {
                warn!("{value}: no custom controller preset to save into");
                return;
            };
            let Some((from, bindings)) = self.pad_edits.pending.take() else {
                warn!("no controller preset's edits to save");
                return;
            };
            let how = if from == value {
                PadSaved::To
            } else if self.pad_custom_saved(number) {
                PadSaved::Over
            } else if ui::screens::key_mapping::custom_number(&from).is_some() {
                PadSaved::New
            } else {
                PadSaved::As
            };
            self.note_saved(how, value);
            let matched = self.pad_preset_names();
            let in_use = matched.iter().any(|name| *name == from || name == value);
            self.set_pad_custom(number, &bindings);
            self.pad_edits.unapplied.retain(|saved| *saved != number);
            if in_use {
                let mods = self.mod_pad_bindings();
                self.set_pad_bindings(bindings);
                self.values.extend(mods);
                self.pad_snapshot = Some(self.pad_bindings());
            } else {
                self.pad_edits.unapplied.push(number);
            }
            self.save();
            return;
        }
        // The edits not yet saved dropped.
        if key == PAD_PENDING_DISCARD {
            self.pad_edits.pending = None;
            return;
        }
        // The controller menu opening notes the bindings Discard goes
        // back to, and Discard puts them back. It forgets the Layout tab's
        // edits of the menu's last visit.
        if key == PAD_SNAPSHOT {
            self.pad_snapshot = Some(self.pad_bindings());
            self.pad_edits = PadEdits::default();
            return;
        }
        if key == PAD_RESTORE {
            if let Some(kept) = self.pad_snapshot.clone() {
                self.set_pad_bindings(kept);
                self.save();
            }
            return;
        }
        // A saved preset deleted: its slot is emptied, and the other
        // slots stay as they are.
        if key == PAD_PRESET_DELETE {
            let Some(number) = ui::screens::key_mapping::custom_number(value)
                .filter(|number| self.pad_custom_saved(*number))
            else {
                warn!("{value}: no saved controller preset of that name");
                return;
            };
            let prefix = custom_key(number, "");
            self.values.retain(|name, _| !name.starts_with(&prefix));
            self.forget_unapplied(value);
            if self
                .pad_edits
                .pending
                .as_ref()
                .is_some_and(|(preset, _)| preset == value)
            {
                self.pad_edits.pending = None;
            }
            self.save();
            return;
        }
        // A saved preset renamed. The name is kept as `key_mapping::preset_name`
        // makes it, and an empty one, or the slot's own, gives the preset
        // its slot's name back. Its bindings stay as they are.
        if key == PAD_PRESET_RENAME {
            let (preset, name) = value.split_once('\n').unwrap_or((value, ""));
            let Some(number) = ui::screens::key_mapping::custom_number(preset)
                .filter(|number| self.pad_custom_saved(*number))
            else {
                warn!("{preset}: no saved controller preset to rename");
                return;
            };
            let name = ui::screens::key_mapping::preset_name(name);
            let key = custom_key(number, PAD_CUSTOM_NAME);
            if name.is_empty() || name == ui::screens::key_mapping::slot_name(number) {
                self.values.remove(&key);
            } else {
                self.values.insert(key, name);
            }
            self.save();
            return;
        }
        // A held chord on the chord modifier is refused: the modifier only
        // makes chords, so it has no click or hold of its own.
        if pad_action(key).is_some()
            && (value.split(GUN_SEPARATOR))
                .filter_map(crate::pad::Chord::named)
                .any(|chord| {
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
                self.values
                    .retain(|name, _| !name.starts_with(KEY_GUN_PREFIX));
            }
            ("reset", "pad") => {
                self.values.remove(PAD_MODIFIER);
                self.values.remove(PAD_MODIFIER_UNBOUND);
                for (_, name, ..) in ACTIONS {
                    self.values.remove(&format!("pad.{name}"));
                    self.values.remove(&format!("{PAD_GUN_PREFIX}{name}"));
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
                if keys.contains(&ui::screens::combat_options::COMBAT_MODE_KEY) {
                    self.held_combat_mode = None;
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
                if keys
                    .iter()
                    .any(|key| crate::aim_assist_tune::in_preset(key))
                {
                    let preset = crate::aim_assist_tune::preset_named(|name| self.value(name));
                    self.values
                        .insert(crate::aim_assist_tune::PRESET.into(), preset.into());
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
                    self.apply_change(PAD_MODIFIER, was);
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
                    && (chord.split(GUN_SEPARATOR)).any(|part| mod_pad_chord(part).is_none())
                    && !(name.starts_with(MODPAD_PREFIX) && mod_pad_chord(chord).is_some()) =>
            {
                warn!("{chord}: not a chord a binding may use");
                return;
            }
            // "Same as all weapons", which unbinding with a gun is too (no
            // "With guns" binding is ever none): kept as `same` only where a
            // preset's default gives the action an override (`pad::GUN`,
            // `KEY_GUN`), which it then does not keep; elsewhere no setting
            // says it.
            (name, value)
                if (value == GUN_SAME || value == UNBOUND || value.is_empty())
                    && (pad_gun_action(name).is_some() || key_gun_action(name).is_some()) =>
            {
                let defaulted = pad_gun_action(name).is_some_and(|action| {
                    !crate::pad::PadMap::defaults().gun_chords(action).is_empty()
                }) || key_gun_action(name)
                    .is_some_and(|action| KeyMap::defaults().gun_binding(action).is_some());
                if defaulted {
                    self.values.insert(name.to_string(), GUN_SAME.to_string());
                } else {
                    self.values.remove(name);
                }
            }
            (name, value)
                if pad_gun_action(name).is_some() && gun_chords_named(value).is_none() =>
            {
                warn!("{value}: not a chord a binding may use");
                return;
            }
            (name, value) if key_gun_action(name).is_some() && Binding::named(value).is_none() => {
                warn!("{value}: not a key a binding may use");
                return;
            }
            (name, value) => {
                if name == SABER_RULES {
                    self.held_rules = None;
                }
                if name == ui::screens::combat_options::COMBAT_MODE_KEY {
                    self.held_combat_mode = None;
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
                .filter(|(action, ..)| !KEY_UNSHOWN.contains(action))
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
            self.key_guns(),
        )
    }

    /// The keyboard's "With guns" overrides (`KeyMap::gun_binding`): the
    /// defaults (`KEY_GUN`, none) alone. The keyboard and mouse have one
    /// binding an action and no "With guns" layer, so a file's
    /// `key_gun.<action>` (left by an earlier build, or made by hand) is
    /// not read: it would change what a key does with a gun where no
    /// screen shows it or can undo it.
    fn key_guns(&self) -> BTreeMap<Action, Binding> {
        KEY_GUN
            .iter()
            .map(|(action, input)| (*action, Binding::from(*input)))
            .collect()
    }

    pub fn mouse(&self) -> MouseFeel {
        let sensitivity = self
            .values
            .get("mouse.sensitivity")
            .and_then(|value| value.parse::<f32>().ok())
            .filter(|sensitivity| !sensitivity.is_nan())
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

    /// A chord modifier edited by hand in the file (`pad.modifier` on
    /// another button while the chords still name the left bumper as
    /// theirs) goes back to the left bumper, with a warning: the menu's own
    /// change of modifier trades the two buttons' bindings
    /// (`migrate_pad_modifier`), so a file it wrote has the left bumper's
    /// chords on the new modifier. One with chords on the left bumper and
    /// none on its modifier was edited by hand. Without
    /// this the "LB+..." chords stayed on the left bumper in play while the
    /// menus and the HUD named them on the new modifier. Whether it changed
    /// anything.
    fn stray_modifier(&mut self) -> bool {
        let modifier = self.modifier_button();
        if modifier == crate::pad::DEFAULT_MODIFIER || self.modifier_unbound() {
            return false;
        }
        let pads = self.pads();
        let on = |button| {
            ACTIONS.iter().any(|(action, ..)| {
                (pads.chords(*action).iter().chain(pads.gun_chords(*action)))
                    .any(|chord| chord.modifier == Some(button))
            })
        };
        if !on(crate::pad::DEFAULT_MODIFIER) || on(modifier) {
            return false;
        }
        warn!(
            "pad.modifier: {} is not the modifier the controller chords were saved with; the left bumper stands",
            crate::pad::button_name(modifier)
        );
        self.values.remove(PAD_MODIFIER);
        self.values.remove(PAD_MODIFIER_UNBOUND);
        true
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
        // Every button an action has (`PadMap::more`) moves the same way.
        for (action, name, ..) in ACTIONS {
            let chords = current.chords(action);
            if chords.is_empty() {
                continue;
            }
            let moved: Vec<crate::pad::Chord> = (chords.iter())
                .map(|chord| crate::pad::Chord {
                    modifier: chord.modifier.map(swap),
                    button: swap(chord.button),
                    held: chord.held,
                })
                .collect();
            if moved != chords {
                self.values.insert(
                    format!("pad.{name}"),
                    gun_chords_name(&moved, crate::pad::Chord::name),
                );
            }
        }
        // The "With guns" bindings move with it too.
        for (action, name, ..) in ACTIONS {
            let chords = current.gun_chords(action);
            let moved: Vec<crate::pad::Chord> = (chords.iter())
                .map(|chord| crate::pad::Chord {
                    modifier: chord.modifier.map(swap),
                    button: swap(chord.button),
                    held: chord.held,
                })
                .collect();
            if moved.as_slice() != chords {
                self.values.insert(
                    format!("{PAD_GUN_PREFIX}{name}"),
                    gun_chords_name(&moved, crate::pad::Chord::name),
                );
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
            let preset = preset_map(bindings);
            preset.same_bindings(&pads).then_some(*name)
        })
    }

    /// The names of every preset the pad's bindings match
    /// (`ui::vm::ViewModel::pad_matched`): built-in ones first, then saved
    /// ones in their slots' order (`custom_1`).
    pub fn pad_preset_names(&self) -> Vec<String> {
        let pads = self.pads();
        let built_in = PAD_PRESETS.iter().filter_map(|(name, bindings)| {
            let preset = preset_map(bindings);
            preset.same_bindings(&pads).then(|| (*name).to_string())
        });
        let saved = (1..=PAD_CUSTOM_MAX)
            .filter(|number| self.pad_custom_saved(*number))
            .filter(|number| self.with_custom(*number).pads().same_bindings(&pads))
            .map(ui::screens::key_mapping::custom_name);
        built_in.chain(saved).collect()
    }

    /// The name of the preset the pad's bindings match
    /// (`ui::vm::ViewModel::pad_preset`): a built-in one's, else a saved
    /// one's (`custom_1`), else empty. Where two saved presets hold the same
    /// bindings, the first is named.
    pub fn pad_preset_name(&self) -> String {
        if let Some(name) = self.pad_preset() {
            return name.to_string();
        }
        let pads = self.pads();
        (1..=PAD_CUSTOM_MAX)
            .filter(|number| self.pad_custom_saved(*number))
            .find(|number| self.with_custom(*number).pads().same_bindings(&pads))
            .map_or_else(String::new, ui::screens::key_mapping::custom_name)
    }

    /// Every pad binding and the chord modifier put back to their
    /// defaults, and then `bindings` set, each by its setting
    /// (`pad_bindings`).
    fn set_pad_bindings(&mut self, bindings: BTreeMap<String, String>) {
        self.values.remove(PAD_MODIFIER);
        self.values.remove(PAD_MODIFIER_UNBOUND);
        for (_, name, ..) in ACTIONS {
            self.values.remove(&format!("pad.{name}"));
            self.values.remove(&format!("{PAD_GUN_PREFIX}{name}"));
        }
        self.values
            .retain(|name, _| !name.starts_with(MODPAD_PREFIX));
        self.values.extend(bindings);
    }

    /// The saved preset `number` made to hold `bindings` alone. A preset
    /// holds the game's own actions, so a mod's binding among `bindings`
    /// is left out. A preset saved over keeps the name the player gave it. A name left
    /// in an empty slot (a file changed by hand) is dropped.
    fn set_pad_custom(&mut self, number: usize, bindings: &BTreeMap<String, String>) {
        let prefix = custom_key(number, "");
        let named = custom_key(number, PAD_CUSTOM_NAME);
        let kept = self
            .pad_custom_saved(number)
            .then(|| self.values.get(&named).cloned())
            .flatten();
        self.values.retain(|name, _| !name.starts_with(&prefix));
        for (name, value) in bindings {
            if !name.starts_with(MODPAD_PREFIX) {
                self.values.insert(custom_key(number, name), value.clone());
            }
        }
        if let Some(kept) = kept {
            self.values.insert(named, kept);
        }
    }

    /// Every binding the preset `name` holds (built-in, or a saved custom
    /// one), as `pad_bindings` gives them, without the mods' bindings.
    fn preset_bindings(&self, name: &str) -> Option<BTreeMap<String, String>> {
        if let Some(chords) = pad_preset_bindings(name) {
            let mut preset = Settings::defaults();
            for (action, chord) in chords {
                preset.values.insert(preset_key(action), (*chord).into());
            }
            return Some(preset.pad_bindings());
        }
        let number = ui::screens::key_mapping::custom_number(name)
            .filter(|number| self.pad_custom_saved(*number))?;
        let mut bindings = self.with_custom(number).pad_bindings();
        bindings.retain(|name, _| !name.starts_with(MODPAD_PREFIX));
        Some(bindings)
    }

    /// The custom preset `name` no longer noted as saved but not applied
    /// (`PadEdits::unapplied`).
    fn forget_unapplied(&mut self, name: &str) {
        if let Some(number) = ui::screens::key_mapping::custom_number(name) {
            self.pad_edits.unapplied.retain(|saved| *saved != number);
        }
    }

    /// The controller menu's last save (`ui::vm::ViewModel::pad_saved`), and
    /// the preset whose page both tabs show (`ui::vm::ViewModel::pad_page`).
    pub fn pad_saved(&self) -> (Option<(u32, PadSaved, String)>, String) {
        (self.pad_edits.saved.clone(), self.pad_edits.shown.clone())
    }

    /// Whether the controller menu shows the "With guns" bindings
    /// (`ui::vm::ViewModel::gun_view`).
    pub fn gun_view(&self) -> bool {
        self.pad_edits.gun_view
    }

    /// The Layout tab's edits not yet saved (`ui::vm::ViewModel::pad_pending`):
    /// the preset edited, by its settings name, and the controller tab's
    /// rows of its bindings with the edits.
    pub fn pad_pending(&self) -> Option<(String, Vec<KeyRow>)> {
        let (preset, bindings) = self.pad_edits.pending.as_ref()?;
        let mut edited = Settings::defaults();
        edited.set_pad_bindings(bindings.clone());
        Some((preset.clone(), edited.pad_rows()))
    }

    /// The custom presets the Layout tab's edits were saved into that the
    /// bindings in use did not take, by their settings names, the last
    /// saved last (`ui::vm::ViewModel::pad_unapplied`).
    pub fn pad_unapplied(&self) -> Vec<String> {
        (self.pad_edits.unapplied.iter())
            .map(|number| ui::screens::key_mapping::custom_name(*number))
            .collect()
    }

    /// The mods' controller bindings in use, by their settings.
    fn mod_pad_bindings(&self) -> BTreeMap<String, String> {
        self.values
            .iter()
            .filter(|(name, _)| name.starts_with(MODPAD_PREFIX))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect()
    }

    /// Whether the controller's bindings are unsaved
    /// (`ui::vm::ViewModel::pad_unsaved`): they match no preset, and are
    /// not the ones Discard goes back to.
    pub fn pad_unsaved(&self) -> bool {
        self.pad_snapshot
            .as_ref()
            .is_some_and(|kept| *kept != self.pad_bindings())
            && self.pad_preset_name().is_empty()
    }

    /// Notes a save on the controller menu for its tabs' note (`ViewModel::pad_saved`).
    fn note_saved(&mut self, how: PadSaved, preset: &str) {
        let count = self
            .pad_edits
            .saved
            .as_ref()
            .map_or(0, |(count, _, _)| *count);
        self.pad_edits.saved = Some((count + 1, how, preset.to_string()));
    }

    /// Whether the custom controller preset's slot `number` (from 1)
    /// holds a saved preset.
    pub fn pad_custom_saved(&self, number: usize) -> bool {
        (1..=PAD_CUSTOM_MAX).contains(&number)
            && self.values.contains_key(&custom_key(number, PAD_MODIFIER))
    }

    /// How many of the custom controller presets' slots hold a saved
    /// preset.
    pub fn pad_customs(&self) -> usize {
        (1..=PAD_CUSTOM_MAX)
            .filter(|number| self.pad_custom_saved(*number))
            .count()
    }

    /// The bindings the saved preset `number` holds, by their settings. A
    /// setting under the preset's name that is no binding of the game's
    /// own actions is left out. A file changed by hand may hold one, and
    /// an older file may hold a mod's binding.
    fn pad_custom(&self, number: usize) -> BTreeMap<String, String> {
        custom_bindings(&self.values, number)
    }

    /// The defaults with the saved preset `number` applied.
    fn with_custom(&self, number: usize) -> Settings {
        let mut settings = Settings::defaults();
        settings.values.extend(self.pad_custom(number));
        settings
    }

    /// The name the player gave each custom preset's slot, in order, empty
    /// where it has none or is empty (`ui::vm::ViewModel::pad_custom_names`).
    /// A name changed by hand in the file is shown as a rename would keep it.
    pub fn pad_custom_names(&self) -> Vec<String> {
        (1..=PAD_CUSTOM_MAX)
            .map(|number| {
                self.value(&custom_key(number, PAD_CUSTOM_NAME))
                    .filter(|_| self.pad_custom_saved(number))
                    .map_or_else(String::new, ui::screens::key_mapping::preset_name)
            })
            .collect()
    }

    /// The controller tab's rows of each custom preset's slot, in order,
    /// an empty slot's being none (`ui::vm::ViewModel::pad_customs`).
    pub fn pad_custom_rows(&self) -> Vec<Vec<KeyRow>> {
        (1..=PAD_CUSTOM_MAX)
            .map(|number| {
                if self.pad_custom_saved(number) {
                    self.with_custom(number).pad_rows()
                } else {
                    Vec::new()
                }
            })
            .collect()
    }

    /// Every controller binding as the key mapping's controller tab keeps
    /// it, by its setting: the chord modifier, whether it is unbound, each
    /// action's chord (`none` where it has none) and the mods' bindings. A
    /// saved preset holds these (`PAD_PRESET_SAVE`), so that it stays as it
    /// was saved whatever the defaults become.
    fn pad_bindings(&self) -> BTreeMap<String, String> {
        let map = self.pads_kept();
        let mut bindings = BTreeMap::new();
        bindings.insert(
            PAD_MODIFIER.to_string(),
            crate::pad::button_name(self.modifier_button()),
        );
        if self.modifier_unbound() {
            bindings.insert(PAD_MODIFIER_UNBOUND.to_string(), "true".to_string());
        }
        for (action, name, ..) in ACTIONS {
            if STICK.contains(&action) || PAD_UNSHOWN.contains(&action) {
                continue;
            }
            // Every button it has, joined with commas where it has more
            // than one (`pad_chords_named`).
            let chords = map.chords(action);
            let chord = if chords.is_empty() {
                UNBOUND.to_string()
            } else {
                gun_chords_name(&chords, crate::pad::Chord::name)
            };
            bindings.insert(format!("pad.{name}"), chord);
            // The "With guns" override, where it has one; `same` where a
            // preset's default would give it one it does not keep.
            let chords = map.gun_chords(action);
            let gun = if chords.is_empty() {
                (!crate::pad::PadMap::defaults().gun_chords(action).is_empty())
                    .then(|| GUN_SAME.to_string())
            } else {
                Some(gun_chords_name(chords, crate::pad::Chord::name))
            };
            if let Some(gun) = gun {
                bindings.insert(format!("{PAD_GUN_PREFIX}{name}"), gun);
            }
        }
        for (name, value) in &self.values {
            if name.starts_with(MODPAD_PREFIX) {
                bindings.insert(name.clone(), value.clone());
            }
        }
        bindings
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
        // Each action's chords as the file names them: one, or up to
        // `MAX_BUTTONS` joined with commas (`pad_chords_named`).
        let named: Vec<(Action, Option<Vec<crate::pad::Chord>>)> = ACTIONS
            .iter()
            .filter_map(|(action, name, ..)| {
                // The controller has one Crouch, which the controller
                // options' "Toggle crouch" makes hold or toggle, so a Crouch
                // (toggle) an older file binds on it is left unbound.
                if PAD_UNSHOWN.contains(action) {
                    return None;
                }
                let value = self.values.get(&format!("pad.{name}"))?;
                if value == UNBOUND {
                    return Some((*action, None));
                }
                let Some(chords) = pad_chords_named(value)
                    // Second set is no slot of its own set, nor on a face
                    // button, which its slots are on: a hand-edited
                    // "SecondSet+South" or "LB+South:Hold" for it names no
                    // chord (the Bindings list and the picker bind neither).
                    .map(|mut chords| {
                        if *action == Action::SecondSet {
                            chords.retain(|chord| {
                                chord.modifier != Some(crate::pad::SECOND_SET)
                                    && !crate::pad::SET_FACES.contains(&chord.button)
                            });
                        }
                        chords
                    })
                    .filter(|chords| !chords.is_empty())
                else {
                    warn!("pad.{name}: {value} names no chord; the default stands");
                    return None;
                };
                Some((*action, Some(chords)))
            })
            .collect();
        let named = second_set_kept(&self.values, named);
        crate::pad::PadMap::with_modifier_held(
            self.modifier_button(),
            !self.modifier_unbound(),
            (named.iter()).map(|(action, chords)| {
                (
                    *action,
                    chords.as_ref().and_then(|chords| chords.first().copied()),
                )
            }),
        )
        .with_more(
            !self.modifier_unbound(),
            (named.iter()).map(|(action, chords)| {
                (
                    *action,
                    chords
                        .as_ref()
                        .map_or_else(Vec::new, |chords| chords[1..].to_vec()),
                )
            }),
        )
        .with_gun(
            !self.modifier_unbound(),
            ACTIONS
                .iter()
                .filter(|(action, ..)| !PAD_UNSHOWN.contains(action))
                .filter_map(|(action, name, ..)| {
                    let value =
                        gun_value(&self.values, PAD_GUN_PREFIX, name, crate::pad::Chord::named)?;
                    Some((*action, value.unwrap_or_else(Vec::new)))
                }),
        )
    }

    /// The devices the game reads, as the controller page sets them
    /// (`input_devices`).
    pub fn input_devices(&self) -> crate::input_devices::InputDevices {
        crate::input_devices::InputDevices::named(
            self.values
                .get(ui::screens::options::INPUT_DEVICES)
                .map_or("auto", String::as_str),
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
                // "inf" reads as a number too: the default, as the controller
                // page shows it, not a stick dead all the way out.
                .filter(|dead| dead.is_finite())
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
            kind: self
                .values
                .get(ui::screens::options::PAD_TYPE)
                .and_then(|value| crate::pad::PadKind::chosen(value)),
        }
    }

    /// Aim assist's tuning as the controller options set it
    /// (`aim_assist::AimAssistTune`).
    pub fn aim_assist(&self) -> crate::aim_assist_tune::AimAssistTune {
        crate::aim_assist_tune::AimAssistTune::read(|key| self.values.get(key).map(String::as_str))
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

    /// Whether [Aim] raises a gun to the eye in the first-person view
    /// (`fp_hands::sights_on`), the "Aim down the sights" option.
    pub fn aim_sights(&self) -> bool {
        self.on(AIM_SIGHTS)
    }

    /// Whether a single pistol is held in both hands in the first-person
    /// view (`fp_hands::pistol_grip`), the "Pistol grip" option. Only `two`
    /// counts as two hands, so a single pistol is held in one hand until the
    /// player switches the grip.
    pub fn pistol_grip(&self) -> bool {
        self.values
            .get(PISTOL_GRIP)
            .is_some_and(|value| value == "two")
    }

    /// How long (ms) a player's own gun waits, out of a fight, before it
    /// goes to the low ready by itself (`fp_hands::low_ready_after_ms`), the
    /// "Automatic low ready" option. None while the option is off. A value
    /// that the option does not have counts as 4 seconds.
    pub fn low_ready_after_ms(&self) -> Option<u32> {
        match self.values.get(LOW_READY_AUTO).map(String::as_str) {
            Some("off") => None,
            Some("6") => Some(6000),
            Some("8") => Some(8000),
            Some("10") => Some(10_000),
            _ => Some(4000),
        }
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
        if let Some(mode) = &self.held_combat_mode {
            shown.insert(
                ui::screens::combat_options::COMBAT_MODE_KEY.into(),
                mode.clone(),
            );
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
            .filter(|value| !value.is_nan())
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
            low_latency: crate::latency::LatencyMode::named(get("display.low_latency")),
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
    pub fn effects(&self) -> crate::visual_settings::EffectsQuality {
        let value = self.values.get(EFFECTS);
        crate::visual_settings::EffectsQuality::named(value.map_or("high", String::as_str))
    }

    /// Live reactive visual settings built from the saved values without env overrides.
    pub(crate) fn visual_settings_without_env(&self) -> crate::visual_settings::VisualSettings {
        use crate::visual_settings::{
            BLOOM_BASE, BLOOM_RANGE, EXPOSURE_RANGE, OverlayKey, RT_GI_RANGE, STRENGTH_RANGE,
            SsrQuality, TonemapMode, VOLUMETRICS_RANGE, VisualSettings, VolumetricsQuality,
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
            bloom_strength: (BLOOM_BASE * bloom_scale).clamp(BLOOM_RANGE.0, BLOOM_RANGE.1),
            exposure_bias: f32_or(
                "display.exposure_bias",
                0.0,
                EXPOSURE_RANGE.0,
                EXPOSURE_RANGE.1,
            ),
            dark_room_light: f32_or("display.dark_room_light", 0.0, 0.0, 2.0),
            pbr: bool_or("display.pbr", true),
            pbr_specular: f32_or(
                "display.pbr_specular",
                1.0,
                STRENGTH_RANGE.0,
                STRENGTH_RANGE.1,
            ),
            ao_quality: self.ambient_occlusion(),
            ao_strength: f32_or(
                "display.ao_strength",
                1.0,
                STRENGTH_RANGE.0,
                STRENGTH_RANGE.1,
            ),
            contact_shadows: bool_or("display.contact_shadows", true),
            modern_water: get("display.water").is_none_or(|v| {
                let v = v.trim();
                !v.eq_ignore_ascii_case("classic")
                    && !v.eq_ignore_ascii_case("off")
                    && !v.eq_ignore_ascii_case("false")
                    && v != "0"
            }),
            ssr_quality: get("display.ssr").map_or(SsrQuality::Full, SsrQuality::named),
            ssr_strength: f32_or(
                "display.ssr_strength",
                1.0,
                STRENGTH_RANGE.0,
                STRENGTH_RANGE.1,
            ),
            volumetrics_quality: get("display.volumetrics")
                .map_or(VolumetricsQuality::High, VolumetricsQuality::named),
            volumetrics_strength: f32_or(
                "display.volumetrics_strength",
                1.0,
                VOLUMETRICS_RANGE.0,
                VOLUMETRICS_RANGE.1,
            ),
            soft_particles: bool_or("display.soft_particles", true),
            rt_direct: crate::render_options::rt_direct_mode_from(true, get("display.rt_direct")),
            rt_gi: bool_or("display.rt_gi", true),
            rt_gi_strength: f32_or("display.rt_gi_strength", 1.0, RT_GI_RANGE.0, RT_GI_RANGE.1),
            rt_reflections: bool_or("display.rt_reflections", true),
            overlay_key: get("display.overlay_key").map_or(OverlayKey::Off, OverlayKey::named),
        }
    }

    /// Live reactive visual settings with startup `KJK_*` overrides applied.
    pub fn visual_settings(&self) -> crate::visual_settings::VisualSettings {
        self.visual_settings_in(&crate::visual_settings::AreaVisual::default())
    }

    /// The visual settings in an area whose look file tunes `area`, with the
    /// `KJK_*` overrides over both (`visual_settings::resolve`).
    pub fn visual_settings_in(
        &self,
        area: &crate::visual_settings::AreaVisual,
    ) -> crate::visual_settings::VisualSettings {
        crate::visual_settings::resolve(self.visual_settings_without_env(), area)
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
    /// (empty where none is bound). The actions only a controller binds
    /// (`KEY_UNSHOWN`) have none.
    pub fn rows(&self) -> Vec<KeyRow> {
        let map = self.keys();
        let gunned = map.gunned();
        ACTIONS
            .iter()
            .filter(|(action, ..)| !KEY_UNSHOWN.contains(action))
            .map(|(action, name, label, _, movement)| KeyRow {
                action: name.to_string(),
                label: label.to_string(),
                key: map.binding(*action).map_or_else(String::new, Binding::name),
                movement: *movement,
                shares: shares(*action),
                gun: map.gun_binding(*action).map(Binding::name),
                gun_key: Some(
                    gunned
                        .binding(*action)
                        .map_or_else(String::new, Binding::name),
                )
                .filter(|gun| *gun != map.binding(*action).map_or_else(String::new, Binding::name)),
                more: Vec::new(),
                also: false,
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
                    ..KeyRow::default()
                });
            }
            rows.push(KeyRow {
                action: entry.setting_key.clone(),
                label: entry.name.clone(),
                key: binding.map_or_else(String::new, Binding::name),
                movement: false,
                shares: Vec::new(),
                ..KeyRow::default()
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
                    ..KeyRow::default()
                });
            }
            rows.push(KeyRow {
                action: mod_pad_setting_key(entry),
                label: entry.name.clone(),
                key: chord.map_or_else(String::new, crate::pad::Chord::name),
                movement: false,
                shares: Vec::new(),
                ..KeyRow::default()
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
        let gunned = map.gunned();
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
            gun: None,
            gun_key: None,
            more: Vec::new(),
            also: false,
        })
        .chain(
            ACTIONS
                .iter()
                .filter(|(action, ..)| !STICK.contains(action) && !PAD_UNSHOWN.contains(action))
                .map(|(action, name, label, _, movement)| KeyRow {
                    action: name.to_string(),
                    // One Crouch, held or toggled as the controller options
                    // say (`PAD_UNSHOWN`). The saber throw, kata and
                    // ranged feat action is named by what its chord makes
                    // (`duel_alt_label`).
                    label: if *action == Action::Crouch {
                        "Crouch".to_string()
                    } else if *action == Action::DuelAltAttack {
                        duel_alt_label(&map, label).to_string()
                    } else {
                        label.to_string()
                    },
                    key: map.chord(*action).map_or_else(String::new, named),
                    movement: *movement,
                    shares: pad_shares(*action),
                    gun: Some(gun_chords_name(map.gun_chords(*action), named))
                        .filter(|gun| !gun.is_empty()),
                    more: (map.more(*action).into_iter()).map(named).collect(),
                    // None where it acts on its own buttons alone with a gun.
                    gun_key: Some(gun_chords_name(&gunned.chords(*action), named))
                        .filter(|gun| *gun != gun_chords_name(&map.chords(*action), named)),
                    also: false,
                }),
        )
        .collect()
    }
}

/// What the controller's list names the saber throw, kata and ranged feat
/// action, by what its chord makes with a blade: on the block's button
/// with the attack's (Default's LB with RT) the perfect block
/// (`PadMap::under_block_too`), on the chord modifier with the attack's
/// button while Block is elsewhere (LT Block's LB with RT) the kata
/// (`PadMap::kata_too`); a blaster fires the ranged feat on either.
/// Elsewhere its own `label`.
fn duel_alt_label<'a>(map: &crate::pad::PadMap, label: &'a str) -> &'a str {
    let chord = map.chord(Action::DuelAltAttack);
    if chord.is_some_and(|chord| map.under_block_too(Action::DuelAltAttack, chord)) {
        DUEL_UNDER_BLOCK
    } else if chord.is_some_and(|chord| map.kata_too(Action::DuelAltAttack, chord)) {
        DUEL_KATA
    } else {
        label
    }
}

/// `duel_alt_label`'s names.
const DUEL_UNDER_BLOCK: &str = "Perfect block/ranged feat";
const DUEL_KATA: &str = "Kata/ranged feat";

/// The actions the controller binds none of, besides the stick's: Crouch
/// (toggle), since the controller's one Crouch holds or toggles as the
/// controller options' "Toggle crouch" says, and the answers to a join
/// request, which are on Ready's and Quick save's chords
/// (`pad::ANSWERED_BY`), and Free look's second key (`FreeLook`), which the keys keep, as a key
/// binds one action alone: on the controller Free look (`Orbit`) takes up
/// to three buttons itself, and an older file's binding of it is one more
/// of them (`pad_unshown`).
const PAD_UNSHOWN: [Action; 4] = [
    Action::CrouchToggle,
    Action::AcceptCall,
    Action::EndCall,
    Action::FreeLook,
];

/// The actions the keyboard binds none of: the power wheel's own
/// (`pad::WHEEL_ONLY`), as the mouse wheel steps the wheel on the keyboard,
/// and its own interaction swaps work there; and the action bar's second
/// set (`Action::SecondSet`), as each of its slots has a key of its own.
const KEY_UNSHOWN: [Action; 6] = [
    crate::pad::WHEEL_ONLY[0],
    crate::pad::WHEEL_ONLY[1],
    crate::pad::WHEEL_ONLY[2],
    crate::pad::WHEEL_ONLY[3],
    crate::pad::WHEEL_ONLY[4],
    Action::SecondSet,
];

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
pub(crate) const SHARES: [[Action; 2]; 10] = [
    [Action::AltAttack, Action::Block],
    [Action::Aim, Action::AltAttack],
    [Action::Aim, Action::Block],
    [Action::SaberStyle, Action::LeaveTalk],
    [Action::SaberStyle, Action::Orbit],
    [Action::Crouch, Action::LeaveTalk],
    [Action::Ready, Action::AcceptCall],
    [Action::Follow, Action::EndCall],
    // Following while watching and the target's interactions: the D-pad's
    // right and left by default (`pad::SPECTATING_ONLY`).
    [Action::Follow, Action::NextInteraction],
    [Action::FollowPrevious, Action::PreviousInteraction],
];

/// The settings' names of the actions `action` may share a binding with.
/// The pairs of `SHARES` first, then every action that acts only while the
/// power wheel is open (`pad::WHEEL_ONLY`) for one that does not, and every
/// one that does not for one that does: their moments never meet. Two of
/// the power wheel's actions may not share.
fn shares(action: Action) -> Vec<String> {
    let wheel_only = |action: Action| crate::pad::WHEEL_ONLY.contains(&action);
    let named = |other: &Action| {
        ACTIONS
            .iter()
            .find(|(action, ..)| action == other)
            .map(|(_, name, ..)| name.to_string())
    };
    SHARES
        .iter()
        .filter(|pair| pair.contains(&action))
        .flat_map(|pair| pair.iter().filter(|other| **other != action))
        .filter_map(named)
        .chain(
            ACTIONS
                .iter()
                .map(|(other, ..)| *other)
                .filter(|other| wheel_only(*other) != wheel_only(action))
                .filter_map(|other| named(&other)),
        )
        .collect()
}

/// The settings' names of the actions `action` may share a controller
/// chord with: those of `shares`, and Leave a conversation with every
/// play action and each of them with it. Leave acts only in a
/// conversation (or a watched pazaak table), where no play action acts,
/// so a button bound to both never asks Swap or Replace about Leave and
/// never moves it. The other moments (a join request's Accept and End)
/// keep their own pairs alone. Mouse and Keyboard keeps `shares`, as on
/// main.
fn pad_shares(action: Action) -> Vec<String> {
    const APART: [Action; 2] = [Action::AcceptCall, Action::EndCall];
    let mut sharing = shares(action);
    let name = |other: Action| {
        ACTIONS
            .iter()
            .find(|(action, ..)| *action == other)
            .map(|(_, name, ..)| name.to_string())
    };
    let more: Vec<Action> = if action == Action::LeaveTalk {
        (ACTIONS.iter().map(|(other, ..)| *other))
            .filter(|other| *other != Action::LeaveTalk && !APART.contains(other))
            .collect()
    } else if APART.contains(&action) {
        Vec::new()
    } else {
        vec![Action::LeaveTalk]
    };
    for other in more.into_iter().filter_map(name) {
        if !sharing.contains(&other) {
            sharing.push(other);
        }
    }
    sharing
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
/// The settings that save the controller's bindings as a custom preset,
/// delete a saved one and change bindings of one. They are never kept
/// either, and nor are the two that note the bindings Discard goes back to
/// and put them back.
const PAD_PRESET_SAVE: &str = ui::screens::key_mapping::PAD_PRESET_SAVE;
const PAD_PRESET_DELETE: &str = ui::screens::key_mapping::PAD_PRESET_DELETE;
const PAD_PRESET_EDIT: &str = ui::screens::key_mapping::PAD_PRESET_EDIT;
const PAD_PENDING_SAVE: &str = ui::screens::key_mapping::PAD_PENDING_SAVE;
const PAD_PENDING_DISCARD: &str = ui::screens::key_mapping::PAD_PENDING_DISCARD;
const KEYS_SAVED: &str = ui::screens::key_mapping::KEYS_SAVED;
const PAD_PAGE: &str = ui::screens::key_mapping::PAD_PAGE;
use ui::vm::PadSaved;
const PAD_PRESET_RENAME: &str = ui::screens::key_mapping::PAD_PRESET_RENAME;
const PAD_SNAPSHOT: &str = ui::screens::pad_unsaved::PAD_SNAPSHOT;
const PAD_RESTORE: &str = ui::screens::pad_unsaved::PAD_RESTORE;
use ui::screens::key_mapping::PAD_CUSTOM_MAX;
/// The setting that keeps the controller preset the bindings come from
/// (`Settings::pad_base_name`), so that bindings changed from it show as
/// that preset's modified page after a restart. It is written only when
/// it changes.
pub(crate) const PAD_BASE: &str = "pad_base";
/// What the settings of a saved custom preset start with, before its
/// number: `padpreset.2.pad.jump` is Jump's chord in the second.
const PAD_CUSTOM_PREFIX: &str = "padpreset.";

/// The setting that keeps the binding `name` (`pad.jump`, `pad.modifier`)
/// of the saved preset `number`.
fn custom_key(number: usize, name: &str) -> String {
    format!("{PAD_CUSTOM_PREFIX}{number}.{name}")
}

/// The bindings the saved preset `number` holds among `values`, by their
/// settings (`Settings::pad_custom`).
fn custom_bindings(values: &BTreeMap<String, String>, number: usize) -> BTreeMap<String, String> {
    let prefix = custom_key(number, "");
    values
        .iter()
        .filter_map(|(name, value)| Some((name.strip_prefix(&prefix)?.to_string(), value.clone())))
        .filter(|(name, _)| {
            name == PAD_MODIFIER
                || name == PAD_MODIFIER_UNBOUND
                || pad_action(name).is_some()
                || pad_gun_action(name).is_some()
        })
        .collect()
}

/// The setting under a saved preset's own ones that keeps the name the
/// player gave it: `padpreset.2.name`. It is written only by a rename
/// (`PAD_PRESET_RENAME`), kept when the preset is saved over and dropped
/// with the preset when it is deleted. No binding has this name, so the
/// preset's bindings (`Settings::pad_custom`) never hold it.
const PAD_CUSTOM_NAME: &str = "name";

/// Each controller preset's bindings that differ from the defaults, by
/// action name. Every preset in `key_mapping::PAD_PRESETS` has a row.
/// - `default`: the defaults (`pad::PAD`). LB blocks and is the chord
///   modifier; LT is the alternate attack (Aim with a gun), RT attacks and
///   LB with RT is the perfect block with a blade.
/// - `lt_block`: LT blocks (Aim with a gun still), and LB is the chord
///   modifier alone, so a player blocking can jump and roll. LB with LT is
///   the alternate attack (the saber throw), and LB with RT the kata with
///   a blade (`pad::PadMap::kata_too`); LT held with RT is the perfect
///   block. The rest is Default's.
pub(crate) const PAD_PRESETS: [(&str, &[(&str, &str)]); 2] = [
    ("default", &[]),
    (
        "lt_block",
        // With a gun no button blocks here, and none needs to: blocking is a
        // blade's alone (the sim's `saber_step`), so a gun never blocks.
        &[("block", "LeftTrigger2"), ("alt_attack", "LB+LeftTrigger2")],
    ),
];

/// Each controller preset by its settings name, with the controller tab's
/// rows as that preset makes them from the defaults
/// (`ui::vm::ViewModel::pad_presets`).
pub fn pad_preset_rows() -> Vec<(String, Vec<KeyRow>)> {
    PAD_PRESETS
        .iter()
        .map(|(name, bindings)| {
            let mut settings = Settings::defaults();
            for (action, chord) in *bindings {
                settings.values.insert(preset_key(action), (*chord).into());
            }
            (name.to_string(), settings.pad_rows())
        })
        .collect()
}

/// The setting a built-in preset's entry (`PAD_PRESETS`) sets: an action's
/// `pad.<action>`, or a "With guns" binding's own (`pad_gun.<action>`).
fn preset_key(name: &str) -> String {
    if name.starts_with(PAD_GUN_PREFIX) {
        name.to_string()
    } else {
        format!("pad.{name}")
    }
}

/// The controller's map a built-in preset's entries (`PAD_PRESETS`) make
/// from the defaults, its "With guns" bindings with it.
fn preset_map(bindings: &[(&str, &str)]) -> crate::pad::PadMap {
    crate::pad::PadMap::with_modifier(
        crate::pad::DEFAULT_MODIFIER,
        bindings.iter().filter_map(|(action, chord)| {
            let action = pad_action(&format!("pad.{action}"))?;
            Some((action, crate::pad::Chord::named(chord)))
        }),
    )
    .with_gun(
        true,
        bindings.iter().filter_map(|(name, chords)| {
            let chords = gun_chords_named(chords).unwrap_or_else(Vec::new);
            Some((pad_gun_action(name)?, chords))
        }),
    )
}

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

/// The action a "With guns" override's setting (`pad_gun.<name>`,
/// `PAD_GUN_PREFIX`) names, if it names one the controller binds.
fn pad_gun_action(setting: &str) -> Option<Action> {
    let name = setting.strip_prefix(PAD_GUN_PREFIX)?;
    (ACTIONS.iter())
        .find(|(action, named, ..)| *named == name && !PAD_UNSHOWN.contains(action))
        .map(|(action, ..)| *action)
}

/// The action a keyboard "With guns" override's setting (`key_gun.<name>`)
/// names, if it names one the keys bind.
fn key_gun_action(setting: &str) -> Option<Action> {
    let name = setting.strip_prefix(KEY_GUN_PREFIX)?;
    (ACTIONS.iter())
        .find(|(action, named, ..)| *named == name && !KEY_UNSHOWN.contains(action))
        .map(|(action, ..)| *action)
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
/// of (`PAD_UNSHOWN`: Crouch (toggle), which "Toggle crouch" replaces,
/// the answers to a join request, on Ready's and Quick save's chords, and
/// Free look's old second key, which becomes one more of Free look's
/// buttons)
/// from an older file. A binding left there would hold a button no row
/// shows, and moving bindings onto the current layout would move a shown
/// binding off it.
fn pad_unshown(read: &mut BTreeMap<String, String>) -> bool {
    let mut dropped = false;
    // Free look's old second key on the controller (`FreeLook`), in the
    // bindings and in each saved preset: its chords are more of Free
    // look's own (`Orbit`), within `MAX_BUTTONS`, so that no file has two
    // rows for one thing.
    let old: Vec<String> = (read.keys())
        .filter(|name| name.ends_with("pad.free_look"))
        .cloned()
        .collect();
    // Where the file names no Free look of its own, it had its layout's
    // default (LB with the D-pad's down held in layout 19, LB with its left
    // before), not today's.
    let layout: u32 = (read.get(KEY_LAYOUT.0))
        .and_then(|saved| saved.parse().ok())
        .unwrap_or(1);
    let then_orbit = || {
        let chords = match layout {
            20.. => crate::pad::PadMap::defaults().chords(Action::Orbit),
            19 => {
                let mut settings = Settings::defaults();
                settings.values.extend(layout_19());
                settings.pads().chords(Action::Orbit)
            }
            _ => pads_then().chords(Action::Orbit),
        };
        let named: Vec<String> = chords.into_iter().map(crate::pad::Chord::name).collect();
        (!named.is_empty()).then(|| named.join(&GUN_SEPARATOR.to_string()))
    };
    for name in old {
        let Some(value) = read.remove(&name) else {
            continue;
        };
        dropped = true;
        let Some(extra) = pad_chords_named(&value).filter(|_| value != UNBOUND) else {
            continue;
        };
        let orbit_name = format!("{}pad.orbit", name.trim_end_matches("pad.free_look"));
        let orbit = read.get(&orbit_name).cloned().or_else(then_orbit);
        let mut chords = (orbit.filter(|orbit| orbit != UNBOUND))
            .and_then(|orbit| pad_chords_named(&orbit))
            .unwrap_or_else(Vec::new);
        for chord in extra {
            if !chords.contains(&chord) && chords.len() < crate::pad::MAX_BUTTONS {
                chords.push(chord);
            }
        }
        let named: Vec<String> = chords.into_iter().map(crate::pad::Chord::name).collect();
        read.insert(orbit_name, named.join(&GUN_SEPARATOR.to_string()));
    }
    for (action, name, ..) in ACTIONS {
        if PAD_UNSHOWN.contains(&action) {
            dropped |= read.remove(&format!("pad.{name}")).is_some();
        }
    }
    dropped
}

/// Drops the custom controller presets numbered past the slots there are
/// (`PAD_CUSTOM_MAX`), which builds with more of them saved.
fn retire_pad_customs(read: &mut BTreeMap<String, String>) -> bool {
    let before = read.len();
    read.retain(|name, _| {
        name.strip_prefix(PAD_CUSTOM_PREFIX)
            .and_then(|rest| rest.split_once('.'))
            .and_then(|(number, _)| number.parse::<usize>().ok())
            .is_none_or(|number| (1..=PAD_CUSTOM_MAX).contains(&number))
    });
    read.len() != before
}

/// The names the player gave the custom controller presets, as a rename
/// keeps them (`key_mapping::preset_name`), where the file was changed by
/// hand: a name is cleaned, and one that is empty or whose slot holds no
/// preset is dropped. Whether one changed.
fn clean_pad_names(read: &mut BTreeMap<String, String>) -> bool {
    let mut changed = false;
    for number in 1..=PAD_CUSTOM_MAX {
        let key = custom_key(number, PAD_CUSTOM_NAME);
        let Some(name) = read.get(&key) else {
            continue;
        };
        let clean = ui::screens::key_mapping::preset_name(name);
        let saved = read.contains_key(&custom_key(number, PAD_MODIFIER));
        if clean.is_empty() || !saved {
            read.remove(&key);
            changed = true;
        } else if clean != *name {
            read.insert(key, clean);
            changed = true;
        }
    }
    changed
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
/// the layout set. Whether it was of an older layout. No step changes a
/// saved custom preset (`padpreset.`): it keeps what the player saved.
/// Nor do the bindings in use move where they were a saved custom preset
/// (`custom_in_use`): they stay that preset, not shown as modified.
///
/// A file of the layout before the overhaul (main's, 15) then keeps the
/// controller bindings it had as a saved preset and takes today's
/// defaults (`save_original`).
fn relayout(read: &mut BTreeMap<String, String>) -> bool {
    let (changed, before_16) = relayout_steps(read);
    if let Some(had) = before_16 {
        save_original(read, had);
    }
    changed
}

/// `relayout`'s steps, each layout's in turn, without the last one for a
/// file of a layout before 16 (`save_original`): whether the file was of
/// an older layout, and for one before 16 the controller bindings it had
/// as layout 15 (`pad_binding_entries`). A file that holds a saved custom
/// preset already, which no file before 16 can, has none.
pub(crate) fn relayout_steps(
    read: &mut BTreeMap<String, String>,
) -> (bool, Option<BTreeMap<String, String>>) {
    let (key, layout) = KEY_LAYOUT;
    let saved: u32 = read
        .get(key)
        .and_then(|saved| saved.parse().ok())
        .unwrap_or(1);
    if read.get(key).is_some_and(|saved| saved == layout) {
        return (false, None);
    }
    let original = read.clone();
    let custom = custom_in_use(read, saved);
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
    // Previous and Next power (layout 18) share their buttons with any
    // other action (`shares`), so they always take their defaults.
    let placed = |name: &str| {
        (saved < 7 && (ADDED_7.contains(&name) || name == MERGED_8.0))
            || (saved < 8 && ADDED_SLOTS.contains(&name))
            || (saved < 9 && ADDED_9.contains(&name))
            || (saved < 10 && ADDED_10.contains(&name))
            || (saved < 18 && ADDED_18.contains(&name))
    };
    place_defaults(read, placed, &["key.", "pad."]);
    // A file of the layout before the overhaul (main's, 15) keeps the
    // controller bindings it had then, defaults and the player's own, as a
    // saved preset, and takes today's defaults (`save_original`). The
    // actions the older steps added are in them where they were free.
    let held =
        (1..=PAD_CUSTOM_MAX).any(|number| read.contains_key(&custom_key(number, PAD_MODIFIER)));
    let before_16 = (saved < 16 && !held).then(|| pad_binding_entries(read));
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
    // After layout 16's move, which may take the power wheel off RB
    // clicked.
    if saved < 17 {
        let unplaced = saved < 15
            && original
                .get(&format!("pad.{}", MOVED_17.0))
                .is_none_or(|chord| chord == UNBOUND);
        kick_on_bumpers(read, unplaced);
    }
    // After every older step, which bring the file to layout 18's defaults
    // (`pads_then`).
    if saved < 19 {
        new_defaults(read, &original);
    }
    if saved < 20 {
        new_defaults_20(read, custom.is_some(), &original);
    }
    // Last, the bindings in use that were a saved custom preset put back
    // as it holds them, whatever a step above moved.
    if let Some(number) = custom {
        read.extend(custom_bindings(&original, number));
    }
    read.insert(key.into(), layout.into());
    (true, before_16)
}

/// The saved custom controller preset (by its number) the bindings in use
/// of a file of layout `saved` were, as the controller's menu named them
/// under that layout (`Settings::pad_preset_name`). None where they were
/// no saved preset, or a built-in one, which that menu names first, so
/// that a file on Default moves with Default. A binding the file or a
/// preset leaves out is on its default of that layout
/// (`pad_defaults_then`). Saved presets came with layout 16, so an older
/// file holds none.
fn custom_in_use(read: &BTreeMap<String, String>, saved: u32) -> Option<usize> {
    if saved < 16 {
        return None;
    }
    let then = pad_defaults_then(saved);
    let at_layout = |bindings: BTreeMap<String, String>| {
        let mut settings = Settings::defaults();
        settings.values.extend(then.iter().cloned());
        settings.values.extend(bindings);
        settings
    };
    let in_use = at_layout(read.clone());
    let pads = in_use.pads();
    let built_in = PAD_PRESETS.iter().any(|(_, bindings)| {
        let preset = bindings
            .iter()
            .map(|(action, chord)| (preset_key(action), (*chord).to_string()))
            .collect();
        at_layout(preset).pads().same_bindings(&pads)
    });
    if built_in {
        return None;
    }
    (1..=PAD_CUSTOM_MAX)
        .filter(|number| in_use.pad_custom_saved(*number))
        .find(|number| {
            at_layout(custom_bindings(read, *number))
                .pads()
                .same_bindings(&pads)
        })
}

/// The controller chords whose default a later layout than `saved` moved,
/// each by its setting with the default it had under `saved`: Kick's
/// before layout 17 (`MOVED_17`), the seven layout 19 moved (`MOVED_19`)
/// and the bindings layout 20 moved or gave a default (`MOVED_20`).
/// A layout that moves a chord's default adds it here. Older moves are
/// left out, as no file of those layouts holds a saved preset
/// (`custom_in_use`).
fn pad_defaults_then(saved: u32) -> Vec<(String, String)> {
    let moved = std::iter::once((17, MOVED_17))
        .chain(MOVED_19.into_iter().map(|moved| (19, moved)))
        .chain(MOVED_20.into_iter().map(|moved| (20, moved)));
    let mut then: Vec<(String, String)> = Vec::new();
    // The earliest move a file of `saved` had not had yet names its default
    // then.
    for (_, (name, old)) in moved.filter(|(layout, _)| saved < *layout) {
        let setting = preset_key(name);
        if then.iter().all(|(named, _)| *named != setting) {
            then.push((setting, old.to_string()));
        }
    }
    then
}

/// The settings that put the controller's defaults back as layout 19 had
/// them (`MOVED_20`), by setting.
fn layout_19() -> impl Iterator<Item = (String, String)> {
    MOVED_20
        .iter()
        .map(|(name, old)| (preset_key(name), (*old).to_string()))
}

/// The settings that put the controller's defaults back as layout 18 had
/// them: layout 19's (`layout_19`) with the chords layout 19 moved
/// (`MOVED_19`) on their old defaults.
fn layout_18() -> impl Iterator<Item = (String, String)> {
    layout_19().chain(
        MOVED_19
            .iter()
            .map(|(name, old)| (format!("pad.{name}"), (*old).to_string())),
    )
}

/// The name of the saved preset that keeps the controller's bindings of
/// the layout before the overhaul (`save_original`), short enough for a
/// preset's name (`PRESET_NAME_LONGEST`).
pub const ORIGINAL_NAME: &str = ui::screens::pad_menu::ORIGINAL_NAME;

/// The settings that put the controller's defaults back as layout 15 had
/// them, main's before the overhaul: layout 18's (`layout_18`) with the
/// chords layouts 16 and 17 moved (`ADDED_16`, `MOVED_17`) on their old
/// defaults. The actions added since keep today's defaults.
fn layout_15() -> impl Iterator<Item = (String, String)> {
    let (kick, old) = MOVED_17;
    layout_18()
        .chain(
            ADDED_16
                .iter()
                .map(|(name, old)| (format!("pad.{name}"), (*old).to_string())),
        )
        .chain(std::iter::once((format!("pad.{kick}"), old.to_string())))
}

/// Whether `setting` is one of the controller's bindings: an action's, its
/// "With guns" one or the chord modifier, not a controller setting such as
/// the dead zone.
fn pad_binding(setting: &str) -> bool {
    pad_action(setting).is_some()
        || setting.starts_with(PAD_GUN_PREFIX)
        || [PAD_MODIFIER, PAD_MODIFIER_UNBOUND].contains(&setting)
}

/// The controller's bindings that `read` names (`pad_binding`).
fn pad_binding_entries(read: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    (read.iter())
        .filter(|(name, _)| pad_binding(name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// The controller bindings a file of a layout before 16 had, `had` over
/// layout 15's defaults (`layout_15`), the defaults and the player's own,
/// saved whole into the first empty custom slot as `ORIGINAL_NAME`, with
/// no "With guns" bindings of their own, as then. The bindings in use
/// become today's defaults (Default), and the main menu says so once
/// (`pad_menu::ORIGINAL_NOTICE`). With every slot full nothing changes:
/// the bindings stay as the steps left them.
fn save_original(read: &mut BTreeMap<String, String>, had: BTreeMap<String, String>) {
    let Some(number) =
        (1..=PAD_CUSTOM_MAX).find(|number| !read.contains_key(&custom_key(*number, PAD_MODIFIER)))
    else {
        return;
    };
    let mut preset = Settings::defaults();
    preset.values.extend(layout_15());
    preset.values.extend(had);
    let prefix = custom_key(number, "");
    read.retain(|name, _| !name.starts_with(&prefix));
    for (name, value) in preset.pad_bindings() {
        let value = if name.starts_with(PAD_GUN_PREFIX) {
            GUN_SAME.to_string()
        } else {
            value
        };
        read.insert(custom_key(number, &name), value);
    }
    read.insert(
        custom_key(number, PAD_CUSTOM_NAME),
        ORIGINAL_NAME.to_string(),
    );
    read.retain(|name, _| !pad_binding(name));
    read.remove(PAD_BASE);
    read.insert(
        custom_key(number, ui::screens::pad_menu::ORIGINAL_MARK),
        "1".into(),
    );
    read.insert(PAD_ORIGINAL_NOTICE.into(), "1".into());
}

/// The controller's defaults as layout 18 had them (`layout_18`), which the
/// steps of the layouts before 19 place: a file comes to layout 18 first,
/// and then to 19 (`new_defaults`) and 20 (`new_defaults_20`).
fn pads_then() -> crate::pad::PadMap {
    let mut settings = Settings::defaults();
    settings.values.extend(layout_18());
    settings.pads()
}

/// Whether a chord the player set themselves for another action (one the
/// file as it was read, `original`, names, as the older steps left it in
/// `read`) is `old`, the default `setting` had
/// before a move, where the two may not share it (`pad_shares`). Such an
/// old default is not written out for a file kept as it was: the action
/// the player did not set takes its new default instead, so the two do
/// not land on one button (a layout 16 file with Jump set on the
/// D-pad's up kept Next feat there too).
fn player_holds(
    read: &BTreeMap<String, String>,
    original: &BTreeMap<String, String>,
    setting: &str,
    old: &str,
) -> bool {
    let (Some(action), Some(chord)) = (pad_action(setting), crate::pad::Chord::named(old)) else {
        return false;
    };
    let sharing = pad_shares(action);
    read.iter().any(|(other, value)| {
        other != setting
            && original.contains_key(other)
            && pad_action(other).is_some_and(|other| other != action)
            && other
                .strip_prefix("pad.")
                .is_some_and(|name| !sharing.iter().any(|shared| shared == name))
            && value
                .split(',')
                .any(|value| crate::pad::Chord::named(value) == Some(chord))
    })
}

/// Whether the default of `setting` (a controller action's) is a chord
/// that `read` holds for another action it may not share with
/// (`pad_shares`): an old default the file keeps (Kick on LB with RB, from
/// before layout 19) or one the player set. An action that gives way to
/// the player's chord (`player_holds`) goes unbound there, rather than
/// land on another action's button.
fn default_taken(read: &BTreeMap<String, String>, setting: &str) -> bool {
    let Some(action) = pad_action(setting) else {
        return false;
    };
    let chords = crate::pad::PadMap::default().chords(action);
    let sharing = pad_shares(action);
    read.iter().any(|(other, value)| {
        other != setting
            && pad_action(other).is_some_and(|other| other != action)
            && other
                .strip_prefix("pad.")
                .is_some_and(|name| !sharing.iter().any(|shared| shared == name))
            && value
                .split(',')
                .filter_map(crate::pad::Chord::named)
                .any(|chord| chords.contains(&chord))
    })
}

/// A file of a layout before 19, brought to layout 18 by the older steps,
/// takes layout 19's defaults where its bindings in use are layout 18's
/// defaults exactly (chord modifier and all): the seven chords that moved
/// (`MOVED_19`) take their new defaults. Bindings that differ in anything
/// are kept exactly as they are: each of the seven the file leaves on its
/// old default is written out, since the default moved. A preset the
/// bindings came from (`PAD_BASE`) that is no preset now (Souls-like,
/// Wheel-first and the rest, which layout 19 removed) is forgotten, so the
/// bindings show as Default's modified page (`Settings::pad_base_name`). No
/// saved custom preset changes: each holds every binding.
fn new_defaults(read: &mut BTreeMap<String, String>, original: &BTreeMap<String, String>) {
    let at_18 = |bindings: &BTreeMap<String, String>| {
        let mut settings = Settings::defaults();
        settings.values.extend(layout_18());
        settings.values.extend(bindings.clone());
        settings.pads()
    };
    let on_old = at_18(read).same_bindings(&at_18(&BTreeMap::new()));
    for (name, old) in MOVED_19 {
        let setting = format!("pad.{name}");
        if on_old {
            read.remove(&setting);
        } else if !player_holds(read, original, &setting, old) {
            read.entry(setting).or_insert_with(|| old.to_string());
        } else if !read.contains_key(&setting) && default_taken(read, &setting) {
            read.insert(setting, UNBOUND.to_string());
        }
    }
    let removed = read.get(PAD_BASE).is_some_and(|base| {
        pad_preset_bindings(base).is_none()
            // Layout 20's step keeps these (`carry_removed`).
            && REMOVED_20.iter().all(|(name, ..)| name != base)
            && ui::screens::key_mapping::custom_number(base).is_none()
    });
    if removed {
        read.remove(PAD_BASE);
    }
}

/// A file of a layout before 20, brought to layout 19 by the older steps,
/// takes layout 20's defaults where its bindings in use are layout 19's
/// defaults exactly (chord modifier and all, `layout_19`): the bindings
/// layout 20 moved or gave a default (`MOVED_20`) take their new ones.
/// Bindings that differ in anything are kept exactly as they are: each
/// of those the file leaves on its old default is written out, since the
/// default moved. Bindings that were, or came from, a removed preset are
/// kept as a saved preset too (`carry_removed`). No saved custom preset
/// changes: one saved before layout 20 names no "With guns" Swap shoulder,
/// so it takes the new default one (LB with the right stick's click with a
/// gun), as do bindings in use that are such a preset (`custom`).
fn new_defaults_20(
    read: &mut BTreeMap<String, String>,
    custom: bool,
    original: &BTreeMap<String, String>,
) {
    let at_19 = |bindings: &BTreeMap<String, String>| {
        let mut settings = Settings::defaults();
        settings.values.extend(layout_19());
        settings.values.extend(bindings.clone());
        settings.pads()
    };
    let in_use = at_19(read);
    let on_old = in_use.same_bindings(&at_19(&BTreeMap::new()));
    // The removed preset the bindings are, else the one they came from;
    // none where they came from a saved one.
    let from_saved = read
        .get(PAD_BASE)
        .is_some_and(|base| ui::screens::key_mapping::custom_number(base).is_some());
    let removed = REMOVED_20
        .iter()
        .find(|(_, bindings, _)| {
            at_19(&removed_bindings(&unarmed(bindings))).same_bindings(&in_use)
        })
        .or_else(|| {
            let base = read.get(PAD_BASE)?;
            REMOVED_20.iter().find(|(name, ..)| name == base)
        });
    let removed = removed.filter(|_| !from_saved && !custom);
    for (name, old) in MOVED_20 {
        let setting = preset_key(name);
        // A saved preset in use keeps what it holds (`custom_in_use`): one
        // saved before layout 20 names no "With guns" Swap shoulder.
        if custom && name.starts_with(PAD_GUN_PREFIX) {
            continue;
        }
        if on_old {
            read.remove(&setting);
        } else if !player_holds(read, original, &setting, old) {
            read.entry(setting).or_insert_with(|| old.to_string());
        } else if !read.contains_key(&setting) && default_taken(read, &setting) {
            read.insert(setting, UNBOUND.to_string());
        }
    }
    if let Some((_, bindings, title)) = removed {
        carry_removed(read, bindings, title);
    }
}

/// A removed preset's entries (`REMOVED_20`) but its "With guns" ones,
/// which no file before layout 20 names: the bindings in use match it by
/// these (Quick Saber Swap's RS is Saber style with a gun too).
fn unarmed<'a>(bindings: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    (bindings.iter().copied())
        .filter(|(name, _)| !name.starts_with(PAD_GUN_PREFIX))
        .collect()
}

/// A removed preset's entries (`REMOVED_20`) by their settings.
fn removed_bindings(bindings: &[(&str, &str)]) -> BTreeMap<String, String> {
    bindings
        .iter()
        .map(|(name, chord)| (preset_key(name), (*chord).to_string()))
        .collect()
}

/// Bindings in use that were, or came from, a built-in preset layout 20
/// removed (its `bindings` over layout 19's defaults) are kept as they
/// were, and the preset with them: saved whole into the first empty custom
/// slot, named `title`, as the preset the bindings come from (`PAD_BASE`).
/// Bindings that were the preset match it, and so show it in use; changed
/// ones show its modified page. With every slot full the preset is
/// forgotten, as layout 19 forgot the presets it removed, and the bindings
/// show as Default's modified page.
fn carry_removed(read: &mut BTreeMap<String, String>, bindings: &[(&str, &str)], title: &str) {
    read.remove(PAD_BASE);
    let Some(number) =
        (1..=PAD_CUSTOM_MAX).find(|number| !read.contains_key(&custom_key(*number, PAD_MODIFIER)))
    else {
        return;
    };
    let mut preset = Settings::defaults();
    preset.values.extend(layout_19());
    preset.values.extend(removed_bindings(bindings));
    let prefix = custom_key(number, "");
    read.retain(|name, _| !name.starts_with(&prefix));
    for (name, value) in preset.pad_bindings() {
        read.insert(custom_key(number, &name), value);
    }
    read.insert(custom_key(number, PAD_CUSTOM_NAME), title.to_string());
    // The bindings in use take its "With guns" ones too, which they had
    // no way to name, so that they match it.
    for (name, chord) in bindings
        .iter()
        .filter(|(name, _)| name.starts_with(PAD_GUN_PREFIX))
    {
        read.entry(preset_key(name))
            .or_insert_with(|| (*chord).to_string());
    }
    read.insert(
        PAD_BASE.into(),
        ui::screens::key_mapping::custom_name(number),
    );
}

/// A file of a layout before 17 moves Kick onto its new default, LB with RB
/// clicked, where it was still on its old default (`MOVED_17`) and nothing
/// of the file is on the new one: a binding of the game's (`pad.`) or a
/// mod's (`modpad.`). A Kick the player chose stays. So does Kick in a file
/// whose power wheel is a click of RB (the Wheel-first presets,
/// `KICK_KEPT_17`), or whose bindings come from one of those presets: it
/// keeps its old chord, written out, since the default moved. A saved
/// custom preset holds every binding, so it keeps its Kick, and so do the
/// bindings in use where they were one (`custom_in_use`).
///
/// A file of a layout before 15 had no Kick (`unplaced`), and layout 15's
/// step gives it today's default, or leaves it unbound where another
/// action of the file is on that chord. Left unbound, it takes its old
/// chord here as layout 15 gave it, where nothing of the file is on that
/// one either.
fn kick_on_bumpers(read: &mut BTreeMap<String, String>, unplaced: bool) {
    let (name, old) = MOVED_17;
    let setting = format!("pad.{name}");
    let on = |read: &BTreeMap<String, String>, wanted: &str| {
        read.iter().any(|(other, chord)| {
            chord == wanted
                && *other != setting
                && (other.starts_with("pad.") || other.starts_with("modpad."))
        })
    };
    if unplaced && read.get(&setting).is_some_and(|chord| chord == UNBOUND) {
        if !on(read, old) {
            read.insert(setting, old.into());
        }
        return;
    }
    if read.get(&setting).is_some_and(|chord| chord != old) {
        return;
    }
    let new = pads_then()
        .chord(Action::Kick)
        .map_or_else(String::new, crate::pad::Chord::name);
    let taken = on(read, &new);
    let wheel_clicked = read
        .get("pad.wheel")
        .and_then(|chord| crate::pad::Chord::named(chord))
        .is_some_and(|chord| {
            !chord.held
                && chord.modifier.is_none()
                && chord.button == bevy::input::gamepad::GamepadButton::RightTrigger
        })
        || read
            .get(PAD_BASE)
            .is_some_and(|base| KICK_KEPT_17.contains(&base.as_str()));
    if taken || wheel_clicked {
        read.insert(setting, old.into());
    } else {
        read.remove(&setting);
    }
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
    let pads = pads_then();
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
            let sharing = pad_shares(action);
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

/// The setting that lists the controller actions an update left without a
/// button, which the controller menu says once (`ui::screens::pad_menu`).
pub(crate) const PAD_UNBOUND_NOTICE: &str = ui::screens::pad_menu::UNBOUND_NOTICE;
/// The setting that has the main menu say once that the controller's
/// bindings became Default and the old ones were saved (`save_original`).
pub(crate) const PAD_ORIGINAL_NOTICE: &str = ui::screens::pad_menu::ORIGINAL_NOTICE;

/// Adds to `PAD_UNBOUND_NOTICE` each controller action that the steps
/// moving a file onto the current layout left unbound (`place_defaults`:
/// its new default was already another's), comparing `read` with the
/// file's bindings as it had them (`before`). Only an action that has a
/// default now and that the file did not leave unbound itself counts: one
/// the player unbound is theirs. Whether it added any.
fn note_pad_unbound(
    before: &BTreeMap<String, String>,
    read: &mut BTreeMap<String, String>,
) -> bool {
    let pads = Settings::defaults().pads();
    let mut names: Vec<String> = (read.get(PAD_UNBOUND_NOTICE).map_or("", String::as_str))
        .split(',')
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect();
    let listed = names.len();
    for &(action, name, ..) in &ACTIONS {
        let setting = format!("pad.{name}");
        let unbound = |values: &BTreeMap<String, String>| {
            values.get(&setting).is_some_and(|value| value == UNBOUND)
        };
        if unbound(read)
            && !unbound(before)
            && pads.chord(action).is_some()
            && !names.iter().any(|listed| listed == name)
        {
            names.push(name.to_string());
        }
    }
    if names.len() == listed {
        return false;
    }
    read.insert(PAD_UNBOUND_NOTICE.into(), names.join(","));
    true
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
    let pads = pads_then();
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
            let sharing = if prefix == "pad." {
                pad_shares(action)
            } else {
                shares(action)
            };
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
        // The perf server switches options for each variant it measures.
        // Those are not the player's choices, so they stay in memory.
        if crate::perf_server::folder().is_some() {
            settings.path = None;
        }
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
        crate::fp_hands::set_sights(settings.aim_sights());
        crate::fp_hands::set_pistol_grip(settings.pistol_grip());
        crate::fp_hands::set_low_ready_after(settings.low_ready_after_ms());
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
            .insert_resource(settings.input_devices())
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
            .init_resource::<crate::visual_settings::AreaVisual>()
            .insert_resource(settings.camera())
            .insert_resource(settings)
            .add_systems(Startup, show)
            .add_systems(
                Update,
                (
                    apply.after(crate::ui_view::Stepped).in_set(Applied),
                    sync_mod_inputs,
                    follow_area
                        .in_set(AreaFollowed)
                        .before(crate::scene::SceneSpawn),
                ),
            );
    }
}

/// The settings' system that applies the settings sent this frame
/// (`apply`). A system that sends a setting in `Update` after the screens
/// stepped must run before this set. Otherwise the setting can wait until
/// the end of the frame, where `ui_view` drops it unread.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Applied;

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
        if ui.vm.key_defaults.is_empty() {
            (ui.vm.key_defaults, ui.vm.mouse_defaults) = Settings::keys_defaults();
        }
        ui.vm.pad_keys = self.pad_rows_with_mods(mod_inputs);
        ui.vm.pad_matched = self.pad_preset_names();
        ui.vm.pad_preset = ui
            .vm
            .pad_matched
            .first()
            .cloned()
            .unwrap_or_else(String::new);
        ui.vm.pad_base = self.pad_base_name();
        ui.vm.pad_customs = self.pad_custom_rows();
        ui.vm.pad_custom_names = self.pad_custom_names();
        ui.vm.pad_unsaved = self.pad_unsaved();
        ui.vm.pad_pending = self.pad_pending();
        ui.vm.pad_page.clone_from(&self.pad_edits.shown);
        ui.vm.gun_view = self.gun_view();
        ui.vm.pad_saved.clone_from(&self.pad_edits.saved);
        ui.vm.pad_unapplied = self.pad_unapplied();
        if ui.vm.pad_presets.is_empty() {
            ui.vm.pad_presets = pad_preset_rows();
        }
    }
}

/// The settings that remember the tab a menu last had open
/// (`ui::screens::pad_menu::TAB_SETTING`).
const MENU_TABS: [&str; 2] = [
    ui::screens::pad_menu::TAB_SETTING,
    ui::screens::key_mapping::TAB_SETTING,
];

/// The screens' setting changes, applied, saved and shown back.
pub(crate) fn apply(
    (mut intents, primary): (ResMut<UiIntents>, crate::scene::PrimaryScene),
    (mut settings, area_visual): (ResMut<Settings>, Res<crate::visual_settings::AreaVisual>),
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
        ResMut<crate::aim_assist_tune::AimAssistTune>,
    ),
    (mut volumes, mut display, mut camera, mut visual): (
        ResMut<Volumes>,
        ResMut<Display>,
        ResMut<camera_tune::CameraTune>,
        ResMut<crate::visual_settings::VisualSettings>,
    ),
    (mut shadows, mut lighting, mut effects, mut duel): (
        ResMut<crate::shadows::ShadowSettings>,
        ResMut<crate::rolloff::LightingMode>,
        ResMut<crate::visual_settings::EffectsQuality>,
        ResMut<DuelOptions>,
    ),
    (mut occlusion, mut cloth, ui, mut devices): (
        ResMut<crate::ambient_occlusion::AmbientOcclusion>,
        ResMut<crate::loose_parts::ClothPhysics>,
        Option<ResMut<Ui>>,
        ResMut<crate::input_devices::InputDevices>,
    ),
) {
    let mut changed = false;
    // A menu's remembered tab changes nothing the game plays by, so it is
    // saved and shown back alone.
    let mut remembered = false;
    intents.0.retain(|intent| match intent {
        Intent::Setting(key, value) => {
            settings.apply(key, value);
            if MENU_TABS.contains(&key.as_str()) || key == PAD_PAGE {
                remembered = true;
            } else {
                changed = true;
            }
            false
        }
        _ => true,
    });
    if !changed && !remembered {
        return;
    }
    let empty = session::mod_hooks::ModInputs::default();
    let inputs = mod_inputs.as_deref().map_or(&empty, |m| &m.0);
    if !changed {
        if let Some(mut ui) = ui {
            settings.shown_with_mods(&mut ui, inputs);
        }
        return;
    }
    *keys = settings.keys();
    *mod_keys = settings.mod_keys(inputs);
    *mod_pads = settings.mod_pads(inputs);
    *mouse = settings.mouse();
    pads.set_if_neq(settings.pads());
    pad.set_if_neq(settings.pad());
    devices.set_if_neq(settings.input_devices());
    assist.set_if_neq(settings.aim_assist());
    volumes.set_if_neq(settings.volumes());
    display.set_if_neq(settings.display());
    shadows.set_if_neq(settings.shadows());
    duel.set_if_neq(settings.duel());
    crate::lighting_bakes::note_picked(settings.lightmaps_picked(), primary.get().is_some());
    lighting.set_if_neq(settings.lighting());
    effects.set_if_neq(settings.effects());
    occlusion.set_if_neq(settings.ambient_occlusion());
    visual.set_if_neq(settings.visual_settings_in(&area_visual));
    crate::scene::set_anisotropy(settings.anisotropy());
    crate::fp_hands::set_sights(settings.aim_sights());
    crate::fp_hands::set_pistol_grip(settings.pistol_grip());
    crate::fp_hands::set_low_ready_after(settings.low_ready_after_ms());
    cloth.set_if_neq(settings.cloth());
    camera.set_if_neq(settings.camera());
    if let Some(mut ui) = ui {
        settings.shown_with_mods(&mut ui, inputs);
    }
}

/// The settings' system that follows a new area's lighting (`follow_area`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AreaFollowed;

/// When a new area is drawn, makes the game's lighting the lighting that
/// the area loaded with (`LoadedScene::lightmaps`). That may change whether
/// the shaders hold the fitted lights (`crate::light_mode::in_shaders`). The
/// renderer then prepares its materials again (`material::follow_lights`).
fn follow_area(
    primary: crate::scene::PrimaryScene,
    settings: Res<Settings>,
    mut lighting: ResMut<crate::rolloff::LightingMode>,
    (mut visual, mut area_visual): (
        ResMut<crate::visual_settings::VisualSettings>,
        ResMut<crate::visual_settings::AreaVisual>,
    ),
    mut last_rev: Local<u64>,
) {
    let rev = primary.rev();
    if *last_rev == rev {
        return;
    }
    *last_rev = rev;
    let Some(scene) = primary.get() else {
        return;
    };
    crate::lighting_bakes::note_shown(scene.lightmaps);
    crate::light_mode::note_scene_mode(scene.lighting_mode);
    lighting.set_if_neq(settings.lighting());
    // The area's look file tunes the visual settings while it is drawn.
    let area = scene
        .look
        .as_ref()
        .map_or_else(Default::default, |look| look.visual);
    area_visual.set_if_neq(area);
    visual.set_if_neq(settings.visual_settings_in(&area));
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
    checks.push(("every binding has a section", binding_sections_probe()));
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
    use crate::aim_assist_tune::PRESET;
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
        s.apply(crate::aim_assist_tune::HIP_FRICTION, "0.5");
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
            .insert(crate::aim_assist_tune::HIP_FRICTION.into(), "0.5".into());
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
/// The key mapping's sections (`key_mapping::SECTIONS`) name every action
/// once: none twice, and none that is not an action. The keyboard's list
/// and the controller's each show every one of their rows once, under a
/// section's heading (none under "Other"), and both have the sections in
/// the table's order, so the headings they share are in the same order.
fn binding_sections_probe() -> Result<String, String> {
    use ui::screens::key_mapping::{
        OTHER_SECTION, PAD_MODIFIER as MODIFIER_ROW, SECTIONS, headings, listed_actions,
    };
    let named: Vec<&str> = SECTIONS
        .iter()
        .flat_map(|(_, actions)| actions.iter().copied())
        .collect();
    let twice: Vec<&str> = named
        .iter()
        .enumerate()
        .filter(|(at, name)| named[..*at].contains(name))
        .map(|(_, name)| *name)
        .collect();
    let unknown: Vec<&str> = named
        .iter()
        .copied()
        .filter(|name| {
            *name != MODIFIER_ROW && !ACTIONS.iter().any(|(_, action, ..)| action == name)
        })
        .collect();
    let settings = Settings::defaults();
    let mut wrong = Vec::new();
    let mut counts = Vec::new();
    for (device, rows) in [("keys", settings.rows()), ("pad", settings.pad_rows())] {
        let listed = listed_actions(&rows);
        let mut wanted: Vec<&str> = rows.iter().map(|row| row.action.as_str()).collect();
        let mut shown: Vec<&str> = listed.iter().map(String::as_str).collect();
        wanted.sort_unstable();
        shown.sort_unstable();
        if wanted != shown {
            wrong.push(format!("{device}: rows {wanted:?} listed as {shown:?}"));
        }
        let headings = headings(&rows);
        let in_order: Vec<&str> = SECTIONS
            .iter()
            .map(|(heading, _)| *heading)
            .filter(|heading| headings.iter().any(|shown| shown == heading))
            .collect();
        if headings != in_order || headings.iter().any(|heading| heading == OTHER_SECTION) {
            wrong.push(format!("{device}: headings {headings:?}"));
        }
        counts.push(format!(
            "{device} {} rows under {}",
            listed.len(),
            headings.len()
        ));
    }
    // The Layout tab's picker has the controller list's headings, in the
    // list's order, and none of the game's actions under "Other": a tap's
    // every one but the power wheel's own, and the wheel's tap that one
    // alone.
    let pad_rows = settings.pad_rows();
    let picked = |wheel: bool| -> Vec<String> {
        let tap = ui::screens::pad_presets::Slot {
            chorded: false,
            held: false,
            wheel,
        };
        ui::screens::pad_presets::picks(&pad_rows, tap)
            .into_iter()
            .filter_map(|pick| match pick {
                ui::screens::pad_presets::Pick::Heading(words) => Some(words),
                _ => None,
            })
            .collect()
    };
    let (tapped, in_wheel) = (picked(false), picked(true));
    let wheel_section = ui::screens::key_mapping::WHEEL_SECTION;
    let listed: Vec<String> = headings(&pad_rows)
        .into_iter()
        .filter(|heading| heading != wheel_section)
        .collect();
    if tapped != listed
        || tapped.iter().any(|heading| heading == OTHER_SECTION)
        || in_wheel != [wheel_section]
    {
        wrong.push(format!(
            "the picker's headings {tapped:?}, in the wheel {in_wheel:?}"
        ));
    }
    sim::probe::check(
        twice.is_empty() && unknown.is_empty() && wrong.is_empty(),
        format!(
            "{}; named twice {twice:?}, not actions {unknown:?}, wrong {wrong:?}",
            counts.join(", ")
        ),
    )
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
    let (shadows, rt_direct, rt) = if crate::render_options::available() {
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
pub(crate) mod probes;

/// What the settings of the "With guns" overrides start with, before the
/// action's name: `pad_gun.aim` is Aim's chord with a gun, `key_gun.aim`
/// its key or mouse button (`pad::GunMode`).
pub(crate) const PAD_GUN_PREFIX: &str = ui::screens::key_mapping::PAD_GUN_PREFIX;
pub(crate) const KEY_GUN_PREFIX: &str = ui::screens::key_mapping::KEY_GUN_PREFIX;
/// A "With guns" override's value that keeps the action's own binding
/// with a gun, where a preset's default would override it.
pub(crate) const GUN_SAME: &str = ui::screens::key_mapping::GUN_SAME;

/// What joins an action's "With guns" bindings in its setting:
/// `pad_gun.saber_style = RightThumb,West`.
pub(crate) const GUN_SEPARATOR: char = ui::screens::key_mapping::GUN_SEPARATOR;

/// The chords a `pad_gun.<action>` value names (`GUN_SEPARATOR`), none
/// where one names no chord.
/// The chords a `pad.<action>` value names: one chord, or up to
/// `MAX_BUTTONS` joined with commas (`GUN_SEPARATOR`), the first its own
/// binding; past `MAX_BUTTONS` the rest are dropped. None where one names
/// no chord.
fn pad_chords_named(value: &str) -> Option<Vec<crate::pad::Chord>> {
    let mut chords = gun_chords_named(value)?;
    chords.dedup();
    let mut kept: Vec<crate::pad::Chord> = Vec::new();
    for chord in chords {
        if !kept.contains(&chord) && kept.len() < crate::pad::MAX_BUTTONS {
            kept.push(chord);
        }
    }
    (!kept.is_empty()).then_some(kept)
}

fn gun_chords_named(value: &str) -> Option<Vec<crate::pad::Chord>> {
    value
        .split(GUN_SEPARATOR)
        .map(crate::pad::Chord::named)
        .collect()
}

/// `chords` as a `pad_gun.<action>` value, or a row's (`KeyRow::gun`),
/// each by `name`.
fn gun_chords_name(
    chords: &[crate::pad::Chord],
    name: impl Fn(crate::pad::Chord) -> String,
) -> String {
    (chords.iter())
        .map(|chord| name(*chord))
        .collect::<Vec<_>>()
        .join(&GUN_SEPARATOR.to_string())
}

/// The "With guns" bindings `values` hold for the action `name` under
/// `prefix`, `parse` reading a binding: none where they hold none (or one
/// that names nothing, which is warned of); `Some(None)` to keep the
/// action's own bindings alone (`GUN_SAME`, and `none` or nothing as an
/// older or hand-made file may have: a "With guns" binding is never
/// none); else the bindings it has besides its own with a gun, by their
/// names joined with commas (`GUN_SEPARATOR`; an older file has one).
fn gun_value<T>(
    values: &BTreeMap<String, String>,
    prefix: &str,
    name: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Option<Option<Vec<T>>> {
    let value = values.get(&format!("{prefix}{name}"))?;
    if value == GUN_SAME || value == UNBOUND || value.is_empty() {
        return Some(None);
    }
    match value
        .split(GUN_SEPARATOR)
        .map(&parse)
        .collect::<Option<Vec<T>>>()
    {
        Some(bindings) => Some(Some(bindings)),
        None => {
            warn!("{prefix}{name}: {value} names no binding; the default stands");
            None
        }
    }
}
/// The setting the bindings screens' switch to the "With guns" bindings
/// sets (`true` or `false`). It is never kept.
const GUN_VIEW: &str = ui::screens::key_mapping::GUN_VIEW;

/// The "With guns" bindings' settings (`PAD_GUN_PREFIX`), for
/// `pad::gun_probes`.
#[cfg(feature = "probes")]
pub(crate) fn gun_setting_checks() -> sim::probe::Checks {
    use crate::pad::Chord;
    use sim::probe::check;
    let lt = Chord::named("LeftTrigger2");
    let north = Chord::named("North");
    // A file from before them: the defaults' Aim on LT with a gun.
    let old = Settings::defaults();
    let rs = Chord::named("RightThumb");
    let old_ok = old.pads().gun_chords(Action::Aim).first().copied() == lt
        && old.pads().gun_chords(Action::SaberStyle).first().copied() == rs
        && !old.values.keys().any(|key| key.starts_with(PAD_GUN_PREFIX));
    // Several chords with a gun, by commas; an older file's one still
    // loads, and both come back as they were written.
    let mut several = Settings::defaults();
    several.apply_change("pad_gun.bar_1", "North,West");
    let mut one = Settings::defaults();
    one.values
        .insert("pad_gun.bar_1".to_string(), "North".to_string());
    let several_ok = several.pads().gun_chords(Action::Bar1).len() == 2
        && several
            .pad_bindings()
            .get("pad_gun.bar_1")
            .map(String::as_str)
            == Some("North,West")
        && one.pads().gun_chords(Action::Bar1).first().copied() == north
        && one.pad_bindings().get("pad_gun.bar_1").map(String::as_str) == Some("North")
        && {
            let mut bad = Settings::defaults();
            bad.apply_change("pad_gun.bar_1", "North,Nonsense");
            !bad.values.contains_key("pad_gun.bar_1")
        };
    // The built-in presets: Saber style on RS with a gun where RS is
    // Lock-On (Default, Quick Saber Style Swap (Alt)); none where RS is
    // Saber style already (Quick Saber Style Swap).
    let preset_guns: Vec<(String, bool)> = PAD_PRESETS
        .iter()
        .map(|(name, _)| {
            let mut preset = Settings::defaults();
            preset.apply(ui::screens::key_mapping::PAD_PRESET, name);
            let rs_gun = preset
                .pads()
                .gun_chords(Action::SaberStyle)
                .first()
                .copied()
                == rs;
            ((*name).to_string(), rs_gun)
        })
        .collect();
    let presets_ok = preset_guns
        == [
            ("default".to_string(), true),
            ("lt_block".to_string(), true),
        ];
    // An override set, kept, and in the rows and the preset's bindings.
    let mut set = Settings::defaults();
    set.apply_change("pad_gun.bar_1", "North");
    let rows = set.pad_rows();
    let bar_row = rows.iter().find(|row| row.action == "bar_1");
    let set_ok = set.pads().gun_chords(Action::Bar1).first().copied() == north
        && set.pad_bindings().get("pad_gun.bar_1").map(String::as_str) == Some("North")
        && bar_row.is_some_and(|row| {
            row.gun.as_deref() == Some("North")
                && row
                    .gun_key
                    .as_deref()
                    .is_some_and(|gun| gun.ends_with(",North"))
        });
    // "Same as all weapons": kept as `same` where the default has an
    // override, else no setting; a value that is no chord is refused.
    let mut same = Settings::defaults();
    same.apply_change("pad_gun.aim", GUN_SAME);
    same.apply_change("pad_gun.jump", GUN_SAME);
    same.apply_change("pad_gun.kick", "Nonsense");
    let same_ok = same.values.get("pad_gun.aim").map(String::as_str) == Some(GUN_SAME)
        && same.pads().gun_chords(Action::Aim).is_empty()
        && !same.values.contains_key("pad_gun.jump")
        && !same.values.contains_key("pad_gun.kick");
    // A "With guns" binding is never none: unbinding one is "same", and
    // a file's `none` (older, or made by hand) reads as no override.
    let mut none = Settings::defaults();
    none.apply_change("pad_gun.aim", UNBOUND);
    none.apply_change("pad_gun.jump", UNBOUND);
    none.apply_change("pad_gun.kick", "");
    none.values
        .insert("pad_gun.bar_1".to_string(), UNBOUND.to_string());
    let none_ok = none.values.get("pad_gun.aim").map(String::as_str) == Some(GUN_SAME)
        && !none.values.contains_key("pad_gun.jump")
        && !none.values.contains_key("pad_gun.kick")
        && none.pads().gun_chords(Action::Aim).is_empty()
        && none.pads().gun_chords(Action::Bar1).is_empty()
        && none.pads().gunned().chord(Action::Bar1) == none.pads().chord(Action::Bar1)
        && !none
            .pad_bindings()
            .values()
            .zip(none.pad_bindings().keys())
            .any(|(value, key)| key.starts_with(PAD_GUN_PREFIX) && value == UNBOUND)
        && none
            .pad_rows()
            .iter()
            .all(|row| row.gun.as_deref() != Some(""));
    // Default (`reset` = `pad`) puts them back.
    let mut reset = Settings::defaults();
    reset.apply_change("pad_gun.bar_1", "North");
    reset.apply_change("pad_gun.aim", GUN_SAME);
    reset.apply_change("reset", "pad");
    let reset_ok = !reset
        .values
        .keys()
        .any(|key| key.starts_with(PAD_GUN_PREFIX))
        && reset.pads().gun_chords(Action::Aim).first().copied() == lt;
    // An edit of a preset waits with the rest, is saved with it, and is
    // dropped by Discard.
    let mut edit = Settings::defaults();
    let line = format!("{}\npad_gun.bar_1\tNorth", PAD_PRESETS[0].0);
    edit.apply(PAD_PRESET_EDIT, &line);
    let waiting = edit.pad_pending().is_some_and(|(_, rows)| {
        rows.iter()
            .any(|row| row.action == "bar_1" && row.gun.as_deref() == Some("North"))
    });
    let mut discarded = edit.clone();
    discarded.apply(PAD_PENDING_DISCARD, "");
    let dropped =
        discarded.pad_pending().is_none() && discarded.pads().gun_chords(Action::Bar1).is_empty();
    edit.apply(PAD_PENDING_SAVE, "custom_1");
    let saved = edit.pad_custom_rows().first().is_some_and(|rows| {
        rows.iter()
            .any(|row| row.action == "bar_1" && row.gun.as_deref() == Some("North"))
    });
    // A preset differs by its "With guns" bindings alone.
    let differs = !set
        .pad_preset_names()
        .iter()
        .any(|name| name == PAD_PRESETS[0].0)
        && old
            .pad_preset_names()
            .iter()
            .any(|name| name == PAD_PRESETS[0].0);
    // The chord modifier moved onto LT: Aim's "With guns" LT moves to LB
    // with the alternate attack's own binding there.
    let mut moved = Settings::defaults();
    moved.apply_change("pad.modifier", "LeftTrigger2");
    let moved_pads = moved.pads();
    let moved_ok = moved_pads.gun_chords(Action::Aim).first().copied()
        == moved_pads.chord(Action::AltAttack)
        && moved_pads.chord(Action::AltAttack) != lt;
    vec![
        (
            "gun bindings move with the chord modifier",
            check(
                moved_ok,
                format!(
                    "{:?} / {:?}",
                    moved_pads.gun_chords(Action::Aim),
                    moved_pads.chord(Action::AltAttack)
                ),
            ),
        ),
        (
            "several gun chords by commas; an old single one round-trips",
            check(
                several_ok,
                format!("{:?}", several.pads().gun_chords(Action::Bar1)),
            ),
        ),
        (
            "RS is Saber style with a gun where a preset has Lock-On there",
            check(presets_ok, format!("{preset_guns:?}")),
        ),
        (
            "an old settings file loads the default gun overrides",
            check(old_ok, format!("{:?}", old.pads().gun_chords(Action::Aim))),
        ),
        (
            "a gun override is kept and shown in the rows",
            check(set_ok, format!("{bar_row:?}")),
        ),
        (
            "same as all weapons clears, a bad value is refused",
            check(
                same_ok,
                format!(
                    "{:?}",
                    same.values
                        .iter()
                        .filter(|(key, _)| key.starts_with(PAD_GUN_PREFIX))
                        .collect::<Vec<_>>()
                ),
            ),
        ),
        (
            "no gun binding is ever none: unbinding clears it",
            check(
                none_ok,
                format!(
                    "{:?}",
                    none.values
                        .iter()
                        .filter(|(key, _)| key.starts_with(PAD_GUN_PREFIX))
                        .collect::<Vec<_>>()
                ),
            ),
        ),
        (
            "Default resets the gun overrides",
            check(reset_ok, String::new()),
        ),
        (
            "a preset edit's gun override waits, saves and discards",
            check(
                waiting && dropped && saved,
                format!("waiting {waiting}, dropped {dropped}, saved {saved}"),
            ),
        ),
        (
            "a gun override alone makes the bindings another preset's",
            check(differs, String::new()),
        ),
    ]
}

/// The controller's bindings a file names (`Settings::pads_kept`), with
/// Second set left unbound where the file is older than it (names no
/// `pad.second_set`) and binds another action to Second set's default
/// chord (LB with RB held): that action keeps the chord, and the action
/// bar's second set (slots 5 to 8) is unreached until Second set is bound
/// again. Done as the file is read, every time, so the file itself is never
/// changed for it.
fn second_set_kept(
    values: &BTreeMap<String, String>,
    mut named: Vec<(Action, Option<Vec<crate::pad::Chord>>)>,
) -> Vec<(Action, Option<Vec<crate::pad::Chord>>)> {
    let set = crate::pad::PadMap::defaults().chord(Action::SecondSet);
    let taken = !values.contains_key(&format!("pad.{}", ui::screens::key_mapping::SECOND_SET))
        && named.iter().any(|(action, chords)| {
            *action != Action::SecondSet
                && chords
                    .as_ref()
                    .is_some_and(|chords| chords.iter().any(|chord| Some(*chord) == set))
        });
    if taken {
        named.push((Action::SecondSet, None));
    }
    named
}
