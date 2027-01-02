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
use ui::components::pad_words;
use ui::intent::Intent;
use ui::vm::KeyRow;

use crate::camera_tune;
use crate::display::{Display, DisplayMode};
use crate::profile_mode::ProfileMode;
use crate::sound::{Headphones, RoomEcho, Volumes};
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
    /// TSL's Form the character knows before the one in use (`form_view`).
    PreviousForm,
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
    /// (which also switch the lock), beside those two, which act there as
    /// well (`pad::WHEEL_ONLY`). The keyboard has no
    /// binding for them (`KEY_UNSHOWN`): its own swaps work in the wheel.
    WheelPreviousInteraction,
    WheelNextInteraction,
    /// While the power wheel is open: lead through the next party member
    /// who can act (as Switch leader does outside it), the wheel staying
    /// open on their powers (`wheel_view::Wheel::led`). The keyboard has no
    /// binding for it (`KEY_UNSHOWN`): its Switch leader works in the wheel.
    WheelNextCharacter,
    /// While the power wheel is open: shuts it, nothing used. The keyboard has
    /// no binding for it (`KEY_UNSHOWN`).
    WheelCancel,
    /// While an item slot's chord is held with kinds to choose among: the
    /// item a step back or on (`pad::PICKING`, `pick_view`), as the mouse
    /// wheel steps it. They act nowhere else, so their chords may be any
    /// other action's too. The keyboard has no binding for them
    /// (`KEY_UNSHOWN`): the mouse wheel steps there.
    PreviousItem,
    NextItem,
    /// The kata on one button: Attack and the alternate attack at once, with
    /// a lightsaber in hand, and nothing with anything else. It has no key
    /// and no chord until the player binds one.
    Kata,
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
    let trimmed = raw.split(GUN_SEPARATOR).next()?.trim();
    // Held (`LB+Y:Hold`), by either way of naming a button.
    if let Some(clicked) = trimmed.strip_suffix(crate::pad::HOLD_SUFFIX) {
        return mod_pad_chord(clicked).map(|chord| crate::pad::Chord {
            held: true,
            ..chord
        });
    }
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

/// Whether `name` is a control a preset for the set of controls `set` may bind:
/// the game's own, the set's, or the chord modifier.
pub(crate) fn set_has_control(set: &ui::vm::PadSet, name: &str) -> bool {
    name == record::CONTROL_MODIFIER
        || (ACTIONS.iter()).any(|(action, known, ..)| {
            known == &name && !STICK.contains(action) && !PAD_UNSHOWN.contains(action)
        })
        || own_input(name, set_inputs(set)).is_some()
}

/// Before the ID of a mod's input that has the name of one of the game's
/// controls, in a mod's own tables: `"inputs.jump"` is the mod's, `jump` the
/// game's.
pub(crate) const OWN_INPUT: &str = "inputs.";

/// The mod's input that `name` means in the mod's own tables, where `inputs`
/// says which it has. None for one of the game's controls, which a name both
/// have is (`OWN_INPUT`), and for a name neither has.
pub(crate) fn own_input(name: &str, inputs: impl Fn(&str) -> bool) -> Option<&str> {
    if games_control(name) {
        return None;
    }
    if inputs(name) {
        return Some(name);
    }
    name.strip_prefix(OWN_INPUT).filter(|id| inputs(id))
}

/// Whether `name` is one of the game's controls.
pub(crate) fn games_control(name: &str) -> bool {
    ACTIONS.iter().any(|(_, own, ..)| *own == name)
}

/// Which inputs the set of controls `set` has of its own.
fn set_inputs(set: &ui::vm::PadSet) -> impl Fn(&str) -> bool + '_ {
    let prefix = format!("{MODPAD_PREFIX}{}.", set.id);
    move |id| {
        (set.own.iter()).any(|(key, _)| key.strip_prefix(&prefix).is_some_and(|own| own == id))
    }
}

/// Whether a preset may bind `name` to `bound`: a button, several, or none.
pub(crate) fn preset_button(name: &str, bound: &str) -> bool {
    if name == record::CONTROL_MODIFIER {
        preset_modifier(bound).is_some()
    } else {
        bound == UNBOUND || mod_pad_chords(bound).is_some()
    }
}

/// The pairs of controls that `preset` puts on one button (the third) while they
/// act in the same place (`crate::pad::situation`), and which `set`'s Default has
/// apart. Those the mode leaves out are no clash.
pub(crate) fn preset_clashes(
    set: &ui::vm::PadSet,
    preset: &record::ControlPreset,
) -> Vec<(String, String, String)> {
    let prefix = format!("{MODPAD_PREFIX}{}.", set.id);
    let chords_of = |binds: &[(String, String)]| -> Vec<(String, u8, Vec<crate::pad::Chord>)> {
        let mut values: BTreeMap<String, String> = (set.own.iter().chain(&set.defaults))
            .map(|(name, bound)| (preset_key(name), bound.clone()))
            .collect();
        for (name, bound) in binds {
            if name == record::CONTROL_MODIFIER {
                values
                    .extend(preset_modifier(bound).map(|(name, value)| (preset_key(&name), value)));
            } else {
                let key = own_input(name, set_inputs(set))
                    .map_or_else(|| preset_key(name), |id| format!("{prefix}{id}"));
                let bound = mod_pad_chords(bound).map(|chords| chords_name(&chords));
                values.insert(key, bound.unwrap_or_else(|| UNBOUND.into()));
            }
        }
        let pads = Settings::defaults_with(&values).pads();
        let games = (ACTIONS.iter())
            .filter(|(action, ..)| !STICK.contains(action) && !PAD_UNSHOWN.contains(action))
            .map(|(action, name, ..)| {
                (
                    name.to_string(),
                    crate::pad::situation(*action),
                    pads.chords(*action),
                )
            });
        let own = (values.iter())
            .filter_map(|(key, bound)| Some((key.strip_prefix(&prefix)?, bound)))
            .map(|(name, bound)| {
                (
                    name.to_string(),
                    0,
                    mod_pad_chords(bound).unwrap_or_else(Vec::new),
                )
            });
        games
            .chain(own)
            .filter(|(name, ..)| {
                !set.off.contains(name) && !set.off.contains(&format!("{prefix}{name}"))
            })
            .collect()
    };
    let pairs = |all: &[(String, u8, Vec<crate::pad::Chord>)]| {
        let mut pairs = Vec::new();
        for (at, (one, place, chords)) in all.iter().enumerate() {
            for (other, there, others) in &all[at + 1..] {
                if let Some(chord) = chords.iter().find(|chord| others.contains(chord))
                    && place == there
                {
                    pairs.push((one.clone(), other.clone(), chord.name()));
                }
            }
        }
        pairs
    };
    let default = pairs(&chords_of(&[]));
    pairs(&chords_of(&preset.gamepad))
        .into_iter()
        .filter(|(one, other, _)| {
            !default
                .iter()
                .any(|(was, with, _)| was == one && with == other)
        })
        .collect()
}

/// What a mod's preset binds the chord modifier to, `bound` a button
/// (`record::CONTROL_MODIFIER`): the setting, without its `pad.`, and its value.
/// None where it is no button: the modifier is never without one.
pub(crate) fn preset_modifier(bound: &str) -> Option<(String, String)> {
    let button = mod_pad_chord(bound)
        .filter(|chord| chord.modifier.is_none() && !chord.held)
        .map(|chord| crate::pad::button_name(chord.button))
        .filter(|button| modifier_named(button).is_some())?;
    Some((PAD_MODIFIER.strip_prefix("pad.")?.to_string(), button))
}

/// Every button `raw` names (`RT, LB+A`), each as `mod_pad_chord` reads it, the
/// same one once and at most `MAX_BUTTONS`: none where it names none or one that
/// is no button.
pub fn mod_pad_chords(raw: &str) -> Option<Vec<crate::pad::Chord>> {
    let mut chords = Vec::new();
    for part in raw.split(GUN_SEPARATOR) {
        let chord = mod_pad_chord(part)?;
        if !chords.contains(&chord) && chords.len() < crate::pad::MAX_BUTTONS {
            chords.push(chord);
        }
    }
    Some(chords)
}

/// `chords` as a setting names them.
pub(crate) fn chords_name(chords: &[crate::pad::Chord]) -> String {
    gun_chords_name(chords, crate::pad::Chord::name)
}

