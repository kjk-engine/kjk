//! The key mapping (`optkeymapping`): every action and its binding, on the
//! keyboard's movement keys, its game keys, or a pad's buttons (the
//! layout's third filter, KOTOR's minigame keys, is the pad's here);
//! activating one asks for its new key or button (`optkeyentry`). It opens
//! on the tab of what the player plays with (`ViewModel::pad_playing`). Accept
//! keeps the changes, Cancel puts back what the page opened with (both
//! devices), Default restores the shown device's own. Cancel or Back after
//! a binding changed first asks whether to leave without saving
//! (`Discard`).
//!
//! A binding another action has is not taken from it silently: the entry
//! says whose it is, and the same key again swaps the two (the other takes
//! this one's old binding), as the accessibility guidelines ask of a
//! remapping (XAG 107). Actions that share a binding by design (`shares`)
//! keep sharing.

use fmt_odyssey::gui::Control;

use crate::intent::Intent;
use crate::paint::{ControlState, ListView, Row};
use crate::screen::{ListMode, Screen, ScreenId};
use crate::strings;
use crate::vm::{KeyRow, ViewModel};

/// What a binding is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Keys,
    Pad,
}

/// A pad button's name as the raw input carries it (`Pad:LB+South`).
pub const PAD_RAW: &str = "Pad:";
/// The settings action name for the controller's chord modifier button.
pub const PAD_MODIFIER: &str = "modifier";
/// The pad button that cancels an entry (it opens the menu in play).
const PAD_CANCEL: &str = "Start";
/// LB, the default button held for a chord's second layer.
const PAD_SHIFT: &str = "LeftTrigger";

/// The entry's instructions while a pad binds, a bullet point each.
/// `{shift}`, `{menu}`, `{ls}` and `{rs}` are the pad's names for the
/// configured modifier button, Start and the sticks' clicks.
const PRESS_PAD: [&str; 5] = [
    "Click a button to bind a click.",
    "Hold a button to bind a hold.",
    "Hold {shift} with a button for a chord.",
    "Hold {ls} and {rs} clicks together to unbind.",
    "{menu} cancels.",
];
/// The two buttons whose hold together unbinds on a pad's entry: the
/// sticks' clicks. Neither is likely wanted in a chord with the other.
const UNBIND_STICKS: [&str; 2] = ["LeftThumb", "RightThumb"];
/// The entry's instructions while choosing the controller's chord modifier,
/// with what sets it apart from every other button. It binds as it goes
/// down, with no click or hold of its own. It can only be held,
/// and the new button trades bindings with the old one (`{shift}`,
/// `settings::migrate_pad_modifier`). Unbound, it leaves its chords
/// waiting (`UNBOUND_MODIFIER_PREFIX`).
const PRESS_PAD_MODIFIER: [&str; 6] = [
    "Press a button to make it the chord modifier.",
    "Hold it with another button for a chord.",
    "It can only be held.",
    "It trades bindings with {shift}.",
    "Hold {ls} and {rs} clicks together to unbind.",
    "{menu} cancels.",
];
/// The point in place of the one naming `{shift}` while the chord modifier
/// is unbound: on the modifier's entry, and on any other.
const MODIFIER_UNBOUND_POINTS: [&str; 2] = [
    "Its waiting chords move onto it.",
    "The chord modifier is unbound, so no chords.",
];
/// How the key mapping's rows name a chord on an unbound chord modifier
/// (`none+South`): the button it waits with for a modifier to be chosen.
pub const UNBOUND_MODIFIER_PREFIX: &str = "none+";
/// The words a chord on an unbound chord modifier is shown with, before its
/// button.
pub const UNBOUND_MODIFIER_WORDS: &str = "(chord modifier unbound) +";
/// The entry's instructions while a key binds.
const PRESS_KEY: [&str; 3] = [
    "Press a key or mouse button to bind.",
    "Escape cancels.",
    "Backspace unbinds.",
];
/// What starts each of the instructions' points. The game's fonts have no
/// bullet sign.
const BULLET: &str = "- ";

impl Device {
    /// The settings' prefix of its bindings (`key.jump`, `pad.jump`).
    fn prefix(self) -> &'static str {
        match self {
            Device::Keys => "key",
            Device::Pad => "pad",
        }
    }

    fn rows(self, vm: &ViewModel) -> &[KeyRow] {
        match self {
            Device::Keys => &vm.keys,
            Device::Pad => &vm.pad_keys,
        }
    }

    /// A binding as the page shows it.
    fn shown(self, key: &str, vm: &ViewModel) -> String {
        match self {
            Device::Keys => key_name(key),
            Device::Pad => chord_name(key, vm),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Movement,
    Game,
    Pad,
}

pub struct KeyMapping {
    tab: Tab,
    /// The tab shown when the lists were last asked (`lists_anew`).
    listed: Tab,
    /// Each binding's setting when the page opened (`key.jump` = `Space`).
    before: Vec<(String, String)>,
    /// Whether any binding differs from `before`, as of this frame's view
    /// (`window`).
    changed: bool,
}

/// Each binding's setting in `vm`, on both devices, in the rows' order.
fn bindings(vm: &ViewModel) -> Vec<(String, String)> {
    [Device::Keys, Device::Pad]
        .into_iter()
        .flat_map(|device| {
            device
                .rows(vm)
                .iter()
                .filter(|row| !row.action.is_empty())
                .map(move |row| setting(device, &row.action, &row.key))
        })
        .collect()
}

/// The settings that put the bindings back to `before`, the pad's chord
/// modifier first so that the chords waiting on it land where they were.
fn restored(before: &[(String, String)]) -> Vec<Intent> {
    let modifier = format!("{}.{}", Device::Pad.prefix(), PAD_MODIFIER);
    before
        .iter()
        .filter(|(key, _)| key == &modifier)
        .chain(before.iter().filter(|(key, _)| key != &modifier))
        .map(|(key, value)| Intent::Setting(key.clone(), value.clone()))
        .collect()
}

impl KeyMapping {
    pub fn new(vm: &ViewModel) -> KeyMapping {
        let before = bindings(vm);
        let tab = if vm.pad_playing {
            Tab::Pad
        } else {
            Tab::Movement
        };
        KeyMapping {
            tab,
            listed: tab,
            before,
            changed: false,
        }
    }

    fn device(&self) -> Device {
        match self.tab {
            Tab::Pad => Device::Pad,
            Tab::Movement | Tab::Game => Device::Keys,
        }
    }

    /// The tab's rows, always in one order: a rebound or unbound action
    /// keeps its place.
    fn shown<'a>(&self, vm: &'a ViewModel) -> impl Iterator<Item = &'a KeyRow> + use<'a> {
        let tab = self.tab;
        self.device().rows(vm).iter().filter(move |row| match tab {
            Tab::Movement => row.movement,
            Tab::Game => !row.movement,
            Tab::Pad => true,
        })
    }

    /// The list's lines. On the controller's tab the presets come first,
    /// under their heading, then the bindings under theirs.
    fn lines<'a>(&self, vm: &'a ViewModel) -> Vec<Line<'a>> {
        let mut lines = Vec::new();
        if self.tab == Tab::Pad {
            lines.push(Line::Heading(PRESETS_HEADING));
            lines.extend(
                PAD_PRESETS
                    .iter()
                    .map(|(name, label)| Line::Preset(name, label)),
            );
            // Custom, in use whenever the bindings match no preset. Choosing
            // it changes nothing.
            lines.push(Line::Preset(CUSTOM_PRESET, CUSTOM_LABEL));
            lines.push(Line::Heading(BINDINGS_HEADING));
        }
        lines.extend(self.shown(vm).map(Line::Binding));
        lines
    }
}