/// The mod's controller setting (`modpad.<mod>.<input>`) that `name` is, or is
/// the "Guns" one of (`pad_gun.modpad.<mod>.<input>`).
fn mod_pad_name(name: &str) -> Option<&str> {
    let own = name.strip_prefix(PAD_GUN_PREFIX).unwrap_or(name);
    own.starts_with(MODPAD_PREFIX).then_some(own)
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
pub(crate) const ACTIONS: [(Action, &str, &str, Option<Input>, bool); 81] = [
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
        pad_words::SABER_STYLE.words,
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
        pad_words::BAR_SLOTS[0].words,
        Some(Input::Key(KeyCode::Digit1)),
        false,
    ),
    (
        Action::Bar2,
        "bar_2",
        pad_words::BAR_SLOTS[1].words,
        Some(Input::Key(KeyCode::Digit2)),
        false,
    ),
    (
        Action::Bar3,
        "bar_3",
        pad_words::BAR_SLOTS[2].words,
        Some(Input::Key(KeyCode::Digit3)),
        false,
    ),
    (
        Action::Bar4,
        "bar_4",
        pad_words::BAR_SLOTS[3].words,
        Some(Input::Key(KeyCode::Digit4)),
        false,
    ),
    (
        Action::SecondSet,
        "second_set",
        "Action bar second set",
        None,
        false,
    ),
    (
        Action::Bar5,
        "bar_5",
        pad_words::BAR_SLOTS[4].words,
        Some(Input::Key(KeyCode::Digit5)),
        false,
    ),
    (
        Action::Bar6,
        "bar_6",
        pad_words::BAR_SLOTS[5].words,
        Some(Input::Key(KeyCode::Digit6)),
        false,
    ),
    (
        Action::Bar7,
        "bar_7",
        pad_words::BAR_SLOTS[6].words,
        Some(Input::Key(KeyCode::Digit7)),
        false,
    ),
    (
        Action::Bar8,
        "bar_8",
        pad_words::BAR_SLOTS[7].words,
        Some(Input::Key(KeyCode::Digit8)),
        false,
    ),
    (
        Action::Bar9,
        "bar_9",
        pad_words::BAR_SLOTS[8].words,
        Some(Input::Key(KeyCode::Digit9)),
        false,
    ),
    (
        Action::Bar10,
        "bar_10",
        pad_words::BAR_SLOTS[9].words,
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
        "Switch party leader (wheel)",
        None,
        false,
    ),
    (
        Action::WheelCancel,
        "wheel_cancel",
        "Cancel (wheel)",
        None,
        false,
    ),
    (
        Action::PreviousItem,
        "previous_item",
        pad_words::PREVIOUS_ITEM,
        None,
        false,
    ),
    (Action::NextItem, "next_item", "Next item", None, false),
    (
        Action::BarSetup,
        "bar_setup",
        pad_words::BAR_SETUP.words,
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
    (Action::Kata, "kata", "Kata", None, false),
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
        Action::PreviousForm,
        "previous_form",
        "Previous Form",
        None,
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
        pad_words::QUICK_SAVE.words,
        Some(Input::Key(KeyCode::F5)),
        false,
    ),
    (
        Action::QuickLoad,
        "quick_load",
        pad_words::QUICK_LOAD.words,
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
        "Co-op ready",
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
        "Decline a join request",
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
                let (on, went) = live(binding);
                // Only a key down has another binding to give way to.
                let outdone = on
                    && self.0.values().chain(extra.iter()).any(|other| {
                        other.input == binding.input
                            && other.mods != binding.mods
                            && other.mods.covers(binding.mods)
                            && live(other).0
                    });
                (*action, on && !outdone, went && !outdone)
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
    /// The other buttons an input has, by its place in `entries`.
    pub more: BTreeMap<usize, Vec<crate::pad::Chord>>,
    /// Those it has besides with a gun in hand.
    pub guns: BTreeMap<usize, Vec<crate::pad::Chord>>,
}

impl ModPadMap {
    /// Every button the input at `idx` has with any weapon.
    pub fn chords(&self, idx: usize) -> Vec<crate::pad::Chord> {
        (self
            .entries
            .get(idx)
            .and_then(|(_, chord)| *chord)
            .into_iter())
        .chain(self.more.get(&idx).into_iter().flatten().copied())
        .collect()
    }

    /// The buttons the input at `idx` acts on, each button with a gun or not
    /// (`gun`): with one, those it has besides too, less any that another input
    /// that is `active` has with a gun.
    pub fn acting(
        &self,
        idx: usize,
        gun: impl Fn(GamepadButton) -> bool,
        active: impl Fn(usize) -> bool,
    ) -> Vec<crate::pad::Chord> {
        let taken = |chord: &crate::pad::Chord| {
            (self.guns.iter())
                .any(|(other, guns)| *other != idx && guns.contains(chord) && active(*other))
        };
        let mut chords = self.chords(idx);
        chords.retain(|chord| !gun(chord.button) || !taken(chord));
        for chord in self.guns.get(&idx).into_iter().flatten() {
            if gun(chord.button) && !chords.contains(chord) {
                chords.push(*chord);
            }
        }
        chords
    }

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
    /// Whether one of the inputs `on` (`pad::ModActions`) is the one a mod
    /// declares as `id`.
    pub fn any_named(&self, on: &[usize], id: &str) -> bool {
        (on.iter())
            .filter_map(|index| self.entries.get(*index))
            .any(|(entry, _)| entry.input_id == id)
    }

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
                let (on, went) = live(binding);
                let outdone = on
                    && self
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
                Some((idx, on && !outdone, went && !outdone))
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
                    default_gamepad_guns: None,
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
                    default_gamepad_guns: None,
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
    /// The controller's bindings as they were when the controller menu
    /// opened, or when a preset was last saved or applied, so that the
    /// menu knows whether they changed since (`pad_unsaved`). It is not
    /// kept in the file.
    pad_snapshot: Option<BTreeMap<String, String>>,
    /// The controller menu's notes while it is open (`PadEdits`). They are
    /// not kept in the file.
    pad_edits: PadEdits,
    /// The combat mode held for this run (`HELD_COMBAT_MODE`), until the
    /// options change it.
    held_combat_mode: Option<String>,
    /// The sets of controls there are (`ui::vm::ViewModel::pad_sets`), for
    /// what each binds by default (`set_defaults`). They are not kept in the
    /// file.
    pad_sets: Vec<ui::vm::PadSet>,
    /// Whether a minigame is on (`follow_minigame`). The player then has every
    /// one of the game's own controls, whatever the combat mode leaves out
    /// (`played_keys`, `played_pads`). It is not kept in the file.
    minigame: bool,
    /// The combat mode of the mod manager's profile that kjk plays. It takes
    /// the place of `game.combat_mode`, and a held mode comes before it.
    profile_mode: Option<ProfileMode>,
}

/// The controller menu's notes (`ui::screens::pad_presets`) while it is
/// open. The menu opening (`PAD_SNAPSHOT`) forgets them. Every edit on
/// either of its tabs changes the bindings in use at once: nothing waits
/// for a save.
#[derive(Debug, Clone, Default, PartialEq)]
struct PadEdits {
    /// The menu's last save (`ViewModel::pad_saved`).
    saved: Option<(u32, PadSaved, String)>,
    /// The preset whose page the Layout tab shows (`PAD_PAGE`), which the
    /// Bindings tab shows too.
    shown: String,
    /// The bindings screens show the "Guns" bindings
    /// (`ui::screens::key_mapping::GUN_VIEW`, `ViewModel::gun_view`).
    gun_view: bool,
    /// The set of controls the menu shows (`ui::screens::key_mapping
    /// ::PAD_SET_VIEW`, `ViewModel::pad_set_view`): empty for the one in force.
    set_view: String,
    /// What Discard goes back to (`Settings::pad_snapshot`) in the sets of
    /// controls looked at in this visit but the one in use, by their ids.
    snapshots: BTreeMap<String, BTreeMap<String, String>>,
    /// No slot was left to save the Custom bindings into (`PAD_YOURS_SAVE`),
    /// so the changes that came with that answer, which would replace them, are
    /// refused. Any other change, or the end of the frame's changes (`apply`),
    /// ends it.
    refusing: bool,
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

const DEFAULTS: [(&str, &str); 98] = [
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
    (ui::screens::options::ROOM_ECHO, "low"),
    (ui::screens::options::HEADPHONES, "off"),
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
/// Layouts 16 to 20 are the controller overhaul's, which only its test
/// builds wrote before 20: held chords, the power wheel's own steps
/// (`ADDED_18`) and today's defaults. A file of a layout before 16 is
/// brought to `main`'s layout 15 by the steps above, over `main`'s defaults
/// (`MAIN_PAD`, `pads_then`); its controller bindings, defaults and the
/// player's own, are then kept as the saved preset Old Controls, and the
/// bindings in use take today's defaults (`save_original`). A file of a
/// test build (16 to 19) takes today's defaults once, its saved custom
/// presets kept.
const KEY_LAYOUT: (&str, &str) = ("keys.layout", "21");

/// The settings' names of the actions layout 18 added: a file of `main`'s
/// layout 15 or older has them on today's defaults.
const ADDED_18: [&str; 4] = [
    "previous_power",
    "next_power",
    "wheel_previous_interaction",
    "wheel_next_interaction",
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
const RESET_PAGES: [&str; 16] = [
    "options_gameplay",
    "options_sabers",
    "options_mouse",
    "options_controller",
    "options_aim_assist",
    "options_aim_hip",
    "options_aim_ads",
    "options_sound",
    "options_sound_advanced",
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
        "options_sound_advanced" => &[
            ui::screens::options::ROOM_ECHO,
            ui::screens::options::HEADPHONES,
        ],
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
pub fn file() -> Option<PathBuf> {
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

    /// The keyboard's and the mouse's bindings and the mouse's settings as
    /// the defaults of the set of controls in use have them
    /// (`ui::vm::ViewModel::key_defaults`, `mouse_defaults`), for Mouse and
    /// Keyboard's Default and its rows.
    pub fn keys_defaults(&self) -> (Vec<KeyRow>, Vec<(String, String)>) {
        let mut defaults = Settings::defaults();
        defaults.values.extend(self.set_keys());
        let mouse = [
            ui::screens::key_mapping::MOUSE_SENSITIVITY,
            ui::screens::key_mapping::MOUSE_INVERT,
        ]
        .into_iter()
        .filter_map(|key| Some((key.to_string(), defaults.value(key)?.to_string())))
        .collect();
        (defaults.rows(), mouse)
    }

    /// The defaults alone: no file, no path, nothing saved.
    pub fn defaults() -> Settings {
        Settings {
            values: Settings::default_values(),
            path: None,
            held_rules: HELD_RULES.get().copied(),
            pad_snapshot: None,
            pad_edits: PadEdits::default(),
            held_combat_mode: HELD_COMBAT_MODE.get().cloned(),
            minigame: false,
            pad_sets: Vec::new(),
            profile_mode: None,
        }
    }

    /// Makes the settings follow the combat mode `mode` of the profile that
    /// kjk plays, or `settings.json` alone when it is `None`. It answers
    /// whether that changed.
    pub fn follow(&mut self, mode: Option<ProfileMode>) -> bool {
        let changed = self.profile_mode != mode;
        self.profile_mode = mode;
        changed
    }

    /// These settings with the combat mode of `profile`, for a caller that
    /// only reads them.
    pub fn of_profile(mut self, profile: Option<&crate::profile::LoadedProfile>) -> Settings {
        self.follow(profile.and_then(|loaded| ProfileMode::of(&loaded.profile)));
        self
    }

    /// Changes the combat mode of the profile when `key` is a setting that
    /// the profile decides, and answers whether it is one. The profile always
    /// decides the combat mode. It also decides the saber rules while its
    /// mode is Jedi Academy or Advanced, which are the names of those rules.
    /// `settings.json` then keeps what it has.
    fn set_in_profile(&mut self, key: &str, value: &str) -> bool {
        let Some(profile) = &mut self.profile_mode else {
            return false;
        };
        let decides = match key {
            ui::screens::combat_options::COMBAT_MODE_KEY => true,
            SABER_RULES => profile.rules().is_some(),
            _ => false,
        };
        if decides && profile.mode != value {
            profile.mode = value.to_string();
            // Settings that are saved nowhere change no profile either.
            if let (Some(file), Some(_)) = (&profile.file, &self.path) {
                crate::profile_mode::save(file.clone(), value.to_string());
            }
        }
        decides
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
        // The file is written whole beside its place and renamed into it, so
        // a program that stops while writing leaves the old settings. The mod
        // manager's keys (`mods.`) are kept as the file has them now, because
        // `kjk profile use` can change them while the game runs.
        let paths = crate::profile::manager_paths();
        if let Err(error) =
            mod_manager::store::write_game_settings(paths.as_ref(), path, &self.values)
        {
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
            minigame: false,
            pad_sets: Vec::new(),
            profile_mode: None,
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
        // The bindings in use become the set of controls `value`'s
        // (`switch_pad_set`).
        if key == PAD_LIVE {
            self.switch_pad_set(value);
            return;
        }
        // A saved preset shared (`control_share`) changes nothing here.
        if key == ui::screens::key_mapping::PAD_PRESET_SHARE {
            return;
        }
        // The bindings screens' switch to the "Guns" bindings: no
        // binding changes.
        if key == GUN_VIEW {
            self.pad_edits.gun_view = value == "true";
            return;
        }
        // The menu's switch of sets of controls: no binding changes.
        if key == ui::screens::key_mapping::PAD_SET_VIEW {
            self.pad_edits.set_view = value.to_string();
            return;
        }
        // The Layout tab's page, for the Bindings tab: no binding changes.
        if key == PAD_PAGE {
            self.pad_edits.shown = value.to_string();
            return;
        }
        // A preset applied is the one both tabs show.
        if key == PAD_PRESET {
            self.pad_edits.shown = value.to_string();
        }
        let bound = pad_binding(key) || mod_pad_name(key).is_some();
        if self.pad_edits.refusing && bound {
            warn!("{key}: not changed, as the Custom bindings could not be saved");
            return;
        }
        self.pad_edits.refusing = false;
        // Only a change of a binding or of a preset can change the preset the
        // bindings come from. The display's reset, a slider's step or the menu
        // opening cannot.
        if !bound && (key, value) != ("reset", "pad") && !PRESET_CHANGES.contains(&key) {
            self.apply_change(key, value);
            return;
        }
        // A change may apply others on its way, as a preset's edit does
        // (by `apply_change`, so that only this outer change notes the
        // preset), and the preset noted before it is put back when the
        // bindings match none after it.
        let before = match self.base_read(PAD_BASE) {
            Some(base) if !base.is_empty() => base,
            _ => self.pad_preset_name(),
        };
        let was = bound.then(|| self.pad_bindings());
        self.apply_change(key, value);
        // A binding sent again as it was, as Discard changes sends them all,
        // is no edit.
        let edited = was.is_some_and(|was| was != self.pad_bindings());
        // Custom bindings put back in use come from the preset they had
        // (`PAD_YOURS`), which `apply_change` noted.
        let before = if key == PAD_PRESET && value == PAD_YOURS {
            self.base_read(PAD_BASE).unwrap_or(before)
        } else {
            before
        };
        let matched = self.pad_preset_name();
        // An edit that makes new Custom bindings replaces the ones kept
        // aside: there is only ever one set (the menu asks first,
        // `pad_presets::ask_replace_yours`).
        let binding = edited
            && (pad_binding(key)
                || (self.own_mod_prefix()).is_some_and(|own| {
                    mod_pad_name(key).is_some_and(|name| name.starts_with(&own))
                }));
        if matched.is_empty() && binding && self.yours_kept() {
            self.drop_yours();
        }
        // An edit that makes Custom bindings of the preset whose page both
        // tabs showed moves them to the Custom bindings' page, so that the
        // tabs show the bindings just changed, in use, and not that preset
        // as one to apply.
        if matched.is_empty()
            && binding
            && (self.pad_edits.shown.is_empty() || self.pad_edits.shown == before)
        {
            self.pad_edits.shown = PAD_YOURS.to_string();
        }
        let base = if matched.is_empty() { before } else { matched };
        // The preset kept is one no set has now: its mod is not read yet (at the
        // main menu), or is gone. It stays in the file, and reads as Default
        // until it is there again (`pad_base_name`).
        if base.is_empty() && self.base_unread(PAD_BASE).is_some() {
            return;
        }
        let kept = self.base_kept(&base);
        if self.value(PAD_BASE).unwrap_or("") != kept {
            if kept.is_empty() {
                self.values.remove(PAD_BASE);
            } else {
                self.values.insert(PAD_BASE.into(), kept);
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
        let base = self.base_read(PAD_BASE).unwrap_or_else(String::new);
        let known = pad_preset_bindings(&base).is_some()
            || self.set_preset(&base).is_some()
            || ui::screens::key_mapping::custom_number(&base)
                .is_some_and(|number| self.pad_custom_saved(number));
        if known {
            base
        } else {
            PAD_PRESETS[0].0.to_string()
        }
    }

    /// `key` set to `value`; `reset` puts a page's settings (or `keys`, or
    /// the pad's chords, `pad`) back. Keys must name a key a binding may
    /// use, chords a chord (or `none`).
    fn apply_change(&mut self, key: &str, value: &str) {
        // A mod's control of no mode's own is kept as with the chord modifier
        // on its default button (`mod_pads` reads it so).
        let shared = (mod_pad_name(key).is_some() && self.mod_shared(key))
            .then_some(value)
            .and_then(|value| self.swapped_named(value));
        let value = shared.as_deref().unwrap_or(value);
        // The controller binds no Crouch (toggle), nor Free look's second
        // key (`PAD_UNSHOWN`).
        if pad_action(key).is_some_and(|action| PAD_UNSHOWN.contains(&action)) {
            warn!(
                "{key}: the controller binds none of it (Toggle crouch; Free look's second key is Orbit's more buttons)"
            );
            return;
        }
        // A chord on an unbound chord modifier (`none+South`, as a swap in
        // the key mapping moves one) is kept on the button the modifier was.
        // An action's several buttons (`pad.jump = South,RightThumb`) each
        // so, the same one named once and at most `MAX_BUTTONS` kept.
        let kept;
        let value =
            if (pad_action(key).is_some() || key.starts_with(MODPAD_PREFIX)) && value != UNBOUND {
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
        if key == PAD_PRESET && value == PAD_YOURS {
            let Some(base) = self.yours_base() else {
                warn!("no Custom bindings kept to apply");
                return;
            };
            let kept = self.yours_bindings();
            let mods = self.preset_leaves();
            self.set_pad_bindings(kept);
            self.values.extend(mods);
            let base = (self.base_unread(PAD_YOURS_BASE)).unwrap_or_else(|| self.base_kept(&base));
            self.values.insert(PAD_BASE.into(), base);
            self.drop_yours();
            self.pad_snapshot = Some(self.pad_bindings());
            self.save();
            return;
        }
        if key == PAD_PRESET {
            // Custom bindings, which match no preset, are kept aside
            // rather than lost, with the preset they come from: the
            // Layout tab lists them first, to apply again.
            if self.pad_preset_name().is_empty() {
                self.keep_yours();
            }
            let saved = ui::screens::key_mapping::custom_number(value)
                .filter(|number| self.pad_custom_saved(*number))
                .map(|number| self.pad_custom(number));
            let built_in = pad_preset_bindings(value);
            let of_set = self.set_preset(value);
            if saved.is_none() && built_in.is_none() && of_set.is_none() {
                warn!("{value}: no controller preset of that name");
                return;
            }
            // A saved preset holds every binding of the game's own
            // actions as it was saved.
            let mods = self.preset_leaves();
            self.set_pad_bindings(saved.unwrap_or_else(BTreeMap::new));
            self.values.extend(mods);
            if let Some(built_in) = built_in {
                self.values.extend(self.set_defaults());
                for (name, chord) in built_in {
                    self.values.insert(preset_key(name), (*chord).into());
                }
            }
            self.values.extend(of_set.unwrap_or_else(BTreeMap::new));
            if ui::screens::key_mapping::custom_number(value)
                .is_some_and(|number| self.pad_custom_old(number))
            {
                self.mods_as_they_were();
            }
            self.pad_snapshot = Some(self.pad_bindings());
            self.save();
            return;
        }
        if key == ui::screens::pad_menu::USE_OLD {
            self.use_old();
            return;
        }
        // The Custom bindings kept aside let go (Restore, or Replace in
        // the question before new ones replace them).
        if key == PAD_YOURS_DROP {
            self.drop_yours();
            self.save();
            return;
        }
        // The Custom bindings kept aside saved as the preset of the empty
        // slot the value names, and let go: the bindings in use stay. Where
        // that slot was filled since the player was asked, as by the preset
        // applied before this (`keep_yours`), they take the first empty one.
        if key == PAD_YOURS_SAVE {
            if !self.yours_kept() {
                warn!("no Custom bindings kept to save");
                return;
            }
            let Some(number) = ui::screens::key_mapping::custom_number(value)
                .into_iter()
                .chain(1..=PAD_CUSTOM_MAX)
                .find(|number| {
                    (1..=PAD_CUSTOM_MAX).contains(number) && !self.pad_custom_saved(*number)
                })
            else {
                warn!("{value}: no empty custom controller preset slot; the Custom bindings stay");
                self.pad_edits.refusing = true;
                return;
            };
            let kept = self.yours_bindings();
            self.set_pad_custom(number, &kept);
            self.drop_yours();
            self.note_saved(PadSaved::As, &ui::screens::key_mapping::custom_name(number));
            self.save();
            return;
        }
        // The controller's bindings in use saved into the custom preset's
        // slot the value names, over what it held. They match it then, so
        // it is the preset in use. The note says how: back into the custom
        // preset they came from, over another, as a new one from a custom
        // preset, or into an empty slot.
        if key == PAD_PRESET_SAVE {
            let Some(number) = ui::screens::key_mapping::custom_number(value) else {
                warn!("{value}: no custom controller preset to save into");
                return;
            };
            let from = self.pad_base_name();
            let how = if from == value && self.pad_custom_saved(number) {
                PadSaved::To
            } else if self.pad_custom_saved(number) {
                PadSaved::Over
            } else if ui::screens::key_mapping::custom_number(&from).is_some() {
                PadSaved::New
            } else {
                PadSaved::As
            };
            self.note_saved(how, value);
            let bindings = self.pad_bindings();
            self.set_pad_custom(number, &bindings);
            self.pad_snapshot = Some(bindings);
            self.save();
            return;
        }
        // The controller menu opening notes the bindings it opens with, so
        // that it knows whether they changed since (`pad_unsaved`), and
        // forgets its notes of the last visit.
        if key == PAD_SNAPSHOT {
            self.pad_snapshot = Some(self.pad_bindings());
            self.pad_edits = PadEdits::default();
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
            self.save();
            return;
        }
        // A saved preset renamed. The name is kept as `key_mapping::preset_name`
        // makes it, and an empty one gives the preset its slot's name back,
        // or where another has that, the next number's. Its bindings stay as
        // they are.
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
            let own = ui::screens::key_mapping::slot_name(number);
            let taken = (1..=PAD_CUSTOM_MAX)
                .filter(|other| *other != number && self.pad_custom_saved(*other))
                .any(|other| self.custom_title(other) == own);
            let name = if name.is_empty() && taken {
                self.numbered_name(Some(number))
            } else {
                name
            };
            if name.is_empty() || name == own {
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
                // The keys the set of controls in use has of its own, and the
                // mods' of no set, not another set's (Classic's while Jedi
                // Academy's are reset).
                let live = self.pad_set().to_string();
                let others: Vec<String> = (self.pad_sets.iter())
                    .filter(|set| set.id != live && set.binds)
                    .map(|set| format!("{MODKEY_PREFIX}{}.", set.id))
                    .collect();
                self.values.retain(|name, _| {
                    let own = name.starts_with(MODKEY_PREFIX)
                        && !others.iter().any(|other| name.starts_with(other));
                    !own
                });
                self.values.extend(self.set_keys());
            }
            ("reset", "pad") => {
                let defaults = self.set_defaults();
                self.set_pad_bindings(defaults);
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
                    if !self.set_in_profile(name, &defaults[*name]) {
                        self.values
                            .insert(name.to_string(), defaults[*name].clone());
                    }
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
                // The modifier is never unbound: without it no chord works, as
                // main has it. Unbound on a named button (`none+LeftTrigger`,
                // as an older file or Cancel may name it), that button is
                // chosen.
                if let Some(was) = button.strip_prefix(UNBOUND_MODIFIER_PREFIX) {
                    self.apply_change(PAD_MODIFIER, was);
                    return;
                }
                if button == UNBOUND {
                    warn!("the chord modifier cannot be unbound");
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
            // A mod's action likewise, `same` where it has none: the mod may give
            // it one by default.
            (name, value) if name.starts_with(PAD_GUN_PREFIX) && mod_pad_name(name).is_some() => {
                let guns = match value {
                    GUN_SAME | UNBOUND | "" => Some(GUN_SAME.to_string()),
                    value => mod_pad_chords(value).map(|chords| chords_name(&chords)),
                };
                let Some(guns) = guns else {
                    warn!("{value}: not a chord a binding may use");
                    return;
                };
                self.values.insert(name.to_string(), guns);
            }
            // "Same as all weapons", which unbinding with a gun is too (no
            // "Guns" binding is ever none): kept as `same` only where a
            // preset's default gives the action an override (`pad::GUN`), which
            // it then does not keep; elsewhere no setting says it.
            (name, value)
                if (value == GUN_SAME || value == UNBOUND || value.is_empty())
                    && pad_gun_action(name).is_some() =>
            {
                let defaulted = pad_gun_action(name).is_some_and(|action| {
                    !crate::pad::PadMap::defaults().gun_chords(action).is_empty()
                });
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
            (name, value) => {
                if name == SABER_RULES {
                    self.held_rules = None;
                }
                if name == ui::screens::combat_options::COMBAT_MODE_KEY {
                    self.held_combat_mode = None;
                }
                if self.set_in_profile(name, value) {
                    return;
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
        )
    }

    /// `rows` with what the set of controls in use calls the game's own actions
    /// (`ui::vm::PadSet::names`).
    fn renamed(&self, mut rows: Vec<KeyRow>) -> Vec<KeyRow> {
        for (action, words) in self.live_set().map_or(&[][..], |set| &set.names) {
            for row in rows.iter_mut().filter(|row| row.action == *action) {
                row.label.clone_from(words);
                row.renamed = true;
            }
        }
        rows
    }

    /// The set of controls in use, where there are any.
    fn live_set(&self) -> Option<&ui::vm::PadSet> {
        self.pad_sets.iter().find(|set| set.id == self.pad_set())
    }

    /// The set of controls in use where it stops any of the game's own controls
    /// now: none does while a minigame is on.
    fn stopping_set(&self) -> Option<&ui::vm::PadSet> {
        (self.live_set()).filter(|set| !self.minigame && !set.stops.is_empty())
    }

    /// `keys` as they act in play: without what a mod's combat mode leaves out
    /// (`ui::vm::PadSet::stops`). A minigame, which the mode does not play,
    /// has them all.
    pub fn played_keys(&self) -> KeyMap {
        let mut keys = self.keys();
        if let Some(set) = self.stopping_set() {
            let stopped = stopped(set);
            keys.0.retain(|action, _| !stopped.contains(action));
        }
        keys
    }

    /// `pads` likewise, the left stick too (`ui::vm::PadSet::still`).
    pub fn played_pads(&self) -> crate::pad::PadMap {
        let pads = self.pads();
        let Some(set) = self.stopping_set() else {
            return pads;
        };
        let stopped = stopped(set);
        let mut pads = pads.only(|action| !stopped.contains(&action));
        pads.still = set.still;
        pads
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

    /// Whether the controller's chord modifier is unbound
    /// (`PadMap::without_modifier`): never now, as main has it. A file
    /// that unbound it, from a test build, has it bound again.
    fn modifier_unbound(&self) -> bool {
        false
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
        let moves = |chord: crate::pad::Chord| crate::pad::Chord {
            modifier: chord.modifier.map(swap),
            button: swap(chord.button),
            held: chord.held,
        };
        let current = self.pads_kept();
        // Every button an action has (`PadMap::more`) moves the same way.
        for (action, name, ..) in ACTIONS {
            let chords = current.chords(action);
            if chords.is_empty() {
                continue;
            }
            let moved: Vec<crate::pad::Chord> = chords.iter().copied().map(moves).collect();
            if moved != chords {
                self.values.insert(
                    format!("pad.{name}"),
                    gun_chords_name(&moved, crate::pad::Chord::name),
                );
            }
        }
        // So do the controls the set in use has of its own (Classic's slots and
        // targets), bound or by default.
        let live = self.pad_set();
        let own: Vec<(String, String)> = (self.pad_sets.iter())
            .filter(|set| set.id == live)
            .flat_map(|set| &set.own)
            .filter_map(|(name, default)| {
                let chords = mod_pad_chords(self.values.get(name).unwrap_or(default))?;
                let moved: Vec<crate::pad::Chord> = chords.iter().copied().map(moves).collect();
                (moved != chords).then(|| (name.clone(), chords_name(&moved)))
            })
            .collect();
        self.values.extend(own);
        // The "Guns" bindings move with it too.
        for (action, name, ..) in ACTIONS {
            let chords = current.gun_chords(action);
            let moved: Vec<crate::pad::Chord> = chords.iter().copied().map(moves).collect();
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
        if !self.own_mods_match(&BTreeMap::new()) {
            return None;
        }
        let pads = self.pads();
        PAD_PRESETS.iter().find_map(|(name, bindings)| {
            let preset = self.as_set(preset_map(self.set_binds(), bindings));
            preset.same_bindings(&pads).then_some(*name)
        })
    }

    /// The names of every preset the pad's bindings match
    /// (`ui::vm::ViewModel::pad_matched`): built-in ones first, then saved
    /// ones in their slots' order (`custom_1`).
    pub fn pad_preset_names(&self) -> Vec<String> {
        let pads = self.pads();
        let own_default = self.own_mods_match(&BTreeMap::new());
        let built_in =
            (PAD_PRESETS.iter().filter(|_| own_default)).filter_map(|(name, bindings)| {
                let preset = self.as_set(preset_map(self.set_binds(), bindings));
                preset.same_bindings(&pads).then(|| (*name).to_string())
            });
        let saved = (1..=PAD_CUSTOM_MAX)
            .filter(|number| self.pad_custom_saved(*number))
            .filter(|number| {
                let custom = self.with_custom(*number);
                self.as_set(custom.pads()).same_bindings(&pads)
                    && self.own_mods_match(&custom.values)
            })
            .map(ui::screens::key_mapping::custom_name);
        built_in
            .chain(self.set_presets_matched(&pads))
            .chain(saved)
            .collect()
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
        if let Some(name) = self.set_presets_matched(&pads).into_iter().next() {
            return name;
        }
        (1..=PAD_CUSTOM_MAX)
            .filter(|number| self.pad_custom_saved(*number))
            .find(|number| {
                let custom = self.with_custom(*number);
                self.as_set(custom.pads()).same_bindings(&pads)
                    && self.own_mods_match(&custom.values)
            })
            .map_or_else(String::new, ui::screens::key_mapping::custom_name)
    }

    /// The set of controls whose bindings are the ones in use
    /// (`ui::vm::PadSet::id`, `PAD_LIVE`): Jedi Academy's where the file
    /// names none.
    pub fn pad_set(&self) -> &str {
        (self.values.get(PAD_LIVE)).map_or(crate::combat_modes::PAD_SET_JA, String::as_str)
    }

    /// The set of controls picked on the controller menu's switch
    /// (`ui::vm::ViewModel::pad_set_view`), empty for the one in force.
    pub fn pad_set_view(&self) -> &str {
        &self.pad_edits.set_view
    }

    /// Notes the sets of controls there are (`pad_sets`). Whether they, or
    /// what they bind, changed. The keys follow a set's own defaults
    /// (`follow_set_keys`).
    pub fn note_pad_sets(&mut self, sets: &[ui::vm::PadSet]) -> bool {
        let new = self.pad_sets != sets;
        if new {
            let before = std::mem::replace(&mut self.pad_sets, sets.to_vec());
            if self.follow_set_keys(&before) {
                self.save();
            }
        }
        new
    }

    /// The keys of each set of controls moved to the defaults it has now, where
    /// it had others `before`: Classic has Use on no key and Solo mode on V only
    /// with the original games' keys (`combat_options::controls_preset`). A key
    /// the player chose stays, and so does one whose new default the player gave
    /// another action of that set. Whether any moved.
    fn follow_set_keys(&mut self, before: &[ui::vm::PadSet]) -> bool {
        let defaults = Settings::default_values();
        let mut moved = Vec::new();
        for set in self.pad_sets.iter().filter(|set| set.binds) {
            let Some(was) = before.iter().find(|was| was.binds && was.id == set.id) else {
                continue;
            };
            let (old, new) = (&was.keys.defaults, &set.keys.defaults);
            if old == new {
                continue;
            }
            let kept = if set.id == self.pad_set() {
                String::new()
            } else {
                pad_set_kept(&set.id)
            };
            let of = |keys: &[(String, String)], action: &str| -> Option<String> {
                (keys.iter())
                    .find(|(name, _)| name == action)
                    .map(|(_, key)| key.clone())
                    .or_else(|| defaults.get(&format!("key.{action}")).cloned())
            };
            for (_, action, ..) in ACTIONS {
                let (Some(from), Some(to)) = (of(old, action), of(new, action)) else {
                    continue;
                };
                let name = format!("{kept}key.{action}");
                if from == to || self.value(&name) != Some(from.as_str()) {
                    continue;
                }
                let taken = to != UNBOUND
                    && ACTIONS.iter().any(|(_, other, ..)| {
                        let bound = self.value(&format!("{kept}key.{other}"));
                        *other != action
                            && bound == Some(to.as_str())
                            && of(old, other).as_deref() != bound
                    });
                if !taken {
                    moved.push((name, to));
                }
            }
        }
        let any = !moved.is_empty();
        self.values.extend(moved);
        any
    }

    /// What the set in use binds by default that Jedi Academy's does not
    /// (`ui::vm::PadSet::defaults`), by the actions' names.
    fn set_binds(&self) -> &[(String, String)] {
        let live = self.pad_set();
        (self.pad_sets.iter())
            .find(|set| set.id == live)
            .map_or(&[], |set| &set.defaults)
    }

    /// `set_binds`, by their settings.
    fn set_defaults(&self) -> Vec<(String, String)> {
        (self.set_binds().iter())
            .map(|(action, chord)| (preset_key(action), chord.clone()))
            .collect()
    }

    /// The set in use's own built-in presets (`ui::vm::PadSet::presets`), each
    /// with its name (`set_1`) and what it binds, by the settings, with what
    /// the set binds by default.
    fn set_presets(&self) -> Vec<(String, BTreeMap<String, String>)> {
        let live = self.pad_set();
        (self.pad_sets.iter().filter(|set| set.id == live))
            .flat_map(|set| &set.presets)
            .zip(1..)
            .map(|(preset, number)| {
                let own =
                    (preset.binds.iter()).map(|(name, chord)| (preset_key(name), chord.clone()));
                (
                    ui::screens::key_mapping::set_preset_name(number),
                    self.set_defaults().into_iter().chain(own).collect(),
                )
            })
            .collect()
    }

    /// The set in use's own built-in presets by their names (`set_1`), each with
    /// its title.
    fn set_titles(&self) -> Vec<(String, &str)> {
        let live = self.pad_set();
        (self.pad_sets.iter().filter(|set| set.id == live))
            .flat_map(|set| &set.presets)
            .zip(1..)
            .map(|(preset, number)| {
                (
                    ui::screens::key_mapping::set_preset_name(number),
                    preset.title.as_str(),
                )
            })
            .collect()
    }

    /// The preset `base` as the file keeps it for what the bindings come from: a
    /// set's own with its title (`set_2:Lefty`), as a mod added or taken out
    /// gives the presets after its own other numbers.
    fn base_kept(&self, base: &str) -> String {
        (self.set_titles().iter())
            .find(|(name, _)| name == base)
            .map_or_else(|| base.to_string(), |(_, title)| format!("{base}:{title}"))
    }

    /// The preset the setting `key` keeps (`base_kept`), by the name it has now:
    /// empty where its mod is gone.
    fn base_read(&self, key: &str) -> Option<String> {
        let kept = self.value(key)?;
        let Some((name, title)) = kept.split_once(':') else {
            return Some(kept.to_string());
        };
        let titles = self.set_titles();
        let now = (titles.iter())
            .find(|(own, now)| own == name && *now == title)
            .or_else(|| titles.iter().find(|(_, now)| *now == title));
        Some(now.map_or_else(String::new, |(name, _)| name.clone()))
    }

    /// What the setting `key` keeps where that is a preset which the set in use
    /// does not have now (`base_read`), as the file has it.
    fn base_unread(&self, key: &str) -> Option<String> {
        let unread = self.base_read(key).is_some_and(|base| base.is_empty());
        (self.value(key).filter(|kept| unread && !kept.is_empty())).map(str::to_string)
    }

    /// What the set in use's preset `name` binds (`set_presets`).
    fn set_preset(&self, name: &str) -> Option<BTreeMap<String, String>> {
        (self.set_presets().into_iter())
            .find(|(preset, _)| preset == name)
            .map(|(_, binds)| binds)
    }

    /// The defaults with `binds`, a preset's settings, over them.
    fn defaults_with(binds: &BTreeMap<String, String>) -> Settings {
        let mut settings = Settings::defaults();
        settings.values.extend(binds.clone());
        settings
    }

    /// The names of the set in use's own presets that the bindings match,
    /// `pads` the game's own.
    fn set_presets_matched(&self, pads: &crate::pad::PadMap) -> Vec<String> {
        (self.set_presets().into_iter())
            .filter(|(_, binds)| {
                self.as_set(Settings::defaults_with(binds).pads())
                    .same_bindings(pads)
                    && self.own_mods_match(binds)
            })
            .map(|(name, _)| name)
            .collect()
    }

    /// Whether the saved preset `number` is the one an update kept
    /// (`pad_menu::ORIGINAL_MARK`).
    fn pad_custom_old(&self, number: usize) -> bool {
        let mark = custom_key(number, ui::screens::pad_menu::ORIGINAL_MARK);
        self.pad_custom_saved(number) && self.value(&mark) == Some("1")
    }

    /// Old Controls in the set of controls in use, as it begins: the preset
    /// copied from the set before it, or, where that has none any more, one in
    /// the first empty slot, made of what the update kept (`PAD_SET_OLD`).
    /// It holds the set's own controls as they were then too, and those in
    /// use unchanged since take their defaults, as the game's own did at the
    /// update. Its number; none where no update kept any, or no slot is empty.
    fn keep_old(&mut self) -> Option<usize> {
        let number = self.keep_old_as_was()?;
        // The set's own controls moved since, that the player never bound.
        let live = self.pad_set().to_string();
        let old: Vec<(String, String)> = (self.pad_sets.iter())
            .filter(|set| set.id == live)
            .flat_map(|set| &set.old)
            .map(|(name, chord)| (custom_key(number, name), chord.clone()))
            .collect();
        for (name, chord) in old {
            self.values.entry(name).or_insert(chord);
        }
        Some(number)
    }

    /// `keep_old` with what the update kept alone.
    fn keep_old_as_was(&mut self) -> Option<usize> {
        let own = self.own_mod_prefix()?;
        let kept: BTreeMap<String, String> = (self.values.iter())
            .filter_map(|(name, value)| Some((name.strip_prefix(PAD_SET_OLD)?, value)))
            .filter(|(name, _)| pad_binding(name) || name.starts_with(&own))
            .map(|(name, value)| (name.to_string(), value.clone()))
            .collect();
        let copied = (1..=PAD_CUSTOM_MAX).find(|number| self.pad_custom_old(*number));
        if kept.is_empty() {
            // An update before each set had its own: as they are now.
            let number = copied?;
            let now = self.values.range(own.clone()..);
            let now: Vec<(String, String)> = now
                .take_while(|(name, _)| name.starts_with(&own))
                .map(|(name, value)| (custom_key(number, name), value.clone()))
                .collect();
            self.values.extend(now);
            return Some(number);
        }
        let number = copied
            .or_else(|| (1..=PAD_CUSTOM_MAX).find(|number| !self.pad_custom_saved(*number)))?;
        let prefix = custom_key(number, "");
        self.values.retain(|name, value| {
            !name.starts_with(&prefix) && !(name.starts_with(&own) && kept.get(name) == Some(value))
        });
        for (name, value) in kept {
            self.values.insert(custom_key(number, &name), value);
        }
        self.values.insert(
            custom_key(number, PAD_CUSTOM_NAME),
            ORIGINAL_NAME.to_string(),
        );
        self.values.insert(
            custom_key(number, ui::screens::pad_menu::ORIGINAL_MARK),
            "1".into(),
        );
        Some(number)
    }

    /// Old Controls in use in every set of controls (`pad_menu::KEEP_OLD`):
    /// those used so far now, and any other as it begins (`begin_set`).
    fn use_old(&mut self) {
        let live = self.pad_set().to_string();
        let others: Vec<String> = (self.values.keys())
            .filter_map(|name| {
                name.strip_prefix(PAD_SET_KEPT)?
                    .strip_suffix(PAD_SET_EVER)?
                    .strip_suffix(':')
            })
            .filter(|set| *set != live)
            .map(str::to_string)
            .collect();
        for set in others.into_iter().chain([live]) {
            self.switch_pad_set(&set);
            let old = (1..=PAD_CUSTOM_MAX).find(|number| self.pad_custom_old(*number));
            if let Some(number) = old {
                self.apply_change(PAD_PRESET, &ui::screens::key_mapping::custom_name(number));
            }
        }
        self.values.insert(PAD_SET_OLD_KEPT.into(), "true".into());
        self.save();
    }

    /// `pad_preset_rows` as the set of controls in use has them.
    pub fn preset_rows(&self) -> Vec<(String, Vec<KeyRow>)> {
        let mut rows = preset_rows_in(&self.set_defaults(), |settings| self.rows_of(settings));
        rows.extend(
            (self.set_presets().into_iter())
                .map(|(name, binds)| (name, self.rows_of(Settings::defaults_with(&binds)))),
        );
        rows
    }

    /// The controller's rows of `preset`, bindings kept apart from those in
    /// use, as the set of controls in use has them (`pad_rows`): compared with
    /// those in use, only what they bind differs.
    fn rows_of(&self, mut preset: Settings) -> Vec<KeyRow> {
        preset.pad_sets.clone_from(&self.pad_sets);
        (preset.values).insert(PAD_LIVE.into(), self.pad_set().to_string());
        preset.pad_rows()
    }

    /// The keys the set in use has by default that Jedi Academy's does not
    /// (`ui::vm::KeySet::defaults`), by their settings.
    fn set_keys(&self) -> Vec<(String, String)> {
        let live = self.pad_set();
        (self.pad_sets.iter())
            .filter(|set| set.id == live)
            .flat_map(|set| &set.keys.defaults)
            .map(|(action, key)| (format!("key.{action}"), key.clone()))
            .collect()
    }

    /// The set in use, just put there for the first time, on its own defaults,
    /// controller and keys, with no saved preset nor Custom bindings: none of
    /// another set's are its too. After an update that kept Old Controls it has
    /// them as a preset of its own (`keep_old`), in use where the player kept
    /// them (`PAD_SET_OLD_KEPT`, or in use in the set before it, `old_in_use`).
    fn begin_set(&mut self, old_in_use: bool) {
        let theirs: Vec<String> = (1..=PAD_CUSTOM_MAX)
            .filter(|number| self.pad_custom_saved(*number) && !self.pad_custom_old(*number))
            .map(|number| custom_key(number, ""))
            .collect();
        (self.values).retain(|name, _| !theirs.iter().any(|preset| name.starts_with(preset)));
        self.drop_yours();
        self.values.remove(PAD_BASE);
        let old = self.keep_old();
        // Old Controls has what the mode always needs (`ui::vm::PadSet::always`).
        if let Some(number) = old {
            let live = self.pad_set();
            let always: Vec<(String, String)> = (self.pad_sets.iter())
                .filter(|set| set.id == live)
                .flat_map(|set| (set.defaults.iter()).filter(|(name, _)| set.always.contains(name)))
                .map(|(name, chord)| (custom_key(number, &preset_key(name)), chord.clone()))
                .collect();
            self.values.extend(always);
        }
        let own = format!(".{}.", self.pad_set());
        // A file from before the sets had one list of keys for every mode: the
        // player's keys go on acting here, but for those the set has its own
        // default for.
        let was: Vec<(String, String)> = if old.is_some() {
            let own = self.set_keys();
            (self.values.iter())
                .filter(|(name, _)| {
                    name.starts_with("key.") && !own.iter().any(|(key, _)| key == *name)
                })
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect()
        } else {
            Vec::new()
        };
        for page in ["pad", "keys"] {
            // The other mods' stay as they are, and so do the set's own keys,
            // which only the player can have set: no preset keeps them.
            let mods: Vec<(String, String)> = (self.values.iter())
                .filter(|(name, _)| {
                    name.starts_with(MODKEY_PREFIX)
                        || (mod_pad_name(name).is_some() && !name.contains(&own))
                })
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            self.apply_change("reset", page);
            self.values.extend(mods);
        }
        self.values.extend(was);
        if let Some(number) = old
            && (old_in_use || self.values.contains_key(PAD_SET_OLD_KEPT))
        {
            let mods = self.preset_leaves();
            self.set_pad_bindings(self.pad_custom(number));
            self.values.extend(mods);
        }
    }

    /// The start of the settings of the controls the set in use has of its
    /// own (`modpad.<its mod>.`, Classic's target buttons): its presets and
    /// Custom bindings hold them, and Default puts them back. None for Jedi
    /// Academy's, whose presets hold no mod's.
    fn own_mod_prefix(&self) -> Option<String> {
        self.values
            .get(PAD_LIVE)
            .map(|set| format!("{MODPAD_PREFIX}{set}."))
    }

    /// The mods' bindings a preset applied leaves as they are: all but the
    /// set in use's own (`own_mod_prefix`).
    fn preset_leaves(&self) -> BTreeMap<String, String> {
        let mut mods = self.mod_pad_bindings();
        if let Some(own) = self.own_mod_prefix() {
            mods.retain(|name, _| !mod_pad_name(name).is_some_and(|name| name.starts_with(&own)));
        }
        mods
    }

    /// Whether the set in use's own controls (`own_mod_prefix`) are bound as
    /// `bindings`, a preset's, have them.
    fn own_mods_match(&self, bindings: &BTreeMap<String, String>) -> bool {
        let live = self.pad_set();
        let defaults: BTreeMap<&str, &str> = (self.pad_sets.iter())
            .filter(|set| set.id == live)
            .flat_map(|set| &set.own)
            .map(|(name, chord)| (&**name, &**chord))
            .collect();
        self.own_mod_prefix().is_none_or(|own| {
            // One on its default is as one the file does not name.
            let of = |values: &BTreeMap<String, String>| -> Vec<(String, String)> {
                (values.iter())
                    .filter(|(name, _)| mod_pad_name(name).is_some_and(|name| name.starts_with(&own)))
                    // A "Guns" one of `same` is as none.
                    .filter(|(name, value)| {
                        let default = defaults.get(&***name).copied().unwrap_or(UNBOUND);
                        let known = defaults.contains_key(&***name) || name.starts_with(PAD_GUN_PREFIX);
                        !known || mod_pad_chords(value) != mod_pad_chords(default)
                    })
                    .map(|(name, value)| (name.clone(), value.clone()))
                    .collect()
            };
            of(&self.values) == of(bindings)
        })
    }

    /// The bindings in use made the set of controls `to`'s: each set of
    /// controls (Jedi Academy's, Classic's, a mod's own) has bindings of
    /// its own, with its own presets and Custom bindings, so that a preset
    /// applied to one never changes another. Those of the set in use are
    /// the plain settings (`pad_set_setting`); every other set's are kept
    /// aside under its name (`PAD_SET_KEPT`). A set used the first time
    /// starts on its own defaults (`begin_set`). The mods' bindings and the
    /// controller's own settings (its kind, its feel) are every set's.
    fn switch_pad_set(&mut self, to: &str) {
        let to = if to.is_empty() {
            crate::combat_modes::PAD_SET_JA
        } else {
            to
        };
        let from = self.pad_set().to_string();
        if from == to {
            return;
        }
        let (from_kept, to_kept) = (pad_set_kept(&from), pad_set_kept(to));
        let ever = format!("{to_kept}{PAD_SET_EVER}");
        let old_in_use = ui::screens::key_mapping::custom_number(&self.pad_preset_name())
            .is_some_and(|number| self.pad_custom_old(number));
        let had = self.values.contains_key(&ever);
        // The set in use kept aside, over what was kept of it before.
        self.values.retain(|name, _| !name.starts_with(&from_kept));
        let live: Vec<(String, String)> = (self.values.iter())
            .filter(|(name, _)| pad_set_setting(name))
            .map(|(name, value)| (format!("{from_kept}{name}"), value.clone()))
            .collect();
        self.values.extend(live);
        self.values
            .insert(format!("{from_kept}{PAD_SET_EVER}"), "true".into());
        // The set `to`'s own put in use, where it has been used before.
        if had {
            self.values.retain(|name, _| !pad_set_setting(name));
            let kept: Vec<(String, String)> = (self.values.iter())
                .filter_map(|(name, value)| {
                    let name = name.strip_prefix(&to_kept)?;
                    (name != PAD_SET_EVER).then(|| (name.to_string(), value.clone()))
                })
                .collect();
            self.values.retain(|name, _| !name.starts_with(&to_kept));
            self.values.extend(kept);
        }
        if to == crate::combat_modes::PAD_SET_JA {
            self.values.remove(PAD_LIVE);
        } else {
            self.values.insert(PAD_LIVE.into(), to.to_string());
        }
        if !had {
            self.begin_set(old_in_use);
        }
        // What Discard goes back to is each set's own: the mods' bindings
        // but the set's as they are now, which the other set's page may have
        // changed since.
        if let Some(left) = self.pad_snapshot.take() {
            self.pad_edits.snapshots.insert(from, left);
            let now = self.pad_bindings();
            self.pad_snapshot = Some(match self.pad_edits.snapshots.remove(to) {
                Some(mut kept) => {
                    let own = self.own_mod_prefix();
                    let shared = |name: &str| {
                        mod_pad_name(name).is_some_and(|name| {
                            !own.as_deref().is_some_and(|own| name.starts_with(own))
                        })
                    };
                    kept.retain(|name, _| !shared(name));
                    kept.extend(now.into_iter().filter(|(name, _)| shared(name)));
                    kept
                }
                None => now,
            });
        }
        self.pad_edits.saved = None;
        self.pad_edits.shown.clear();
        // Each set opens with all weapons' bindings: Classic's has no
        // "Guns" view.
        self.pad_edits.gun_view = false;
        self.save();
    }

    /// Every pad binding and the chord modifier put back to their
    /// defaults, and then `bindings` set, each by its setting
    /// (`pad_bindings`).
    fn set_pad_bindings(&mut self, bindings: impl IntoIterator<Item = (String, String)>) {
        self.values.remove(PAD_MODIFIER);
        self.values.remove(PAD_MODIFIER_UNBOUND);
        for (_, name, ..) in ACTIONS {
            self.values.remove(&format!("pad.{name}"));
            self.values.remove(&format!("{PAD_GUN_PREFIX}{name}"));
        }
        self.values.retain(|name, _| mod_pad_name(name).is_none());
        self.values.extend(bindings);
    }

    /// The saved preset `number` made to hold `bindings` alone. A preset
    /// holds the game's own actions, so a mod's binding among `bindings`
    /// is left out. A preset saved over keeps the name the player gave it. A name left
    /// in an empty slot (a file changed by hand) is dropped.
    fn set_pad_custom(&mut self, number: usize, bindings: &BTreeMap<String, String>) {
        let own = self.own_mod_prefix();
        let own_or_game = |name: &str| preset_holds(name, own.as_deref());
        let prefix = custom_key(number, "");
        let named = custom_key(number, PAD_CUSTOM_NAME);
        let kept = self
            .pad_custom_saved(number)
            .then(|| self.values.get(&named).cloned())
            .flatten();
        // A new one numbered after those saved, whichever slot it has.
        let kept = kept.or_else(|| {
            let name = self.numbered_name(None);
            (!self.pad_custom_saved(number) && name != ui::screens::key_mapping::slot_name(number))
                .then_some(name)
        });
        self.values.retain(|name, _| !name.starts_with(&prefix));
        for (name, value) in bindings {
            if own_or_game(name) {
                self.values.insert(custom_key(number, name), value.clone());
            }
        }
        if let Some(kept) = kept {
            self.values.insert(named, kept);
        }
    }

    /// The name a new preset gets beside those saved but `but` and Old Controls
    /// (`key_mapping::numbered_name`).
    fn numbered_name(&self, but: Option<usize>) -> String {
        let saved: Vec<String> = (1..=PAD_CUSTOM_MAX)
            .filter(|number| Some(*number) != but && self.pad_custom_saved(*number))
            .filter(|number| !self.pad_custom_old(*number))
            .map(|number| self.custom_title(number))
            .collect();
        ui::screens::key_mapping::numbered_name(saved.iter().map(String::as_str))
    }

    /// The name the saved preset `number` is shown by
    /// (`key_mapping::custom_title`).
    fn custom_title(&self, number: usize) -> String {
        (self.value(&custom_key(number, PAD_CUSTOM_NAME)))
            .map(ui::screens::key_mapping::preset_name)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| ui::screens::key_mapping::slot_name(number))
    }

    /// The controller menu's last save (`ui::vm::ViewModel::pad_saved`), and
    /// the preset whose page both tabs show (`ui::vm::ViewModel::pad_page`).
    pub fn pad_saved(&self) -> (Option<(u32, PadSaved, String)>, String) {
        (self.pad_edits.saved.clone(), self.pad_edits.shown.clone())
    }

    /// Whether the controller menu shows the "Guns" bindings
    /// (`ui::vm::ViewModel::gun_view`).
    pub fn gun_view(&self) -> bool {
        self.pad_edits.gun_view
    }

    /// The mods' controller bindings in use, by their settings.
    fn mod_pad_bindings(&self) -> BTreeMap<String, String> {
        self.values
            .iter()
            .filter(|(name, _)| mod_pad_name(name).is_some())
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

    /// The bindings in use with the preset `name` applied, by their settings: the
    /// game's own and the set of controls in use's.
    #[cfg(feature = "probes")]
    pub(crate) fn bound_with(&self, name: &str) -> BTreeMap<String, String> {
        let mut settings = self.clone();
        settings.path = None;
        settings.apply(PAD_PRESET, name);
        let mut bound = settings.pad_bindings();
        let live = settings.pad_set();
        // Another mode's stay as the player has them, whatever preset this is.
        let own = format!("{MODPAD_PREFIX}{live}.");
        bound.retain(|name, _| preset_holds(name, Some(&own)));
        for (key, default) in (settings.pad_sets.iter())
            .filter(|set| set.id == live)
            .flat_map(|set| &set.own)
        {
            let value = settings.value(key).unwrap_or(default);
            let none = ["", UNBOUND, GUN_SAME].contains(&value);
            let value = if none { UNBOUND } else { value };
            bound.insert(key.clone(), value.to_string());
        }
        bound
    }

    /// The saved preset `number` as a mod's preset for the mode of the set of
    /// controls in use (`record::ControlPreset`): what it binds otherwise than
    /// the set's Default, by the names of the controls. None where none is saved.
    pub(crate) fn preset_shared(&self, number: usize) -> Option<record::ControlPreset> {
        let saved = (self.pad_custom_saved(number)).then(|| self.pad_custom(number))?;
        let live = self.pad_set();
        let mut default = Settings::defaults_with(&self.set_defaults().into_iter().collect());
        default.pad_sets.clone_from(&self.pad_sets);
        default.values.insert(PAD_LIVE.into(), live.to_string());
        let mut was = default.pad_bindings();
        was.extend(
            (self.pad_sets.iter().filter(|set| set.id == live)).flat_map(|set| set.own.clone()),
        );
        was.extend(self.set_defaults());
        let own = format!("{MODPAD_PREFIX}{live}.");
        let mut shared = record::ControlPreset {
            mode: crate::combat_modes::control_mode_name(live).to_string(),
            name: self.custom_title(number),
            ..Default::default()
        };
        let modifier = (saved.get(PAD_MODIFIER))
            .filter(|button| modifier_named(button) != Some(crate::pad::DEFAULT_MODIFIER));
        // No button, and with a gun none of its own.
        let none = |value: &str| ["", UNBOUND, GUN_SAME].contains(&value);
        for (key, value) in &saved {
            if key == PAD_MODIFIER || key == PAD_MODIFIER_UNBOUND {
                continue;
            }
            let (gun, name) = match key.strip_prefix(PAD_GUN_PREFIX) {
                Some(name) => (true, name),
                None => (false, key.strip_prefix("pad.").unwrap_or(key)),
            };
            // The mode's own input with the name of one of the game's controls
            // says whose it is.
            let name = match name.strip_prefix(&own) {
                Some(id) if games_control(id) => format!("{OWN_INPUT}{id}"),
                Some(id) => id.to_string(),
                None => name.to_string(),
            };
            let before = was.get(key).map_or("", String::as_str);
            // With the chord modifier moved, all it binds: a default's chord is
            // read otherwise then.
            let same = before == value || (none(before) && none(value));
            if same && (modifier.is_none() || none(value)) {
                continue;
            }
            let bound = if none(value) { UNBOUND } else { value };
            let table = if gun {
                &mut shared.gamepad_guns
            } else {
                &mut shared.gamepad
            };
            table.push((name, bound.to_string()));
        }
        if let Some(button) = modifier {
            (shared.gamepad).push((record::CONTROL_MODIFIER.into(), button.to_string()));
        }
        Some(shared)
    }

    /// Notes a save on the controller menu for its tabs' note (`ViewModel::pad_saved`).
    pub(crate) fn note_saved(&mut self, how: PadSaved, preset: &str) {
        let count = self
            .pad_edits
            .saved
            .as_ref()
            .map_or(0, |(count, _, _)| *count);
        self.pad_edits.saved = Some((count + 1, how, preset.to_string()));
    }

    /// Whether Custom bindings are kept aside (`keep_yours`): bindings
    /// that matched no preset when another was applied.
    pub fn yours_kept(&self) -> bool {
        self.values.contains_key(&yours_key(PAD_MODIFIER))
    }

    /// The preset the Custom bindings kept aside come from.
    fn yours_base(&self) -> Option<String> {
        self.yours_kept().then(|| {
            self.base_read(PAD_YOURS_BASE)
                .filter(|base| !base.is_empty())
                .unwrap_or_else(|| PAD_PRESETS[0].0.to_string())
        })
    }

    /// The Custom bindings kept aside, by their settings.
    fn yours_bindings(&self) -> BTreeMap<String, String> {
        let own = self.own_mod_prefix();
        (self.values.iter())
            .filter_map(|(name, value)| Some((name.strip_prefix(PAD_YOURS_PREFIX)?, value)))
            .filter(|(name, _)| {
                pad_binding(name) || (own.as_deref()).is_some_and(|own| name.starts_with(own))
            })
            .map(|(name, value)| (name.to_string(), value.clone()))
            .collect()
    }

    /// The bindings in use kept aside as Custom bindings, with the preset
    /// they come from. Any kept before are saved as a preset of their own in
    /// the first empty slot: the preset in use deleted, or its mod taken out,
    /// makes its buttons Custom bindings beside them. A mod's binding is not
    /// kept: it belongs to no preset.
    fn keep_yours(&mut self) {
        if self.yours_kept()
            && let Some(free) = (1..=PAD_CUSTOM_MAX).find(|number| !self.pad_custom_saved(*number))
        {
            let kept = self.yours_bindings();
            self.set_pad_custom(free, &kept);
        }
        let base =
            (self.base_unread(PAD_BASE)).unwrap_or_else(|| self.base_kept(&self.pad_base_name()));
        let bindings = self.pad_bindings();
        let own = self.own_mod_prefix();
        self.drop_yours();
        for (name, value) in bindings {
            if preset_holds(&name, own.as_deref()) {
                self.values.insert(yours_key(&name), value);
            }
        }
        self.values.insert(PAD_YOURS_BASE.into(), base);
    }

    /// The Custom bindings kept aside let go.
    fn drop_yours(&mut self) {
        self.values
            .retain(|name, _| !name.starts_with(PAD_YOURS_PREFIX) && name != PAD_YOURS_BASE);
    }

    /// The Custom bindings kept aside, as the controller tab's rows, with
    /// the preset they come from (`ui::vm::ViewModel::pad_yours`).
    pub fn pad_yours(&self) -> Option<(String, Vec<KeyRow>)> {
        let base = self.yours_base()?;
        let mut settings = Settings::defaults();
        settings.values.extend(self.yours_bindings());
        Some((base, self.rows_of(settings)))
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
                    self.rows_of(self.with_custom(number))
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
            // The "Guns" override, where it has one; `same` where a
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
            if mod_pad_name(name).is_some() {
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
        self.as_set(self.pads_named())
    }

    /// `pads` as the set of controls in use has them: without the "Guns" bindings
    /// where it says that it has none (`ui::vm::PadSet::guns`).
    fn as_set(&self, pads: crate::pad::PadMap) -> crate::pad::PadMap {
        let live = self.pad_set();
        if (self.pad_sets.iter()).any(|set| set.id == live && set.guns == Some(false)) {
            pads.without_guns()
        } else {
            pads
        }
    }

    /// `pads_kept` as the file names them, whatever the set of controls.
    fn pads_named(&self) -> crate::pad::PadMap {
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
        let named = second_set_kept(named);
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
    /// run (`--saber-rules`), else those of the profile's combat mode
    /// (`ProfileMode::rules`), else the setting's: Advanced when unset or not
    /// a name.
    pub fn saber_rules(&self) -> SaberRules {
        let profile = self.profile_mode.as_ref().and_then(ProfileMode::rules);
        self.held_rules.or(profile).unwrap_or_else(|| {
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

    /// The settings as the screens show them: the combat mode of the profile
    /// in the setting's place, and what is held for the run in the place of
    /// both. While the run holds saber rules,
    /// `SABER_RULES_HELD` is `true`, so the Switch Combat Mode key knows not
    /// to save a combat mode that the held rules chose.
    pub fn values_shown(&self) -> BTreeMap<String, String> {
        let mut shown = self.values.clone();
        shown.remove(UNDO_ON_START);
        if let Some(profile) = &self.profile_mode {
            shown.insert(
                ui::screens::combat_options::COMBAT_MODE_KEY.into(),
                profile.mode.clone(),
            );
            if let Some(rules) = profile.rules() {
                shown.insert(SABER_RULES.into(), rules.name().into());
            }
        }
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

    /// How loud a room's echo is. At medium it is as loud as its kind of room
    /// says (`audio::room::KINDS`).
    pub fn room_echo(&self) -> RoomEcho {
        let named = self.values.get(ui::screens::options::ROOM_ECHO);
        RoomEcho(match named.map_or("", String::as_str) {
            "off" => 0.0,
            "medium" => 1.0,
            "high" => 1.6,
            _ => 0.5,
        })
    }

    /// Whether sounds are placed for headphones.
    pub fn headphones(&self) -> Headphones {
        let named = self.values.get(ui::screens::options::HEADPHONES);
        match named.map_or("", String::as_str) {
            "on" => Headphones::On,
            "auto" => Headphones::Automatic,
            _ => Headphones::Off,
        }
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
        let rows = ACTIONS
            .iter()
            .filter(|(action, ..)| !KEY_UNSHOWN.contains(action))
            .map(|(action, name, label, _, movement)| KeyRow {
                action: name.to_string(),
                label: label.to_string(),
                key: map.binding(*action).map_or_else(String::new, Binding::name),
                movement: *movement,
                shares: shares(*action),
                gun: None,
                gun_key: None,
                more: Vec::new(),
                also: false,
                renamed: false,
            })
            .collect();
        self.renamed(rows)
    }

    /// The keys the player put the movement on, in the set of controls in use:
    /// those that are not its defaults.
    fn walks_on(&self) -> Vec<Binding> {
        let (keys, set) = (self.keys(), self.set_keys());
        (ACTIONS.iter())
            .filter(|(action, ..)| STICK.contains(action))
            .filter_map(|(action, name, _, default, _)| {
                let own = set.iter().find(|(key, _)| *key == format!("key.{name}"));
                let default = match own {
                    Some((_, key)) => Binding::named(key),
                    None => default.map(Binding::from),
                };
                keys.binding(*action).filter(|key| Some(*key) != default)
            })
            .collect()
    }

    /// The resolved bindings for each mod input in `inputs`, applying saved
    /// `modkey.<mod>.<input>` overrides over each mod's `default_key`. An input
    /// of the combat mode in use has no key where its default is one the player
    /// walks with (`walks_on`): Classic's target menu is on the arrow keys.
    pub fn mod_keys(&self, inputs: &session::mod_hooks::ModInputs) -> ModKeyMap {
        let walks = self.walks_on();
        let own = |entry: &session::mod_hooks::ResolvedModInput| {
            (self.live_set()).is_some_and(|set| set.binds && set.mods.contains(&entry.mod_id))
        };
        ModKeyMap {
            entries: inputs
                .entries
                .iter()
                .map(|entry| {
                    let default = (entry.default_key.as_deref())
                        .and_then(mod_key_binding)
                        .filter(|key| !(own(entry) && walks.contains(key)));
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

    /// With Old Controls in use, and with them the chord modifier the player had
    /// before the update, the buttons they had given the mods that every mode
    /// shares are where they were: the file named each as it was pressed, and
    /// they are kept now as with the modifier on its default button
    /// (`mod_shared`). One bound anew since stays as it is.
    fn mods_as_they_were(&mut self) {
        let had: Vec<(String, String)> = (self.values.iter())
            .filter_map(|(name, value)| Some((name.strip_prefix(PAD_SET_OLD)?, value)))
            .filter(|(name, _)| name.starts_with(MODPAD_PREFIX) && self.mod_shared(name))
            .filter(|(name, value)| self.values.get(*name) == Some(*value))
            .filter_map(|(name, value)| Some((name.to_string(), self.swapped_named(value)?)))
            .collect();
        self.values.extend(had);
    }

    /// Whether the mod's controller setting `key` is no combat mode's own
    /// (`ui::vm::PadSet::own`), so that every mode has it.
    fn mod_shared(&self, key: &str) -> bool {
        let key = mod_pad_name(key).unwrap_or(key);
        !(self.pad_sets.iter())
            .filter(|set| set.binds)
            .any(|set| set.own.iter().any(|(own, _)| own == key))
    }

    /// `with_modifier_swapped` of every button `value` names; none where it names
    /// none.
    fn swapped_named(&self, value: &str) -> Option<String> {
        let chords: Vec<_> = (mod_pad_chords(value)?.into_iter())
            .map(|chord| self.with_modifier_swapped(chord))
            .collect();
        Some(chords_name(&chords))
    }

    /// `chord` with the chord modifier's button and its default one in each
    /// other's place, as a change of the modifier moves the game's own
    /// (`migrate_pad_modifier`). Twice, it is as it was.
    fn with_modifier_swapped(&self, chord: crate::pad::Chord) -> crate::pad::Chord {
        let (now, usual) = (self.modifier_button(), crate::pad::DEFAULT_MODIFIER);
        let swap = |button| match button {
            button if button == now => usual,
            button if button == usual => now,
            button => button,
        };
        crate::pad::Chord {
            modifier: chord.modifier.map(swap),
            button: swap(chord.button),
            held: chord.held,
        }
    }

    /// The resolved gamepad chord bindings for each mod input in `inputs`,
    /// applying saved `modpad.<mod>.<input>` overrides over each mod's
    /// `default_gamepad`.
    pub fn mod_pads(&self, inputs: &session::mod_hooks::ModInputs) -> ModPadMap {
        let mut map = ModPadMap::default();
        let alike = (self.live_set()).is_some_and(|set| set.guns == Some(false));
        for (idx, entry) in inputs.entries.iter().enumerate() {
            let named = |raw: &Option<String>| {
                (raw.as_deref().and_then(mod_pad_chords)).unwrap_or_else(Vec::new)
            };
            let key = mod_pad_setting_key(entry);
            let default = named(&entry.default_gamepad);
            // One this game has no use for (KOTOR 2's weapon sets in the first),
            // which its set leaves out, has none, whatever the other game's play
            // gave it.
            let unused = default.is_empty()
                && entry.default_key.is_none()
                && (self.pad_sets.iter())
                    .any(|set| set.mods.contains(&entry.mod_id) && set.off.contains(&key));
            // A combat mode's own moved with the chord modifier as it was set
            // (`migrate_pad_modifier`); any other mod's, which every mode shares,
            // follows the modifier of the one in use.
            let shared = self.mod_shared(&key);
            let bound = |name: &str, default: Vec<crate::pad::Chord>| -> Vec<crate::pad::Chord> {
                let chords = match self.values.get(name).map(String::as_str) {
                    Some(UNBOUND | GUN_SAME | "") => Vec::new(),
                    Some(raw) => mod_pad_chords(raw).unwrap_or(default),
                    None => default,
                };
                (chords.into_iter())
                    .map(|chord| match shared {
                        true => self.with_modifier_swapped(chord),
                        false => chord,
                    })
                    .collect()
            };
            let mut chords = match unused {
                true => Vec::new(),
                false => bound(&key, default),
            }
            .into_iter();
            map.entries.push((entry.clone(), chords.next()));
            let more: Vec<_> = chords.collect();
            if !more.is_empty() {
                map.more.insert(idx, more);
            }
            if !alike && !unused {
                let guns = bound(
                    &format!("{PAD_GUN_PREFIX}{key}"),
                    named(&entry.default_gamepad_guns),
                );
                if !guns.is_empty() {
                    map.guns.insert(idx, guns);
                }
            }
        }
        map
    }

    /// As [`Self::pad_rows`], appending each mod's gamepad bindings under a
    /// section heading carrying the mod's display name.
    pub fn pad_rows_with_mods(&self, inputs: &session::mod_hooks::ModInputs) -> Vec<KeyRow> {
        let mut rows = self.pad_rows();
        let mod_pads = self.mod_pads(inputs);
        // The mods' that act in the set in use, with a gun their "Guns" buttons
        // taking those of any other action.
        let active = |idx: usize| {
            let own = |set: &ui::vm::PadSet| {
                (mod_pads.entries.get(idx))
                    .is_some_and(|(entry, _)| set.mods.contains(&entry.mod_id))
            };
            self.live_set().is_some_and(own) || !self.pad_sets.iter().any(own)
        };
        let claimed: Vec<crate::pad::Chord> = (mod_pads.guns.iter())
            .filter(|(idx, _)| active(**idx))
            .flat_map(|(_, guns)| guns.iter().map(|chord| chord.clicked()))
            .collect();
        for row in rows.iter_mut().filter(|_| !claimed.is_empty()) {
            let now = match &row.gun_key {
                Some(gun) => gun.clone(),
                None => {
                    ui::screens::key_mapping::keys_value(&ui::screens::key_mapping::row_keys(row))
                }
            };
            let kept: Vec<&str> = (now.split(GUN_SEPARATOR))
                .filter(|name| {
                    crate::pad::Chord::named(name)
                        .is_none_or(|chord| !claimed.contains(&chord.clicked()))
                })
                .collect();
            let kept = kept.join(&GUN_SEPARATOR.to_string());
            if kept != now && row.action != ui::screens::key_mapping::PAD_MODIFIER {
                row.gun_key = Some(kept);
            }
        }
        let mut last_mod: Option<&str> = None;
        for (idx, (entry, chord)) in mod_pads.entries.iter().enumerate() {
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
                more: (mod_pads.more.get(&idx).into_iter().flatten())
                    .map(|chord| chord.name())
                    .collect(),
                gun: mod_pads.guns.get(&idx).map(|guns| chords_name(guns)),
                gun_key: Some(mod_pads.acting(idx, |_| true, active))
                    .filter(|gun| *gun != mod_pads.chords(idx))
                    .map(|gun| chords_name(&gun)),
                movement: false,
                shares: ASKED_FIRST.map(String::from).to_vec(),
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
        // An action the set in use leaves out takes no button with a gun.
        let live = self.pad_set();
        let off: Vec<&String> = (self.pad_sets.iter().filter(|set| set.id == live))
            .flat_map(|set| &set.off)
            .collect();
        let played = map.only(|action| {
            !(ACTIONS.iter())
                .any(|(own, name, ..)| *own == action && off.iter().any(|off| *off == name))
        });
        let gunned = played.gunned();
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
        let rows = std::iter::once(KeyRow {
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
            renamed: false,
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
                        .filter(|gun| *gun != gun_chords_name(&map.chords(*action), named))
                        .filter(|_| !off.iter().any(|off| *off == name)),
                    also: false,
                    renamed: false,
                }),
        )
        .collect();
        self.renamed(rows)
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
/// controller options' "Toggle crouch" says, and Free look's second key
/// (`FreeLook`), which the keys keep, as a key binds one action alone: on
/// the controller Free look (`Orbit`) takes up to three buttons itself,
/// and an older file's binding of it is one more of them (`pad_unshown`).
/// A join request's answers have rows of their own (`pad::ANSWERS`).
const PAD_UNSHOWN: [Action; 2] = [Action::CrouchToggle, Action::FreeLook];

/// The actions the keyboard binds none of: the power wheel's own
/// (`pad::WHEEL_ONLY`), as the mouse wheel steps the wheel on the keyboard,
/// and its own interaction swaps work there; the action bar's second
/// set (`Action::SecondSet`), as each of its slots has a key of its own;
/// and the item steps (`pad::PICKING`), as the mouse wheel steps there.
const KEY_UNSHOWN: [Action; 9] = [
    crate::pad::WHEEL_ONLY[0],
    crate::pad::WHEEL_ONLY[1],
    crate::pad::WHEEL_ONLY[2],
    crate::pad::WHEEL_ONLY[3],
    crate::pad::WHEEL_ONLY[4],
    crate::pad::WHEEL_ONLY[5],
    Action::SecondSet,
    Action::PreviousItem,
    Action::NextItem,
];

/// The actions `set` stops in play (`ui::vm::PadSet::stops`).
fn stopped(set: &ui::vm::PadSet) -> Vec<Action> {
    (ACTIONS.iter())
        .filter(|(_, name, ..)| set.stops.iter().any(|stop| stop == name))
        .map(|(action, ..)| *action)
        .collect()
}

/// The actions the left stick does, which no pad chord binds.
pub(crate) const STICK: [Action; 5] = [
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
/// power wheel is open (`pad::WHEEL_ONLY`), or only while an item slot is
/// held (`pad::PICKING`), for one that does not, and every one that does
/// not for one that does: their moments never meet. Two of the power
/// wheel's actions may not share, nor the two item steps.
fn shares(action: Action) -> Vec<String> {
    let wheel_only = |action: Action| crate::pad::situation(action);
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
/// never moves it. A join request's answers (Accept and End) and a ready
/// check's Ready share with every play action too, a mode's own as well
/// (`ASKED_FIRST`), as what asks wins on their chords and they do nothing
/// otherwise (`pad::sample`); the answers not with each other nor with Leave. Mouse and Keyboard keeps `shares`, as on main.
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
    } else if APART.contains(&action) || action == Action::Ready {
        (ACTIONS.iter().map(|(other, ..)| *other))
            .filter(|other| *other != Action::LeaveTalk && *other != action)
            .filter(|other| !(APART.contains(&action) && APART.contains(other)))
            .collect()
    } else {
        [Action::LeaveTalk, Action::Ready]
            .into_iter()
            .chain(APART)
            .collect()
    };
    for other in more.into_iter().filter_map(name) {
        if !sharing.contains(&other) {
            sharing.push(other);
        }
    }
    sharing
}

/// The settings' names of the actions that have their button first while they
/// are asked for (`pad::PadMap::waits_on`), which a mode's own may share.
const ASKED_FIRST: [&str; 3] = ["ready", "accept_call", "end_call"];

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
const PAD_PAGE: &str = ui::screens::key_mapping::PAD_PAGE;
use ui::vm::PadSaved;
const PAD_PRESET_RENAME: &str = ui::screens::key_mapping::PAD_PRESET_RENAME;
const PAD_SNAPSHOT: &str = ui::screens::question::PAD_SNAPSHOT;
use ui::screens::key_mapping::PAD_CUSTOM_MAX;
use ui::screens::pad_menu::ORIGINAL_NAME;
/// The setting that keeps the controller preset the bindings come from
/// (`Settings::pad_base_name`), so that bindings changed from it show as
/// that preset's modified page after a restart. It is written only when
/// it changes.
pub(crate) const PAD_BASE: &str = "pad_base";
/// The set of controls whose bindings are in use (`Settings::pad_set`),
/// kept in the file where it is not Jedi Academy's. A setting of it puts
/// another set's in use (`Settings::switch_pad_set`), which the game sends
/// as the set in force or the menu's view changes (`follow_pad_set`).
pub(crate) const PAD_LIVE: &str = ui::screens::key_mapping::PAD_SET_LIVE;
/// The start of the settings that keep a set of controls' bindings aside
/// while another set's are in use: `padset:<set>:<setting>`.
/// `relayout` and the other steps of a load move only the plain settings: a
/// new layout's step has to move these as well.
const PAD_SET_KEPT: &str = "padset:";
/// The setting, among a set's kept aside, that says the set was used.
const PAD_SET_EVER: &str = "@used";
/// Where the bindings an update kept as Old Controls (`save_original`) wait
/// for the sets of controls first used later, each of which gets them as a
/// preset of its own (`Settings::begin_set`), the mods' as they were then
/// among them.
const PAD_SET_OLD: &str = "padset:@old:";
/// The setting beside them that says the player kept the old controls
/// (`pad_menu::KEEP_OLD`), so that such a set begins with them in use.
const PAD_SET_OLD_KEPT: &str = "padset:@old:@kept";
/// What the settings of a saved custom preset start with, before its
/// number: `padpreset.2.pad.jump` is Jump's chord in the second.
const PAD_CUSTOM_PREFIX: &str = "padpreset.";

/// What the settings of the Custom bindings kept aside start with
/// (`Settings::keep_yours`): `padyours.pad.jump` is Jump's chord there. The
/// preset they come from is under `PAD_YOURS_BASE`.
const PAD_YOURS_PREFIX: &str = "padyours.";
const PAD_YOURS_BASE: &str = "padyours_base";
use ui::screens::key_mapping::{PAD_YOURS, PAD_YOURS_DROP, PAD_YOURS_SAVE};

/// The setting that keeps the Custom bindings' binding `name`.
fn yours_key(name: &str) -> String {
    format!("{PAD_YOURS_PREFIX}{name}")
}

/// The setting that keeps the binding `name` (`pad.jump`, `pad.modifier`)
/// of the saved preset `number`.
fn custom_key(number: usize, name: &str) -> String {
    format!("{PAD_CUSTOM_PREFIX}{number}.{name}")
}

/// Whether a preset holds the setting `name`: the game's own bindings, and
/// the controls the set in use has of its own
/// (`Settings::own_mod_prefix`), but no other mod's.
fn preset_holds(name: &str, own: Option<&str>) -> bool {
    mod_pad_name(name).is_none_or(|name| own.is_some_and(|own| name.starts_with(own)))
}

/// The bindings the saved preset `number` holds among `values`, by their
/// settings (`Settings::pad_custom`).
fn custom_bindings(values: &BTreeMap<String, String>, number: usize) -> BTreeMap<String, String> {
    let prefix = custom_key(number, "");
    let own = (values.get(PAD_LIVE)).map(|set| format!("{MODPAD_PREFIX}{set}."));
    values
        .iter()
        .filter_map(|(name, value)| Some((name.strip_prefix(&prefix)?.to_string(), value.clone())))
        .filter(|(name, _)| {
            name == PAD_MODIFIER
                || name == PAD_MODIFIER_UNBOUND
                || pad_action(name).is_some()
                || pad_gun_action(name).is_some()
                || (own.as_deref().zip(mod_pad_name(name)))
                    .is_some_and(|(own, name)| name.starts_with(own))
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
    preset_rows_in(&[], |settings| settings.pad_rows())
}

/// `pad_preset_rows` in a set of controls that binds `own` by default besides
/// (`Settings::set_defaults`).
fn preset_rows_in(
    own: &[(String, String)],
    rows: impl Fn(Settings) -> Vec<KeyRow>,
) -> Vec<(String, Vec<KeyRow>)> {
    PAD_PRESETS
        .iter()
        .map(|(name, bindings)| {
            let mut settings = Settings::defaults();
            settings.values.extend(own.iter().cloned());
            for (action, chord) in *bindings {
                settings.values.insert(preset_key(action), (*chord).into());
            }
            (name.to_string(), rows(settings))
        })
        .collect()
}

/// The setting a built-in preset's entry (`PAD_PRESETS`) sets: an action's
/// `pad.<action>`, or a "Guns" binding's own (`pad_gun.<action>`).
fn preset_key(name: &str) -> String {
    // A mod's own (`modpad.`) and its "Guns" one, and the game's "Guns" ones.
    if name.starts_with(PAD_GUN_PREFIX) || name.starts_with(MODPAD_PREFIX) {
        name.to_string()
    } else {
        format!("pad.{name}")
    }
}

/// The controller's map a built-in preset's entries (`PAD_PRESETS`) make
/// from the defaults and what the set of controls in use binds besides
/// (`own`, `Settings::set_binds`), its "Guns" bindings with it.
fn preset_map(own: &[(String, String)], bindings: &[(&str, &str)]) -> crate::pad::PadMap {
    // Read as the file's are (`Settings::pads_named`), so that a mode's default
    // on several buttons, or one that replaces a default's several, is the same.
    let binds = (own.iter())
        .map(|(name, chord)| (&**name, &**chord))
        .chain(bindings.iter().copied())
        .map(|(name, chord)| (preset_key(name), chord.to_string()))
        .collect();
    Settings::defaults_with(&binds).pads()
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

/// The action a "Guns" override's setting (`pad_gun.<name>`,
/// `PAD_GUN_PREFIX`) names, if it names one the controller binds.
fn pad_gun_action(setting: &str) -> Option<Action> {
    let name = setting.strip_prefix(PAD_GUN_PREFIX)?;
    (ACTIONS.iter())
        .find(|(action, named, ..)| *named == name && !PAD_UNSHOWN.contains(action))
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
/// and Free look's old second key, which becomes one more of Free look's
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
    // default (LB with the D-pad's left before the overhaul), not
    // today's.
    let layout: u32 = (read.get(KEY_LAYOUT.0))
        .and_then(|saved| saved.parse().ok())
        .unwrap_or(1);
    let then_orbit = || {
        let chords = match layout {
            16.. => crate::pad::PadMap::defaults().chords(Action::Orbit),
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
    // A player who crouched with Crouch (toggle) alone keeps its buttons, on the
    // one Crouch, which "Toggle crouch" then makes toggle.
    if read.get("pad.crouch").is_some_and(|hold| hold == UNBOUND)
        && let Some(toggle) =
            (read.get("pad.crouch_toggle")).filter(|toggle| pad_chords_named(toggle).is_some())
    {
        let toggle = toggle.clone();
        read.insert("pad.crouch".into(), toggle);
        let on = ui::screens::options::CROUCH_TOGGLE;
        read.insert(on.into(), "true".into());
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
///
/// A file of the layout before the overhaul (main's, 15) then keeps the
/// controller bindings it had as a saved preset and takes today's
/// defaults (`save_original`). A file with no layout and no binding is no
/// player's old one: the launcher wrote it before the game was played.
fn relayout(read: &mut BTreeMap<String, String>) -> bool {
    let played = read.contains_key(KEY_LAYOUT.0)
        || (read.keys()).any(|name| {
            ["key.", "pad.", MODKEY_PREFIX, MODPAD_PREFIX]
                .iter()
                .any(|kind| name.starts_with(kind))
        });
    let (changed, before_16) = relayout_steps(read);
    if let Some(had) = before_16.filter(|_| played) {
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
    // The test builds of the overhaul wrote layouts 16 to 20, which no
    // release did: their controller bindings in use take today's defaults
    // once (layout 21 moved the D-pad's feat, style, weapon and Form
    // actions). Their saved custom presets stay.
    if (16..21).contains(&saved) {
        read.retain(|name, _| !pad_binding(name));
        read.remove(PAD_BASE);
        read.insert(key.into(), layout.into());
        return (true, None);
    }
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
            || ADDED_18.contains(&name)
    };
    place_defaults(read, placed, &["key.", "pad."]);
    // A file of the layout before the overhaul (main's, 15) keeps the
    // controller bindings it had then, defaults and the player's own, as a
    // saved preset, and takes today's defaults (`save_original`). The
    // actions the older steps added are in them where they were free.
    let held =
        (1..=PAD_CUSTOM_MAX).any(|number| read.contains_key(&custom_key(number, PAD_MODIFIER)));
    let before_16 = (!held).then(|| pad_binding_entries(read));
    read.insert(key.into(), layout.into());
    (true, before_16)
}

/// The controller's default bindings on `main` before the overhaul (layout
/// 15), by setting, as `main`'s `pad::PAD` and `pad::SHARED` list them.
/// Every other action `main` had was on no button; the actions added since
/// (`ADDED_SINCE_15`) take today's defaults (`layout_15`). The chord
/// modifier was LB.
const MAIN_PAD: [(&str, &str); 34] = [
    ("attack", "RightTrigger2"),
    ("alt_attack", "LeftTrigger2"),
    ("aim", "LeftTrigger2"),
    ("duel_alt_attack", "LB+RightTrigger2"),
    ("kick", "LB+DPadRight"),
    ("jump", "South"),
    ("crouch", "East"),
    ("leave_talk", "East"),
    ("use", "West"),
    ("previous_interaction", "DPadLeft"),
    ("next_interaction", "DPadRight"),
    ("leader", "North"),
    ("stealth", "LeftThumb"),
    ("lock_on", "RightThumb"),
    ("wheel", "RightTrigger"),
    ("block", "LeftTrigger"),
    ("inventory", "Select"),
    ("next_feat", "DPadUp"),
    ("holster", "DPadDown"),
    ("bar_1", "LB+South"),
    ("bar_2", "LB+East"),
    ("bar_3", "LB+West"),
    ("bar_4", "LB+North"),
    ("switch_weapons", "LB+DPadUp"),
    ("security", "LB+DPadDown"),
    ("solo", "LB+LeftTrigger2"),
    ("next_form", "LB+LeftThumb"),
    ("follow", "LB+RightThumb"),
    ("orbit", "LB+DPadLeft"),
    ("saber_style", "LB+DPadLeft"),
    ("quick_save", "LB+Start"),
    ("ready", "LB+Select"),
    ("accept_call", "LB+Select"),
    ("end_call", "LB+RightThumb"),
];

/// The settings' names of the controller actions `main` (layout 15) did
/// not have, which take today's defaults in its bindings (`layout_15`).
const ADDED_SINCE_15: [&str; 10] = [
    "previous_power",
    "next_power",
    "wheel_previous_interaction",
    "wheel_next_interaction",
    "wheel_next_character",
    "wheel_cancel",
    "follow_previous",
    "second_set",
    // `main` stepped the items by the D-pad's left and right too, which
    // were no binding then.
    "previous_item",
    "next_item",
];

/// The settings that put the controller's defaults back as layout 15 had
/// them, `main`'s before the overhaul: `MAIN_PAD`, every other action of
/// `main` that today's defaults bind on no button, and the chord modifier
/// on LB. The actions added since (`ADDED_SINCE_15`) keep today's
/// defaults.
fn layout_15() -> impl Iterator<Item = (String, String)> {
    let today = crate::pad::PadMap::defaults();
    let unbound = ACTIONS
        .iter()
        .filter(|(action, name, ..)| {
            !ADDED_SINCE_15.contains(name)
                && MAIN_PAD.iter().all(|(main, _)| main != name)
                && today.chord(*action).is_some()
        })
        .map(|(_, name, ..)| (format!("pad.{name}"), UNBOUND.to_string()))
        .collect::<Vec<_>>();
    MAIN_PAD
        .iter()
        .map(|(name, chord)| (format!("pad.{name}"), (*chord).to_string()))
        .chain(unbound)
        .chain(std::iter::once((
            PAD_MODIFIER.to_string(),
            "LeftTrigger".to_string(),
        )))
}

/// The settings that apply, save, delete or rename a controller preset, or let
/// the Custom bindings kept aside go: with a binding, all that can change the
/// preset the bindings in use come from (`Settings::apply`).
const PRESET_CHANGES: [&str; 6] = [
    PAD_PRESET,
    PAD_PRESET_SAVE,
    PAD_PRESET_DELETE,
    PAD_PRESET_RENAME,
    PAD_YOURS_DROP,
    PAD_YOURS_SAVE,
];

/// Whether `setting` is one of the controller's bindings: an action's, its
/// "Guns" one or the chord modifier, not a controller setting such as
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
/// no "Guns" bindings of their own, as then. The bindings in use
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
    let changed = !had.is_empty();
    preset.values.extend(had);
    follow_old_modifier(&mut preset);
    let prefix = custom_key(number, "");
    read.retain(|name, _| !name.starts_with(&prefix));
    // The other sets of controls' too (`PAD_SET_OLD`).
    let mods: Vec<(String, String)> = (read.iter())
        .filter(|(name, _)| name.starts_with(MODPAD_PREFIX))
        .map(|(name, value)| (format!("{PAD_SET_OLD}{name}"), value.clone()))
        .collect();
    read.extend(mods);
    for (name, value) in preset.pad_bindings() {
        let value = if name.starts_with(PAD_GUN_PREFIX) {
            GUN_SAME.to_string()
        } else {
            value
        };
        read.insert(format!("{PAD_SET_OLD}{name}"), value.clone());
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
    // A player who changed no controller binding is told only once a
    // controller plays (`pad_menu::ORIGINAL_ON_PAD`): one who plays with
    // keys alone is never told.
    let notice = if changed {
        "1"
    } else {
        ui::screens::pad_menu::ORIGINAL_ON_PAD
    };
    read.insert(PAD_ORIGINAL_NOTICE.into(), notice.into());
}

/// The actions added since layout 15 moved to the chord modifier that the player
/// of `preset`, an older file's bindings, had (`with_modifier_swapped`): their
/// defaults name the left bumper. Otherwise Second set, on LB with RB, takes RB
/// from the power wheel while LB, a button like any other there, is held. Second
/// set is unbound where an older binding is on its button already.
fn follow_old_modifier(preset: &mut Settings) {
    let pads = preset.pads();
    for (action, name, ..) in ACTIONS {
        if !ADDED_SINCE_15.contains(&name) {
            continue;
        }
        let chords = pads.chords(action);
        let moved: Vec<crate::pad::Chord> = (chords.iter())
            .map(|chord| preset.with_modifier_swapped(*chord))
            .collect();
        if moved == chords {
            continue;
        }
        let taken = action == Action::SecondSet
            && ACTIONS.iter().any(|(other, ..)| {
                *other != action
                    && (pads.chords(*other).iter())
                        .any(|chord| moved.iter().any(|own| own.clicked() == chord.clicked()))
            });
        let value = if taken {
            UNBOUND.to_string()
        } else {
            gun_chords_name(&moved, crate::pad::Chord::name)
        };
        preset.values.insert(format!("pad.{name}"), value);
    }
}

/// The controller's defaults as layout 15 had them (`layout_15`), which the
/// steps of the older layouts place: a file comes to `main`'s layout
/// first, and then keeps those bindings as Old Controls (`save_original`).
fn pads_then() -> crate::pad::PadMap {
    let mut settings = Settings::defaults();
    settings.values.extend(layout_15());
    settings.pads()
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
        app.insert_resource(settings.played_keys())
            .insert_resource(mod_keys)
            .insert_resource(mod_pads)
            .insert_resource(settings.mouse())
            .insert_resource(settings.played_pads())
            .insert_resource(settings.pad())
            .insert_resource(settings.input_devices())
            .insert_resource(settings.aim_assist())
            .insert_resource(settings.volumes())
            .insert_resource(settings.room_echo())
            .insert_resource(settings.headphones())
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
                    // The mods' controls are read with the sets, which say whose
                    // each is.
                    (
                        note_pad_sets,
                        sync_mod_inputs,
                        follow_minigame,
                        follow_pad_set,
                    )
                        .chain()
                        .after(crate::ui_view::Stepped)
                        .before(Applied),
                    crate::control_share::share
                        .run_if(crate::control_share::asked)
                        .after(crate::ui_view::Stepped)
                        .before(Applied),
                    apply.after(crate::ui_view::Stepped).in_set(Applied),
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
    /// `ui`'s copy of the settings brought up to date after a change that
    /// binds nothing (`shown_values`): the camera's range or the window's mode.
    /// The lists of bindings, with the mods' controls in them, stay.
    pub(crate) fn shown(&self, ui: &mut Ui) {
        self.shown_values(ui);
    }

    pub(crate) fn shown_with_mods(&self, ui: &mut Ui, mod_inputs: &session::mod_hooks::ModInputs) {
        self.shown_values(ui);
        ui.vm.keys = self.rows_with_mods(mod_inputs);
        (ui.vm.key_defaults, ui.vm.mouse_defaults) = self.keys_defaults();
        ui.vm.pad_keys = self.pad_rows_with_mods(mod_inputs);
        ui.vm.pad_matched = self.pad_preset_names();
        ui.vm.pad_preset = ui
            .vm
            .pad_matched
            .first()
            .cloned()
            .unwrap_or_else(String::new);
        ui.vm.pad_base = self.pad_base_name();
        self.show_presets(&mut ui.vm, mod_inputs);
        ui.vm.pad_custom_names = self.pad_custom_names();
        ui.vm.pad_unsaved = self.pad_unsaved();
        ui.vm.pad_page.clone_from(&self.pad_edits.shown);
        ui.vm.gun_view = self.gun_view();
        ui.vm.pad_set_view = self.pad_edits.set_view.clone();
        ui.vm.pad_saved.clone_from(&self.pad_edits.saved);
    }

    /// Every preset's rows as the screens show them, built in, saved and the
    /// Custom bindings kept aside: the game's own actions' and then the mods'
    /// (`inputs`) as they would be with it applied. The set of controls in
    /// use's own are the preset's (`own_mod_prefix`), any other mod's as they
    /// are.
    pub fn show_presets(&self, vm: &mut ui::vm::ViewModel, inputs: &session::mod_hooks::ModInputs) {
        vm.pad_customs = self.pad_custom_rows();
        vm.pad_yours = self.pad_yours();
        if inputs.entries.is_empty() {
            if vm.pad_presets.is_empty() {
                vm.pad_presets = pad_preset_rows();
            }
            return;
        }
        let with = |rows: &mut Vec<KeyRow>, preset: BTreeMap<String, String>| {
            let mut settings = Settings::defaults();
            settings.values.extend(self.preset_leaves());
            // With the preset's chord modifier, whose button the mods' follow,
            // and the sets, which say whose each is (`mod_shared`).
            settings.pad_sets.clone_from(&self.pad_sets);
            (settings.values).insert(PAD_LIVE.into(), self.pad_set().to_string());
            (settings.values).extend(
                (preset.into_iter())
                    .filter(|(name, _)| name == PAD_MODIFIER || mod_pad_name(name).is_some()),
            );
            let made = settings.pad_rows_with_mods(inputs);
            let mods = made.iter().position(|row| row.action.is_empty());
            rows.extend(made.into_iter().skip(mods.unwrap_or(usize::MAX)));
        };
        for (number, rows) in (1..).zip(&mut vm.pad_customs) {
            if !rows.is_empty() {
                with(rows, self.pad_custom(number));
            }
        }
        if let Some((_, rows)) = &mut vm.pad_yours {
            with(rows, self.yours_bindings());
        }
        vm.pad_presets = self.preset_rows();
        for (name, rows) in &mut vm.pad_presets {
            with(rows, self.set_preset(name).unwrap_or_else(BTreeMap::new));
        }
    }

    /// `shown_with_mods` but for the bindings: the settings' values alone,
    /// after a change that binds nothing (`shows_bindings`), as a slider's
    /// step. The lists of bindings are not made again for it. `ui` counts each
    /// time a setting in its copy changes (`Ui::settings_revision`).
    fn shown_values(&self, ui: &mut Ui) {
        let shown = self.values_shown();
        if ui.vm.settings != shown {
            ui.vm.settings = shown;
            ui.settings_revision = ui.settings_revision.wrapping_add(1);
        }
        ui.vm.movie_duels = movie_duels();
        ui.vm.movie_duels_incomplete =
            matches!(movie_duels_found(), vfs::MovieDuels::Incomplete { .. });
    }
}

/// Whether a change of the setting `key` can change what the screens show
/// of the bindings (`ui::vm::ViewModel::keys`, `pad_keys` and the rest the
/// controller menu reads): the keys' and the controller's bindings, their
/// presets and the controller menu's own settings, a mod's, and a reset
/// (which may be the bindings'). The rest, a volume's step among them, do
/// not make the lists again (`Settings::shown_values`).
fn shows_bindings(key: &str) -> bool {
    [
        "pad",
        "key",
        MODPAD_PREFIX,
        MODKEY_PREFIX,
        "reset",
        ui::screens::key_mapping::GUN_VIEW,
    ]
    .iter()
    .any(|prefix| key.starts_with(prefix))
}

/// The settings that remember the tab a menu last had open
/// (`ui::screens::pad_menu::TAB_SETTING`), and that the controller menu
/// told what the first edit made (`ui::screens::pad_presets::CUSTOM_TOLD`).
const MENU_TABS: [&str; 3] = [
    ui::screens::pad_menu::TAB_SETTING,
    ui::screens::key_mapping::TAB_SETTING,
    ui::screens::pad_presets::CUSTOM_TOLD,
];

/// The screens' setting changes, applied, saved and shown back.
pub(crate) fn apply(
    (mut intents, primary): (ResMut<UiIntents>, crate::scene::PrimaryScene),
    (mut settings, mut camera, mut visual, area_visual): (
        ResMut<Settings>,
        ResMut<camera_tune::CameraTune>,
        ResMut<crate::visual_settings::VisualSettings>,
        Res<crate::visual_settings::AreaVisual>,
    ),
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
    (mut volumes, mut echo, mut headphones, mut display): (
        ResMut<Volumes>,
        ResMut<RoomEcho>,
        ResMut<Headphones>,
        ResMut<Display>,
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
    let mut bindings = false;
    intents.0.retain(|intent| match intent {
        Intent::Setting(key, value) => {
            settings.apply(key, value);
            bindings |= shows_bindings(key);
            if MENU_TABS.contains(&key.as_str()) || key == PAD_PAGE {
                remembered = true;
            } else {
                changed = true;
            }
            false
        }
        _ => true,
    });
    if settings.pad_edits.refusing {
        settings.pad_edits.refusing = false;
    }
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
    *keys = settings.played_keys();
    *mod_keys = settings.mod_keys(inputs);
    *mod_pads = settings.mod_pads(inputs);
    *mouse = settings.mouse();
    pads.set_if_neq(settings.played_pads());
    pad.set_if_neq(settings.pad());
    devices.set_if_neq(settings.input_devices());
    assist.set_if_neq(settings.aim_assist());
    volumes.set_if_neq(settings.volumes());
    echo.set_if_neq(settings.room_echo());
    headphones.set_if_neq(settings.headphones());
    display.set_if_neq(settings.display());
    shadows.set_if_neq(settings.shadows());
    duel.set_if_neq(settings.duel());
    crate::lighting_bakes::note_picked(settings.lightmaps_picked(), primary.get().is_some());
    // The menu's pre-warm expected an area under the lighting set before.
    if lighting.set_if_neq(settings.lighting()) && primary.get().is_none() {
        crate::light_mode::expect_area(crate::light_mode::AreaLight::default());
    }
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
        if bindings {
            settings.shown_with_mods(&mut ui, inputs);
        } else {
            settings.shown_values(&mut ui);
        }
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
    // every one (the power wheel's with the wheel's button alone), and the
    // wheel's tap the power wheel's alone.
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
    let listed: Vec<String> = headings(&pad_rows);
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

/// What the settings of the "Guns" overrides start with, before the
/// action's name: `pad_gun.aim` is Aim's chord with a gun
/// (`pad::GunMode`). The keyboard and mouse have no such layer.
pub(crate) const PAD_GUN_PREFIX: &str = ui::screens::key_mapping::PAD_GUN_PREFIX;
/// A "Guns" override's value that keeps the action's own binding
/// with a gun, where a preset's default would override it.
pub(crate) const GUN_SAME: &str = ui::screens::key_mapping::GUN_SAME;

/// What joins an action's "Guns" bindings in its setting:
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

/// The "Guns" bindings `values` hold for the action `name` under
/// `prefix`, `parse` reading a binding: none where they hold none (or one
/// that names nothing, which is warned of); `Some(None)` to keep the
/// action's own bindings alone (`GUN_SAME`, and `none` or nothing as an
/// older or hand-made file may have: a "Guns" binding is never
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
/// The setting the bindings screens' switch to the "Guns" bindings
/// sets (`true` or `false`). It is never kept.
const GUN_VIEW: &str = ui::screens::key_mapping::GUN_VIEW;

/// The "Guns" bindings' settings (`PAD_GUN_PREFIX`), for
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
    // A "Guns" binding is never none: unbinding one is "same", and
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
    // A "Guns" edit is in use at once, and saved into a custom preset
    // with the rest of the bindings in use.
    let mut edit = Settings::defaults();
    edit.apply_change("pad_gun.bar_1", "North");
    let in_use =
        edit.pads().gun_chords(Action::Bar1).first().copied() == crate::pad::Chord::named("North");
    edit.apply(PAD_PRESET_SAVE, "custom_1");
    let saved = edit.pad_custom_rows().first().is_some_and(|rows| {
        rows.iter()
            .any(|row| row.action == "bar_1" && row.gun.as_deref() == Some("North"))
    });
    // A preset differs by its "Guns" bindings alone.
    let differs = !set
        .pad_preset_names()
        .iter()
        .any(|name| name == PAD_PRESETS[0].0)
        && old
            .pad_preset_names()
            .iter()
            .any(|name| name == PAD_PRESETS[0].0);
    // The chord modifier moved onto LT: Aim's "Guns" LT moves to LB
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
            "a gun override edit is in use at once and saves with the rest",
            check(in_use && saved, format!("in use {in_use}, saved {saved}")),
        ),
        (
            "a gun override alone makes the bindings another preset's",
            check(differs, String::new()),
        ),
    ]
}

/// The controller's bindings a file names (`Settings::pads_kept`), with
/// Second set left unbound where the file names no button for it (it is older
/// than Second set, or names one Second set cannot be on) and binds another action to Second set's default
/// chord (LB with RB held): that action keeps the chord, and the action
/// bar's second set (slots 5 to 8) is unreached until Second set is bound
/// again. Done as the file is read, every time, so the file itself is never
/// changed for it.
fn second_set_kept(
    mut named: Vec<(Action, Option<Vec<crate::pad::Chord>>)>,
) -> Vec<(Action, Option<Vec<crate::pad::Chord>>)> {
    let set = crate::pad::PadMap::defaults().chord(Action::SecondSet);
    let taken = !(named.iter()).any(|(action, _)| *action == Action::SecondSet)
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

/// Where the set of controls `set`'s bindings are kept aside
/// (`PAD_SET_KEPT`).
fn pad_set_kept(set: &str) -> String {
    format!("{PAD_SET_KEPT}{set}:")
}

/// Whether the setting `name` is one of a set of controls' own
/// (`Settings::switch_pad_set`): an action's controller binding and its
/// "Guns" binding, its key, the chord modifier, the preset the bindings come from,
/// the saved presets and the Custom bindings kept aside. Not the mods'
/// bindings, nor the controller's own settings (its kind, its feel).
fn pad_set_setting(name: &str) -> bool {
    let action = |name: &str| ACTIONS.iter().any(|(_, own, ..)| *own == name);
    [PAD_MODIFIER, PAD_MODIFIER_UNBOUND, PAD_BASE, PAD_YOURS_BASE].contains(&name)
        || name.starts_with(PAD_CUSTOM_PREFIX)
        || name.starts_with(PAD_YOURS_PREFIX)
        || [PAD_GUN_PREFIX, "pad.", "key."]
            .iter()
            .any(|kind| name.strip_prefix(kind).is_some_and(action))
}

/// The settings know the sets of controls there are (`Settings::pad_sets`),
/// the controls in play are made again, as the sets say whose each is and what
/// it leaves out, and the screens show the presets as the set in use has them.
fn note_pad_sets(
    mut settings: ResMut<Settings>,
    mod_inputs: Option<Res<ActiveModInputs>>,
    ui: Option<ResMut<Ui>>,
    (mut keys, mut mod_keys, mut pads, mut mod_pads): (
        ResMut<KeyMap>,
        ResMut<ModKeyMap>,
        ResMut<crate::pad::PadMap>,
        ResMut<ModPadMap>,
    ),
    mut seen: Local<Option<(usize, usize)>>,
) {
    let Some(mut ui) = ui else {
        return;
    };
    // Compared in full only as either changed: the modes are published into a
    // new list (`combat_modes::publish_modes`).
    let made = (ui.vm.pad_sets.as_ptr().addr(), ui.vm.pad_sets.len());
    if seen.replace(made) == Some(made) && !settings.is_changed() {
        return;
    }
    // With none published, between two sessions, the sets stay as they were.
    if ui.vm.pad_sets.is_empty() || settings.pad_sets == ui.vm.pad_sets {
        return;
    }
    let sets = ui.vm.pad_sets.clone();
    settings.note_pad_sets(&sets);
    let empty = session::mod_hooks::ModInputs::default();
    let inputs = mod_inputs.as_deref().map_or(&empty, |inputs| &inputs.0);
    *keys = settings.played_keys();
    *mod_keys = settings.mod_keys(inputs);
    pads.set_if_neq(settings.played_pads());
    *mod_pads = settings.mod_pads(inputs);
    settings.shown_with_mods(&mut ui, inputs);
}

/// The player has all the game's own controls while a minigame is on, whatever
/// the combat mode leaves out (`Settings::minigame`), and the mode's again after
/// it.
fn follow_minigame(
    mut settings: ResMut<Settings>,
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    mut keys: ResMut<KeyMap>,
    mut pads: ResMut<crate::pad::PadMap>,
) {
    let on = presented.is_some_and(|presented| presented.0.current().minigame.is_some());
    if settings.minigame == on {
        return;
    }
    settings.minigame = on;
    *keys = settings.played_keys();
    pads.set_if_neq(settings.played_pads());
}

/// The bindings in use follow the set of controls shown: the controller
/// menu's, or Mouse and Keyboard's, view while it is open (`ViewModel::pad_set_view`), else the set
/// in force (`ViewModel::pad_set`), else Jedi Academy's. A change is sent
/// as a setting (`PAD_LIVE`), which `apply` makes this frame.
fn follow_pad_set(settings: Res<Settings>, ui: Option<Res<Ui>>, mut intents: ResMut<UiIntents>) {
    use ui::screens::key_mapping::{MOUSE, NAME as KEYS};
    use ui::screens::pad_menu::{BINDINGS, LAYOUT, SETTINGS};
    let Some(ui) = ui else {
        return;
    };
    let vm = &ui.vm;
    // Nothing to follow before the modes are published.
    if vm.pad_sets.is_empty() {
        return;
    }
    // Only a set with bindings of its own (`ui::vm::PadSet::binds`).
    let known = |id: &str| vm.pad_sets.iter().any(|set| set.id == id && set.binds);
    let menu =
        (ui.stack.screens()).any(|id| [LAYOUT, BINDINGS, SETTINGS, KEYS, MOUSE].contains(&id.0));
    let want = if menu && known(&vm.pad_set_view) {
        vm.pad_set_view.as_str()
    } else if known(&vm.pad_set) {
        vm.pad_set.as_str()
    } else {
        crate::combat_modes::PAD_SET_JA
    };
    if want != settings.pad_set() {
        intents
            .0
            .push(Intent::Setting(PAD_LIVE.into(), want.to_string()));
    }
}