/// A line of the key mapping's list.
enum Line<'a> {
    Heading(&'static str),
    /// A controller preset, by its settings name and its label.
    Preset(&'static str, &'static str),
    Binding(&'a KeyRow),
}

/// The controller presets on the top of the controller's tab: each one's
/// settings name (`pad.preset`, which sets its bindings) and its label,
/// where `{Button}` is that button's picture (`button_words`).
pub const PAD_PRESETS: [(&str, &str); 4] = [
    (
        "default",
        "Default: {RightTrigger} locks on, hold: power wheel, {RightThumb} changes saber style",
    ),
    (
        "souls_like",
        "Souls-like: {RightThumb} locks on, {RightTrigger} changes saber style, hold: power wheel",
    ),
    (
        "wheel_first",
        "Wheel-first: {RightThumb} lock on, {RightTrigger} power wheel, {LB+DPadLeft} saber style, hold: orbit",
    ),
    (
        "wheel_first_alt",
        "Wheel-first (alt): {RightThumb} saber style, {RightTrigger} power wheel, {LB+DPadLeft} lock on, hold: orbit",
    ),
];
/// The last preset line, in use when the bindings match no preset in
/// `PAD_PRESETS`. It has no bindings of its own.
const CUSTOM_PRESET: &str = "custom";
const CUSTOM_LABEL: &str = "Custom";
/// The line of the controller's tab where its bindings start: after the
/// presets' heading, the presets, Custom and the bindings' heading.
pub const PAD_BINDINGS_FROM: usize = PAD_PRESETS.len() + 3;
/// The setting a controller preset is chosen by.
pub const PAD_PRESET: &str = "pad.preset";
const PRESETS_HEADING: &str = "Presets";
const BINDINGS_HEADING: &str = "Bindings";
/// What a preset in use shows at its right.
const IN_USE: &str = "In use";

/// A row's height and its words' indent (layout pixels): a line of the
/// list's font with a binding's buttons beside it.
const ROW: i32 = 24;
const INDENT: i32 = 10;

/// A binding's setting: its key and value (`none` for no binding). Mod keys
/// and mod pad bindings already carry their full `modkey.<mod>.<input>` /
/// `modpad.<mod>.<input>` prefix in `action`.
fn setting(device: Device, action: &str, key: &str) -> (String, String) {
    let value = if key.is_empty() { "none" } else { key };
    if (device == Device::Keys && action.starts_with("modkey."))
        || (device == Device::Pad && action.starts_with("modpad."))
    {
        (action.to_string(), value.to_string())
    } else {
        (format!("{}.{action}", device.prefix()), value.to_string())
    }
}

fn filter(selected: bool) -> ControlState {
    ControlState {
        selected,
        look: crate::paint::Look {
            tab: true,
            ..crate::paint::Look::default()
        },
        ..ControlState::default()
    }
}

impl Screen for KeyMapping {
    fn tabs(&self) -> Vec<&'static str> {
        vec!["BTN_Filter_Move", "BTN_Filter_Game", "BTN_Filter_Mini"]
    }

    /// Back puts the bindings back as they were (KOTOR's Cancel).
    fn cancels(&self) -> bool {
        true
    }

    fn accept(&self) -> Option<&str> {
        Some("BTN_Accept")
    }

    fn id(&self) -> ScreenId {
        ScreenId("options_keymap")
    }

    fn layout(&self) -> &str {
        "optkeymapping"
    }

    fn list_mode(&self, list: &str) -> ListMode {
        if list == "LST_EventList" {
            ListMode::Instant
        } else {
            ListMode::Scroll
        }
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let device = self.device();
        match control.tag.as_str() {
            "LST_EventList" => ControlState {
                list: Some(ListView {
                    rows: self
                        .lines(vm)
                        .into_iter()
                        .map(|line| {
                            let row = match line {
                                Line::Heading(label) => {
                                    return Row {
                                        text: strings::bytes(label),
                                        section: true,
                                        underline: true,
                                        ..Row::default()
                                    };
                                }
                                // A preset, "In use" at its right while the
                                // bindings match it.
                                Line::Preset(name, label) => {
                                    let (text, buttons) = button_words(label, vm);
                                    return Row {
                                        text,
                                        buttons,
                                        value: (vm.pad_preset == name
                                            || (name == CUSTOM_PRESET && vm.pad_preset.is_empty()))
                                        .then(|| strings::bytes(IN_USE)),
                                        ..Row::default()
                                    };
                                }
                                Line::Binding(row) => row,
                            };
                            if row.action.is_empty() {
                                return Row {
                                    text: strings::bytes(&row.label),
                                    section: true,
                                    ..Row::default()
                                };
                            }
                            // The action at the row's left, its binding at
                            // its right: a pad's as its buttons (`icons`).
                            // A held chord's buttons have "Hold" at their
                            // left.
                            // A chord waiting on an unbound chord modifier
                            // has words saying so before its button.
                            let drawn = device == Device::Pad && !bound_key(row).is_empty();
                            let waiting = bound_key(row).strip_prefix(UNBOUND_MODIFIER_PREFIX);
                            let key = waiting.unwrap_or(bound_key(row));
                            let clicked = key.strip_suffix(HOLD_SUFFIX);
                            let value = if drawn {
                                let words = [
                                    waiting.map(|_| UNBOUND_MODIFIER_WORDS),
                                    clicked.map(|_| HOLD_BADGE_WORD),
                                ];
                                let words: Vec<&str> = words.into_iter().flatten().collect();
                                (!words.is_empty()).then(|| strings::bytes(&words.join(" ")))
                            } else {
                                Some(strings::bytes(&device.shown(bound_key(row), vm)))
                            };
                            Row {
                                text: strings::bytes(&row.label),
                                badge: drawn.then(|| {
                                    crate::icons::pad_texture(&vm.pad_kind, clicked.unwrap_or(key))
                                }),
                                value,
                                ..Row::default()
                            }
                        })
                        .collect(),
                    ..ListView::default()
                }),
                ..ControlState::default()
            },
            "LBL_Title" => ControlState {
                text: Some(strings::bytes(match device {
                    Device::Keys => strings::KEYS_TITLE,
                    Device::Pad => strings::PAD_TITLE,
                })),
                ..ControlState::default()
            },
            "BTN_Filter_Move" => filter(self.tab == Tab::Movement),
            "BTN_Filter_Game" => filter(self.tab == Tab::Game),
            "BTN_Filter_Mini" => ControlState {
                text: Some(strings::bytes(strings::CONTROLLER)),
                ..filter(self.tab == Tab::Pad)
            },
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        match tag {
            "BTN_Filter_Move" => self.tab = Tab::Movement,
            "BTN_Filter_Game" => self.tab = Tab::Game,
            "BTN_Filter_Mini" => self.tab = Tab::Pad,
            "BTN_Accept" => out.push(Intent::Close),
            "BTN_Cancel" => self.back(out),
            "BTN_Default" => {
                let reset = match self.device() {
                    Device::Keys => "keys",
                    Device::Pad => "pad",
                };
                out.push(Intent::Setting("reset".into(), reset.into()));
            }
            _ => {}
        }
    }

    fn row(&mut self, _: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        match self.lines(vm).into_iter().nth(index) {
            Some(Line::Preset(name, _)) if name != CUSTOM_PRESET => {
                out.push(Intent::Setting(PAD_PRESET.into(), name.into()));
            }
            Some(Line::Binding(row)) if !row.action.is_empty() => {
                let (key, _) = setting(self.device(), &row.action, &row.key);
                out.push(Intent::OpenFor("key_entry", key));
            }
            _ => {}
        }
    }

    /// With a binding changed, Back asks first whether to leave without
    /// saving (`Discard`), which puts the bindings back. With none changed
    /// it closes the page.
    fn back(&mut self, out: &mut Vec<Intent>) {
        if self.changed {
            out.push(Intent::OpenFor(DISCARD, discard_words(&self.before)));
        } else {
            out.push(Intent::Close);
        }
    }

    /// Notes whether a binding changed since the page opened, for `back`.
    fn window(&mut self, _: (f32, f32), vm: &ViewModel) {
        self.changed = bindings(vm) != self.before;
    }

    fn first_focus(&self) -> Option<&str> {
        Some("LST_EventList")
    }

    /// Compact rows: a line each, the action at its left and its binding's
    /// buttons at its right, no framed box around each (KOTOR's are a
    /// box two lines tall).
    fn shape(&self, gui: &mut fmt_odyssey::gui::Gui) {
        use fmt_odyssey::gui::align;
        let list = gui
            .controls
            .iter_mut()
            .find(|control| control.tag == "LST_EventList");
        let Some(proto) = list.and_then(|list| list.proto.as_deref_mut()) else {
            return;
        };
        proto.extent.height = ROW;
        proto.extent.left += INDENT;
        proto.extent.width -= INDENT;
        proto.border = None;
        // The focused row a bar of the highlight's fill, edgeless.
        for lit in [
            &mut proto.hilight,
            &mut proto.selected,
            &mut proto.hilight_selected,
        ]
        .into_iter()
        .flatten()
        {
            lit.corner.clear();
            lit.edge.clear();
            lit.dimension = 0;
            lit.inner_offset = 0;
            lit.inner_offset_y = Some(0);
        }
        if let Some(text) = proto.text.as_mut() {
            text.alignment = align::LEFT | align::MIDDLE;
        }
    }

    /// Another tab's list starts at its top.
    fn lists_anew(&mut self) -> bool {
        std::mem::replace(&mut self.listed, self.tab) != self.tab
    }
}

/// `text` with each `{action}` (a settings' name, as `{zoom_in}`) as what
/// the action is bound to now: the pad's button while a pad plays, falling
/// back to the keyboard binding for keyboard-only actions (such as
/// `{console}`). A brace that names no action stays as written.
pub fn with_bindings(text: &str, vm: &ViewModel) -> String {
    let substitute = |text: String, device: Device| {
        device.rows(vm).iter().fold(text, |text, row| {
            text.replace(&format!("{{{}}}", row.action), &device.shown(&row.key, vm))
        })
    };
    let text = substitute(
        text.to_string(),
        if vm.pad_playing {
            Device::Pad
        } else {
            Device::Keys
        },
    );
    if vm.pad_playing && text.contains('{') {
        substitute(text, Device::Keys)
    } else {
        text
    }
}

/// The modifier keys a binding can ask to be held with its key or button,
/// each by the name the settings file uses before a plus sign
/// (`Shift+MouseRight`), and its left and right keys.
pub const MODIFIERS: [(&str, [&str; 2]); 3] = [
    ("Ctrl", ["ControlLeft", "ControlRight"]),
    ("Shift", ["ShiftLeft", "ShiftRight"]),
    ("Alt", ["AltLeft", "AltRight"]),
];

/// Whether a key is one of the modifier keys (`ShiftLeft` is).
fn is_modifier(key: &str) -> bool {
    MODIFIERS.iter().any(|(_, sides)| sides.contains(&key))
}

/// A binding's name as shown: its modifiers first, each followed by a plus
/// sign, then its key or button (`Shift+MouseRight` as `Shift + Right
/// mouse`); no binding (empty, or `none`) as a dash.
pub fn key_name(binding: &str) -> String {
    if binding.is_empty() || binding == "none" {
        return strings::UNBOUND.to_string();
    }
    let (mods, key) = binding.rsplit_once('+').unwrap_or(("", binding));
    mods.split('+')
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .chain([input_name(key)])
        .collect::<Vec<_>>()
        .join(" + ")
}

/// A key's or mouse button's name as shown: `KeyW` as `W`, `Digit1` as
/// `1`, `ShiftLeft` as `Left Shift`, `Numpad5` as `Num 5`, `MouseBack` as
/// `Mouse 4`; one not known as its own name.
fn input_name(key: &str) -> String {
    let named = NAMES.iter().find(|(name, _)| *name == key);
    if let Some((_, shown)) = named {
        return shown.to_string();
    }
    if let Some(n) = key
        .strip_prefix("Mouse")
        .and_then(|n| n.parse::<u16>().ok())
    {
        return format!("Mouse {n}");
    }
    let shown = key
        .strip_prefix("Key")
        .or_else(|| key.strip_prefix("Digit"))
        .unwrap_or(key);
    match shown.strip_prefix("Numpad") {
        Some(rest) => format!("Num {rest}"),
        None => shown.to_string(),
    }
}

/// The names said otherwise than by their prefix's rule.
const NAMES: &[(&str, &str)] = &[
    ("MouseLeft", "Left mouse"),
    ("MouseRight", "Right mouse"),
    ("MouseMiddle", "Middle mouse"),
    ("MouseBack", "Mouse 4"),
    ("MouseForward", "Mouse 5"),
    ("ShiftLeft", "Left Shift"),
    ("ShiftRight", "Right Shift"),
    ("ControlLeft", "Left Ctrl"),
    ("ControlRight", "Right Ctrl"),
    ("AltLeft", "Left Alt"),
    ("AltRight", "Right Alt"),
    ("SuperLeft", "Left Win"),
    ("SuperRight", "Right Win"),
    ("CapsLock", "Caps Lock"),
    ("ArrowUp", "Up"),
    ("ArrowDown", "Down"),
    ("ArrowLeft", "Left"),
    ("ArrowRight", "Right"),
    ("PageUp", "Page Up"),
    ("PageDown", "Page Down"),
    ("BracketLeft", "["),
    ("BracketRight", "]"),
    ("Comma", ","),
    ("Period", "."),
    ("Semicolon", ";"),
    ("Quote", "'"),
    ("Slash", "/"),
    ("Backslash", "\\"),
    ("IntlBackslash", "\\"),
    ("Minus", "-"),
    ("Equal", "="),
    ("Backquote", "`"),
    ("NumpadAdd", "Num +"),
    ("NumpadSubtract", "Num -"),
    ("NumpadMultiply", "Num *"),
    ("NumpadDivide", "Num /"),
    ("NumpadDecimal", "Num ."),
    ("NumpadEnter", "Num Enter"),
    ("NumLock", "Num Lock"),
    ("ScrollLock", "Scroll Lock"),
    ("PrintScreen", "Print Screen"),
    ("ContextMenu", "Menu key"),
];

/// A chord's name as shown, in the names of the pad played with last
/// (`LB+South` as `LB+A`, `LeftTrigger2+South` as `LT+A`, `RightTrigger` as
/// `RB`). A held chord (`RightTrigger:Hold`) shows as `RB (hold)`. An
/// unbound one shows as a dash.
pub fn chord_name(chord: &str, vm: &ViewModel) -> String {
    if let Some(button) = chord.strip_prefix(UNBOUND_MODIFIER_PREFIX) {
        return format!("{UNBOUND_MODIFIER_WORDS} {}", chord_name(button, vm));
    }
    if let Some(clicked) = chord.strip_suffix(HOLD_SUFFIX) {
        return format!("{} {HELD_WORD}", chord_name(clicked, vm));
    }
    let button = |name: &str| {
        vm.pad_names
            .iter()
            .find(|(button, _)| button == name)
            .map_or_else(|| name.to_string(), |(_, shown)| shown.clone())
    };
    if chord.is_empty() || chord == "none" {
        return strings::UNBOUND.to_string();
    }
    match chord.split_once('+') {
        Some((modifier, rest)) => {
            let mod_key = if modifier == "LB" {
                PAD_SHIFT
            } else {
                modifier
            };
            format!("{}+{}", button(mod_key), button(rest))
        }
        None => button(chord),
    }
}

/// Layout pixels the entry's message box grows by.
const ENTRY_GROW: i32 = 9 * 18;
/// Layout pixels the entry's message box widens by.
const ENTRY_WIDEN: i32 = 80;

/// The words of a message box, a paragraph a row, each wrapped to it.
fn paragraphs(words: &[&str]) -> ControlState {
    ControlState {
        list: Some(ListView {
            rows: words
                .iter()
                .enumerate()
                // The first paragraph, the action being bound, underlined;
                // the points at the left.
                .map(|(index, words)| Row {
                    text: strings::bytes(words),
                    underline: index == 0,
                    left: words.starts_with(BULLET),
                    ..Row::default()
                })
                .collect(),
            fit: true,
            ..ListView::default()
        }),
        ..ControlState::default()
    }
}

/// The raw input's name of a key let go (`Released:ShiftLeft`), which only
/// the key entry reads.
pub const RELEASED_RAW: &str = "Released:";

/// The raw input's name of a pad button held down for the controller's hold
/// time (`Held:Pad:RightTrigger`), which only the key entry reads. The game
/// sends it once per hold.
pub const HELD_RAW: &str = "Held:";

/// What a held chord's name ends with (`RightTrigger:Hold`), as the game's
/// pad map names it (`pad::HOLD_SUFFIX`).
pub const HOLD_SUFFIX: &str = ":Hold";
/// The word beside a held chord's buttons.
pub const HELD_WORD: &str = "(hold)";
/// The word beside a held chord's button pictures.
pub const HOLD_BADGE_WORD: &str = "Hold";

/// Asking for an action's new key or button (KOTOR's message box): the next one
/// pressed is it; Escape, a pad's Menu or Cancel keeps the old one, and
/// Backspace or Delete takes it away (unbound). One
/// another action has is named first, and taken (swapped) on a second
/// press.
///
/// On the keyboard and mouse, a modifier key (Ctrl, Shift or Alt) waits.
/// If another key or a mouse button is pressed while it is held, the binding
/// is the two together (Shift + Right mouse). If the modifier is let go
/// first, the binding is the modifier key alone (Left Shift).
///
/// On a controller, the chord modifier button (LB by default) waits. If
/// another button is pressed while it is held, the binding is the chord of
/// the two (`LB+South`, or `LeftTrigger2+South` with LT as the modifier).
/// If the modifier is let go first, the binding is the modifier alone. Any
/// other button, or a chord with the modifier, binds as its button is let
/// go: a click if it was let go before the hold time, and a hold
/// (`RightTrigger:Hold`) if the game said it was held that long
/// (`HELD_RAW`). The modifier has no hold: however long it is held, letting
/// it go alone binds it alone.
pub struct KeyEntry {
    device: Device,
    action: String,
    label: String,
    current: String,
    /// The binding asked for that other actions have, and whose it is.
    clash: Option<(String, Vec<KeyRow>)>,
    /// The modifier keys held down since the entry opened, in the order
    /// they were pressed.
    held: Vec<String>,
    /// The pad's chord modifier button, by its settings name
    /// (`LeftTrigger` for LB).
    modifier: String,
    /// Whether the modifier went down while the entry was open and is still
    /// held.
    modifier_held: bool,
    /// Whether the held modifier has made no chord yet. Letting it go then
    /// binds the modifier alone (`pad_chord`).
    pad_waits: bool,
    /// Which of the sticks' clicks (`UNBIND_STICKS`) are down in the entry.
    sticks: [bool; 2],
    /// Whether both sticks' clicks went down together, to unbind, and one
    /// is still down. Nothing binds meanwhile.
    unbinding: bool,
    /// The pad binding pressed and not yet let go (`LB+South`), with the
    /// button whose release binds it (`South`), and whether that button has
    /// been held for the hold time.
    pending: Option<Pending>,
}

/// A pad binding pressed in the key entry, bound when its button is let go
/// (`KeyEntry::pending`).
#[derive(Debug, Clone)]
struct Pending {
    chord: String,
    button: String,
    long: bool,
}

impl Pending {
    /// The binding it makes: its chord, as a hold if it was held long.
    fn binding(&self) -> String {
        if self.long {
            format!("{}{HOLD_SUFFIX}", self.chord)
        } else {
            self.chord.clone()
        }
    }
}

/// The pad's chord modifier button by its settings name (`LeftTrigger` for
/// LB, the default), empty while it is unbound. With no rows shown yet, LB.
fn pad_modifier(vm: &ViewModel) -> &str {
    vm.pad_keys
        .iter()
        .find(|row| row.action == PAD_MODIFIER)
        .map_or(PAD_SHIFT, bound_key)
}

/// A row's binding as the page shows it. The chord modifier's row names
/// the button it was while it is unbound (`none+LeftTrigger`), so that
/// Cancel can put it back as it was (`KeyMapping::back`); it is shown and
/// bound as unbound (empty).
fn bound_key(row: &KeyRow) -> &str {
    if row.action == PAD_MODIFIER && row.key.starts_with(UNBOUND_MODIFIER_PREFIX) {
        ""
    } else {
        &row.key
    }
}

impl KeyEntry {
    /// For a binding's setting (`key.jump`, `pad.jump`, `modkey.<mod>.<input>`, `modpad.<mod>.<input>`).
    pub fn new(setting: &str, vm: &ViewModel) -> KeyEntry {
        let (device, action) = if setting.starts_with("modkey.") {
            (Device::Keys, setting)
        } else if setting.starts_with("modpad.") {
            (Device::Pad, setting)
        } else {
            match setting.split_once('.') {
                Some(("pad", action)) => (Device::Pad, action),
                Some((_, action)) => (Device::Keys, action),
                None => (Device::Keys, setting),
            }
        };
        let row = device.rows(vm).iter().find(|row| row.action == action);
        KeyEntry {
            device,
            action: action.to_string(),
            label: row.map_or(action.to_string(), |row| row.label.clone()),
            current: row.map_or(String::new(), |row| bound_key(row).to_string()),
            clash: None,
            held: Vec::new(),
            modifier: pad_modifier(vm).to_string(),
            modifier_held: false,
            pad_waits: false,
            sticks: [false; 2],
            unbinding: false,
            pending: None,
        }
    }

    /// The pad binding a raw pad input makes (`Pad:South`, `Pad:LeftTrigger`
    /// then `Pad:South` for `LB+South`, the modifier let go as
    /// `Released:Pad:LeftTrigger` for LB alone, or a pre-formed
    /// `Pad:LB+South`). A button pressed waits (`pending`) and binds as it
    /// is let go, as a hold if `Held:Pad:` came for it first. None while a
    /// button or the modifier waits, and for a button let go that binds
    /// nothing, such as the one whose press opened the entry.
    fn pad_chord(&mut self, key: &str) -> Option<String> {
        if let Some(released) = key
            .strip_prefix(RELEASED_RAW)
            .and_then(|key| key.strip_prefix(PAD_RAW))
        {
            if let Some(pending) = self.pending.take_if(|pending| pending.button == released) {
                if released == self.modifier {
                    self.modifier_held = false;
                }
                return Some(pending.binding());
            }
            if released != self.modifier {
                return None;
            }
            self.modifier_held = false;
            if !std::mem::take(&mut self.pad_waits) {
                return None;
            }
            return Some(released.to_string());
        }
        if let Some(held) = key
            .strip_prefix(HELD_RAW)
            .and_then(|key| key.strip_prefix(PAD_RAW))
        {
            // The modifier's own hold is let be: it only makes chords.
            if let Some(pending) = self.pending.as_mut().filter(|pending| {
                pending.button == held && held != self.modifier && self.action != PAD_MODIFIER
            }) {
                pending.long = true;
            }
            return None;
        }
        let pressed = key.strip_prefix(PAD_RAW)?;
        // The modifier itself is one button, never a chord.
        if pressed.contains('+') {
            return (self.action != PAD_MODIFIER).then(|| pressed.to_string());
        }
        // The modifier binds as it goes down, but for a stick's click, which
        // waits to be let go in case the other stick unbinds.
        if self.action == PAD_MODIFIER && !UNBIND_STICKS.contains(&pressed) {
            return Some(pressed.to_string());
        }
        if pressed == self.modifier {
            self.modifier_held = true;
            self.pad_waits = true;
            return None;
        }
        let chord = if self.modifier_held {
            self.pad_waits = false;
            let prefix = if self.modifier == PAD_SHIFT {
                "LB"
            } else {
                self.modifier.as_str()
            };
            format!("{prefix}+{pressed}")
        } else {
            pressed.to_string()
        };
        self.pending = Some(Pending {
            chord,
            button: pressed.to_string(),
            long: false,
        });
        None
    }

    /// The binding a key or button pressed now makes, with the modifiers
    /// held (`Ctrl+Shift+KeyE`), in the order of `MODIFIERS`. None while
    /// the key is a modifier, which waits (`KeyEntry`).
    fn chord(&mut self, key: &str) -> Option<String> {
        if let Some(released) = key.strip_prefix(RELEASED_RAW) {
            let first = self.held.first().is_some_and(|held| held == released);
            self.held.retain(|held| held != released);
            return first.then(|| released.to_string());
        }
        if is_modifier(key) {
            if !self.held.iter().any(|held| held == key) {
                self.held.push(key.to_string());
            }
            return None;
        }
        let mods = MODIFIERS
            .iter()
            .filter(|(_, sides)| self.held.iter().any(|held| sides.contains(&held.as_str())));
        Some(
            mods.map(|(name, _)| format!("{name}+"))
                .chain([key.to_string()])
                .collect(),
        )
    }

    /// The actions other than this one on `binding` that it may not share
    /// with. Several actions may share one binding (Block, the alternate
    /// attack and Aim share the right mouse button), so a swap moves them
    /// all.
    fn others(&self, binding: &str, vm: &ViewModel) -> Vec<KeyRow> {
        if self.device == Device::Pad && self.action == PAD_MODIFIER {
            return Vec::new();
        }
        let mine = self
            .device
            .rows(vm)
            .iter()
            .find(|row| row.action == self.action);
        self.device
            .rows(vm)
            .iter()
            .filter(|row| {
                !row.action.is_empty()
                    && row.key == binding
                    && row.action != self.action
                    && !(self.device == Device::Pad && row.action == PAD_MODIFIER)
                    && !row.shares.contains(&self.action)
                    && !mine.is_some_and(|mine| mine.shares.contains(&row.action))
            })
            .cloned()
            .collect()
    }

    /// Whether an action that stays on the binding this one leaves
    /// (`current`) may not share it with `moved`. Such a moved action is
    /// left unbound instead. For example, Aim bound onto E would move Use to
    /// the right mouse button, where Block and the alternate attack stay.
    fn refused_at_current(&self, moved: &KeyRow, vm: &ViewModel) -> bool {
        !self.current.is_empty()
            && self.device.rows(vm).iter().any(|row| {
                !row.action.is_empty()
                    && row.key == self.current
                    && row.action != self.action
                    && !(self.device == Device::Pad && row.action == PAD_MODIFIER)
                    && row.action != moved.action
                    && !row.shares.contains(&moved.action)
                    && !moved.shares.contains(&row.action)
            })
    }

    /// What the entry says when `binding` is `others`'. When every one of
    /// them can take the old key, the next press swaps them. When some
    /// cannot (`refused_at_current`), it says which actions move to the old
    /// key and which are left without a key.
    /// A binding as the entry's words name it: a pad's by its picture
    /// (`pad_token`), a key by its name.
    fn named(&self, binding: &str, vm: &ViewModel) -> String {
        match self.device {
            Device::Pad => pad_token(binding),
            Device::Keys => self.device.shown(binding, vm),
        }
    }

    fn clash_message(&self, binding: &str, others: &[KeyRow], vm: &ViewModel) -> String {
        let shown = self.named(binding, vm);
        // A free binding pressed after another was asked for.
        if others.is_empty() {
            return format!(
                "{shown} is free. Press {shown} again to bind {} to it.",
                self.label
            );
        }
        let (left, moved): (Vec<&KeyRow>, Vec<&KeyRow>) = others
            .iter()
            .partition(|other| self.refused_at_current(other, vm));
        let all: Vec<&KeyRow> = others.iter().collect();
        let named = format!("{shown} is {}.", owners(&all));
        if left.is_empty() {
            return format!("{named} Press {shown} again to swap them.");
        }
        let mut message = format!("{named} Press {shown} again to bind {} to it.", self.label);
        if !moved.is_empty() {
            let old = self.named(&self.current, vm);
            message += &format!(" {} will move to {old}.", names(&moved));
        }
        message + &format!(" {} will be left without a key.", names(&left))
    }
}

/// The actions whose binding is asked for, as the clash message names
/// them: "Use's", or "Block's, Alt attack's and Aim's".
fn owners(rows: &[&KeyRow]) -> String {
    listed(rows.iter().map(|row| format!("{}'s", row.label)).collect())
}

/// The actions of `rows` by name, as the clash message lists them: "Use",
/// or "Block, Alt attack and Aim".
fn names(rows: &[&KeyRow]) -> String {
    listed(rows.iter().map(|row| row.label.clone()).collect())
}

/// `names` joined as a sentence lists them: "a", "a and b", "a, b and c".
fn listed(names: Vec<String>) -> String {
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

impl Screen for KeyEntry {
    fn id(&self) -> ScreenId {
        ScreenId("key_entry")
    }

    /// KOTOR's message box (its own `optkeyentry` has no panel under it in
    /// TSL's art): what is bound, how, and what it is on now or whose the
    /// binding asked for is.
    fn layout(&self) -> &str {
        "confirm"
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let pad = self.device == Device::Pad;
        match control.tag.as_str() {
            "LB_MESSAGE" => {
                let points: &[&str] = if pad && self.action == PAD_MODIFIER {
                    &PRESS_PAD_MODIFIER
                } else if pad {
                    &PRESS_PAD
                } else {
                    &PRESS_KEY
                };
                // On a pad, the buttons are named by their pictures
                // (`pad_token`), and the message is a sentence a line.
                let name = |binding: &str| self.named(binding, vm);
                let how: Vec<String> = points
                    .iter()
                    .map(|point| {
                        let point = match (point.contains("{shift}"), pad) {
                            (true, true) if self.modifier.is_empty() => {
                                MODIFIER_UNBOUND_POINTS[usize::from(self.action != PAD_MODIFIER)]
                            }
                            _ => point,
                        };
                        let point = point
                            .replace("{shift}", &name(&self.modifier))
                            .replace("{menu}", &name(PAD_CANCEL))
                            .replace("{ls}", &name(UNBIND_STICKS[0]))
                            .replace("{rs}", &name(UNBIND_STICKS[1]));
                        format!("{BULLET}{point}")
                    })
                    .collect();
                let waiting = self.pending.as_ref().filter(|_| pad);
                let now = match (&self.clash, waiting) {
                    _ if pad && self.unbinding => format!(
                        "Keep holding {} and {} clicks to unbind.",
                        name(UNBIND_STICKS[0]),
                        name(UNBIND_STICKS[1])
                    ),
                    (_, Some(pending)) if pending.long => {
                        format!("Let go to bind {}.", name(&pending.binding()))
                    }
                    (_, Some(pending)) => format!(
                        "Let go now to bind {}. Keep holding to bind {}.",
                        name(&pending.chord),
                        name(&format!("{}{HOLD_SUFFIX}", pending.chord))
                    ),
                    (Some((binding, others)), None) => self.clash_message(binding, others, vm),
                    (None, None) if pad && self.pad_waits => {
                        let shown = name(&self.modifier);
                        format!(
                            "You are holding {shown}. Press another button for a chord. Let go to bind {shown} alone."
                        )
                    }
                    (None, None) => format!("{} {}", strings::NOW_ON, name(&self.current)),
                };
                let mut rows = vec![self.label.clone()];
                rows.extend(how);
                if pad {
                    rows.push(String::new());
                    rows.extend(sentences(&now));
                    button_paragraphs(&rows, vm)
                } else {
                    rows.push(String::new());
                    rows.push(now);
                    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
                    paragraphs(&rows)
                }
            }
            "BTN_OK" => ControlState {
                hidden: true,
                ..ControlState::default()
            },
            "BTN_CANCEL" => ControlState {
                text: Some(strings::bytes(strings::CANCEL)),
                ..ControlState::default()
            },
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        if tag == "BTN_CANCEL" {
            out.push(Intent::Close);
        }
    }

    fn first_focus(&self) -> Option<&str> {
        Some("BTN_CANCEL")
    }

    /// Room for its title, the instructions a line each, and what it binds now,
    /// each line centred as the message box has them.
    fn shape(&self, gui: &mut fmt_odyssey::gui::Gui) {
        super::message::taller(gui, ENTRY_GROW);
        // Wider by `ENTRY_WIDEN`, so that each point fits on one line.
        gui.extent.width += ENTRY_WIDEN;
        gui.extent.left -= ENTRY_WIDEN / 2;
        for control in &mut gui.controls {
            if control.tag == "LB_MESSAGE" {
                control.extent.width += ENTRY_WIDEN;
                if let Some(proto) = control.proto.as_deref_mut() {
                    proto.extent.width += ENTRY_WIDEN;
                }
                if let Some(bar) = control.scrollbar.as_deref_mut() {
                    bar.extent.left += ENTRY_WIDEN;
                }
            } else {
                control.extent.left += ENTRY_WIDEN / 2;
            }
        }
    }

    /// Every key or button pressed is the entry's (none presses the page's
    /// own buttons); one of the other device is let be. A modifier key
    /// pressed, or any key let go, is noted and passed on.
    fn raw(&mut self, key: &str, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let pad = key.strip_prefix(PAD_RAW);
        if key == "Escape" || (pad == Some(PAD_CANCEL) && !self.modifier_held) {
            out.push(Intent::Close);
            return true;
        }
        // On a pad's entry, both sticks' clicks held together for the hold
        // time unbind. While both are down, neither binds: the one pressed
        // first stops waiting, and their releases bind nothing.
        if self.device == Device::Pad {
            let stick = |prefix: &str| {
                key.strip_prefix(prefix)
                    .and_then(|key| key.strip_prefix(PAD_RAW))
                    .and_then(|button| UNBIND_STICKS.iter().position(|stick| *stick == button))
            };
            if let Some(index) = stick("") {
                self.sticks[index] = true;
            }
            if let Some(index) = stick(RELEASED_RAW) {
                self.sticks[index] = false;
            }
            if self.sticks == [true; 2] {
                self.unbinding = true;
                self.pending = None;
                if stick(HELD_RAW).is_some() {
                    let (key, value) = setting(self.device, &self.action, "");
                    out.push(Intent::Setting(key, value));
                    out.push(Intent::Close);
                }
                return true;
            }
            if self.unbinding {
                // Let go before the hold time: nothing is bound until both
                // are up again.
                self.unbinding = self.sticks.contains(&true);
                return true;
            }
        }
        // Backspace or Delete on the keyboard takes the binding away, so the
        // action has no key or button (`settings::UNBOUND`): for one the
        // player does not want, such as Lock-On, or the controller's chord
        // modifier.
        if matches!(key, "Backspace" | "Delete") {
            let (key, value) = setting(self.device, &self.action, "");
            out.push(Intent::Setting(key, value));
            out.push(Intent::Close);
            return true;
        }
        // A pad button held long only says how a pad button pressed binds.
        let held = key.starts_with(HELD_RAW);
        if held && self.device == Device::Keys {
            return false;
        }
        let made;
        let binding = match (self.device, pad) {
            (Device::Keys, None) => match self.chord(key) {
                Some(chord) => {
                    made = chord;
                    made.as_str()
                }
                // A modifier waiting, or a key let go: the frame's other
                // presses still come here (a click with Shift pressed in the
                // same frame).
                None => return false,
            },
            (Device::Pad, _) if pad.is_some() || held || key.starts_with(RELEASED_RAW) => {
                match self.pad_chord(key) {
                    Some(chord) => {
                        made = chord;
                        made.as_str()
                    }
                    // The modifier waiting, or a button let go that binds
                    // nothing.
                    None => return pad.is_some(),
                }
            }
            _ => return true,
        };
        if binding == self.current {
            out.push(Intent::Close);
            return true;
        }
        let others = self.others(binding, vm);
        // A binding other actions have is asked for twice. Once the entry
        // is asking, any other binding is asked for twice too, even a free
        // one, so a wrong first press is never confirmed by a different one.
        let asked = self.clash.as_ref().map(|(asked, _)| asked.as_str());
        if asked != Some(binding) && (!others.is_empty() || asked.is_some()) {
            self.clash = Some((binding.to_string(), others));
            return true;
        }
        for other in &others {
            let to = if self.refused_at_current(other, vm) {
                ""
            } else {
                self.current.as_str()
            };
            let (key, value) = setting(self.device, &other.action, to);
            out.push(Intent::Setting(key, value));
        }
        let (key, value) = setting(self.device, &self.action, binding);
        out.push(Intent::Setting(key, value));
        out.push(Intent::Close);
        true
    }
}

/// Words as a row shows them, with each `{Button}` (`{RightTrigger}`, or a
/// chord, `{LB+South}`) a `paint::BUTTON_MARK` where that button's picture
/// goes, and the pictures in order: a preset's label, or the key entry's
/// words on a pad.
pub fn button_words(label: &str, vm: &ViewModel) -> (Vec<u8>, Vec<String>) {
    let mut words = Vec::new();
    let mut buttons = Vec::new();
    let mut rest = label;
    while let Some((before, after)) = rest.split_once('{') {
        let Some((button, after)) = after.split_once('}') else {
            break;
        };
        words.extend(strings::bytes(before));
        words.push(crate::paint::BUTTON_MARK);
        buttons.push(crate::icons::pad_texture(&vm.pad_kind, button));
        rest = after;
    }
    words.extend(strings::bytes(rest));
    (words, buttons)
}

/// A pad binding as the key entry's words name it, for `button_words`: its
/// picture (`{LB+South}`), with "(hold)" after it when it is held, or a
/// dash when it is unbound.
fn pad_token(binding: &str) -> String {
    if let Some(button) = binding.strip_prefix(UNBOUND_MODIFIER_PREFIX) {
        return format!("{UNBOUND_MODIFIER_WORDS} {}", pad_token(button));
    }
    if binding.is_empty() {
        return strings::UNBOUND.to_string();
    }
    match binding.strip_suffix(HOLD_SUFFIX) {
        Some(clicked) => format!("{{{clicked}}} {HELD_WORD}"),
        None => format!("{{{binding}}}"),
    }
}

/// A message as the key entry shows it: each of its sentences on a line of
/// its own, so that no line wraps and its pictures stay in place.
fn sentences(message: &str) -> Vec<String> {
    message
        .split_inclusive(". ")
        .map(|sentence| sentence.trim().to_string())
        .filter(|sentence| !sentence.is_empty())
        .collect()
}

/// The words of the key entry's message box on a pad, a line a row, with
/// the pictures of the buttons they name (`button_words`).
fn button_paragraphs(lines: &[String], vm: &ViewModel) -> ControlState {
    ControlState {
        list: Some(ListView {
            rows: lines
                .iter()
                .enumerate()
                .map(|(index, line)| {
                    let (text, buttons) = button_words(line, vm);
                    // The first line, the action being bound, underlined; the
                    // points at the left.
                    Row {
                        text,
                        buttons,
                        underline: index == 0,
                        left: line.starts_with(BULLET),
                        ..Row::default()
                    }
                })
                .collect(),
            fit: true,
            ..ListView::default()
        }),
        ..ControlState::default()
    }
}

/// The box that asks whether to leave the key mapping without saving.
pub const DISCARD: &str = "keymap_discard";

/// The bindings to put back, as `Discard` is opened for them: a binding a
/// line, its key and value a tab apart.
fn discard_words(before: &[(String, String)]) -> String {
    before
        .iter()
        .map(|(key, value)| format!("{key}\t{value}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The question over the key mapping when Cancel or Back leaves it with a
/// binding changed (`KeyMapping::back`). Yes puts the bindings back as the
/// page opened with them and closes both. No, or Back, closes the question
/// and stays on the page.
pub struct Discard {
    before: Vec<(String, String)>,
    asked: super::message::Message,
}

impl Discard {
    pub fn new(words: &str) -> Discard {
        let before = words
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        Discard {
            before,
            asked: super::message::Message::new(strings::KEYS_DISCARD_ASK),
        }
    }
}

impl Screen for Discard {
    fn id(&self) -> ScreenId {
        ScreenId(DISCARD)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let words = |words: &str| ControlState {
            text: Some(strings::bytes(words)),
            ..ControlState::default()
        };
        match control.tag.as_str() {
            "BTN_OK" => words(strings::YES),
            "BTN_CANCEL" => words(strings::NO),
            _ => self.asked.state(control, vm),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        match tag {
            "BTN_OK" => {
                out.push(Intent::Close);
                out.extend(restored(&self.before));
                out.push(Intent::Close);
            }
            "BTN_CANCEL" => out.push(Intent::Close),
            _ => {}
        }
    }

    /// No is focused first, so that a stray press keeps the changes.
    fn first_focus(&self) -> Option<&str> {
        Some("BTN_CANCEL")
    }

    fn fit_drawn(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        self.asked.fit_drawn(gui, textures, source);
    }
}
