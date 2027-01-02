//! Mouse and Keyboard (`kjk:mouse_keyboard`, KOTOR's `optkeymapping` with
//! two tabs). Its Bindings tab lists every action and its key or mouse
//! button, under section headings (`SECTIONS`). Its Settings tab has the
//! mouse's settings, the rows of KOTOR's Mouse Settings page (`optmouse`).
//! The same screen on a pad's buttons
//! alone is the Bindings tab of the controller menu (`pad_menu`,
//! `KeyMapping::pad`), where the layout's three filters are the menu's
//! tabs, with its bindings under the same headings. Activating a binding
//! asks for its new key or button
//! (`optkeyentry`). On Mouse and Keyboard every edit is kept as it is
//! made, as on the controller's tabs. Its row of buttons is Back, Default
//! and Discard changes, with no presets: Discard changes puts back at once
//! what the page had when it opened (both devices, and the mouse's
//! settings), Default restores the shown tab's own, and Back leaves with
//! nothing asked.
//!
//! A binding another action has is not taken from it silently: the entry
//! says whose it is, and the same key again swaps the two (the other takes
//! this one's old binding), as the accessibility guidelines ask of a
//! remapping (XAG 107). Actions that share a binding by design (`shares`)
//! keep sharing.

use fmt_odyssey::gui::Control;

use super::section_filter;
use crate::components::pad_diagram::WHEEL_COLOUR;
use crate::intent::Intent;
use crate::paint::{ControlState, ListView, Row};
use crate::screen::{ListMode, Screen, ScreenId};
use crate::strings;
use crate::vm::{KeyRow, ViewModel};

/// The most buttons one controller action may be on: a row of the
/// Bindings list names each. The chord modifier has one.
pub const MAX_BUTTONS: usize = 3;
/// The words after a row's buttons that add one.
pub const ADD_WORDS: &str = "+ Add";
/// How the Commas rows name a long hold's button (`LONG_HOLD`), in place
/// of `HELD_WORD`: [LB+Start] "(long hold)".
pub const LONG_HELD_WORD: &str = "(long hold)";
/// The hint on a button the "Guns" view has from Any weapon, where
/// `{x}` is the switch's button as the pad in use names it
/// (`inherited_hint`): X on an Xbox pad, Square on a PlayStation's.
pub const INHERITED_HINT: &str = "Set under Any weapon. {x} switches to it.";

/// `INHERITED_HINT` with the pad's own name for the switch's button.
pub fn inherited_hint(vm: &ViewModel) -> String {
    let x = (vm.pad_names.iter())
        .find(|(button, _)| button == SWITCH_BUTTON)
        .map_or("X", |(_, shown)| shown.as_str());
    let [any, _] = super::control_sets::weapon_words(vm);
    INHERITED_HINT.replace("{x}", x).replace(ALL_WEAPONS, &any)
}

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
pub const PAD_SHIFT: &str = "LeftTrigger";
/// The stand-in for a modifier that the action bar's second set of slots
/// (5 to 8) names in its chords (`SecondSet+South`): Second set's own
/// chord (`SECOND_SET`), wherever it is bound (`second_set_chord`).
pub const SECOND_SET_NAME: &str = "SecondSet";
/// The action of that chord, by its settings name.
pub const SECOND_SET: &str = "second_set";
/// Second set's name in the Bindings list, which a slot of the second set
/// shows for its chord while Second set is unbound (`chord_name`).
const SECOND_SET_LABEL: &str = "Action bar second set";
/// The buttons the second set's slots are on (`SecondSet+South`): the face
/// buttons.
const SET_BUTTONS: [&str; 4] = ["South", "East", "West", "North"];

/// The entry's instructions while a pad binds, a bullet point each.
/// `{shift}`, `{menu}`, `{ls}` and `{rs}` are the pad's names for the
/// configured modifier button, Start and the sticks' clicks.
const PRESS_PAD: [&str; 5] = [
    "Tap a button to bind a tap.",
    "Hold a button to bind a hold.",
    "Hold {shift} with a button for a chord.",
    "Hold {ls} + {rs} to unbind.",
    "{menu} cancels.",
];
/// `PRESS_PAD` for Second set (`SECOND_SET`): its slots are on A, B, X and
/// Y with it held, so a face button pressed binds nothing (a slot there
/// could never be pressed, "LB+A+A"), as the Layout tab's picker never
/// offers it there (`pad_presets::picks_on`). `{faces}` names them.
const PRESS_PAD_SET: [&str; 6] = [
    "Tap a button to bind a tap.",
    "Hold a button to bind a hold.",
    "Hold {shift} with a button for a chord.",
    "You cannot use {faces}, because they are slots 5 to 8.",
    "Hold {ls} + {rs} to unbind.",
    "{menu} cancels.",
];
/// `PRESS_PAD` for an action whose hold is a long one (`LONG_HOLD`).
const PRESS_PAD_LONG: [&str; 5] = [
    "Tap a button to bind a tap.",
    "Hold a button to bind a long hold.",
    "Hold {shift} with a button for a chord.",
    "Hold {ls} + {rs} to unbind.",
    "{menu} cancels.",
];
/// The two buttons whose hold together unbinds on a pad's entry: the
/// sticks' clicks. Neither is likely wanted in a chord with the other.
pub const UNBIND_STICKS: [&str; 2] = ["LeftThumb", "RightThumb"];
/// The entry's instructions while choosing the controller's chord modifier,
/// with what sets it apart from every other button. It binds as it goes
/// down, with no click or hold of its own, and the new button trades
/// bindings with the old one (`{shift}`, `settings::migrate_pad_modifier`).
/// It cannot be unbound (`KeyEntry::unbinds`).
const PRESS_PAD_MODIFIER: [&str; 4] = [
    "Press a button to set it as the chord modifier.",
    "Hold it with another button for chords.",
    "It trades bindings with {shift}.",
    "{menu} cancels.",
];
/// The point in place of the one naming `{shift}` while the chord modifier
/// is unbound. The modifier's own entry has none.
const MODIFIER_UNBOUND_POINT: &str = "The chord modifier is unbound, so no chords.";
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

/// The controller's bindings as the Bindings tab shows and edits them: the
/// preset's whose page the Layout tab shows (`browsed`), else the bindings
/// in use. The two tabs show one preset, and edit it alike.
pub fn pad_rows(vm: &ViewModel) -> &[KeyRow] {
    browsed(vm)
        .and_then(|preset| stored_rows(vm, preset))
        .unwrap_or(&vm.pad_keys)
}

/// The rows a preset holds as it is saved: a built-in one's, or a saved
/// custom one's. None for an empty slot or a name of no preset.
pub(super) fn stored_rows<'a>(vm: &'a ViewModel, preset: &str) -> Option<&'a [KeyRow]> {
    if preset == PAD_YOURS {
        return vm.pad_yours.as_ref().map(|(_, rows)| rows.as_slice());
    }
    if let Some(number) = custom_number(preset) {
        return (custom_saved(vm, number))
            .then(|| vm.pad_customs.get(number - 1).map(Vec::as_slice))
            .flatten();
    }
    (vm.pad_presets.iter())
        .find(|(name, _)| name == preset)
        .map(|(_, rows)| rows.as_slice())
}

/// The preset in use, where the bindings match one.
fn in_use(vm: &ViewModel) -> Option<&str> {
    if !vm.pad_preset.is_empty() {
        return Some(&vm.pad_preset);
    }
    vm.pad_matched.first().map(String::as_str)
}

/// The preset whose page the Layout tab shows (`PAD_PAGE`), where it is
/// another than the one whose bindings the Bindings tab would show (the
/// preset in use, or the Custom bindings in use): the Bindings tab shows
/// its bindings, with Apply. The Custom bindings kept aside are one.
pub(super) fn browsed(vm: &ViewModel) -> Option<&str> {
    let page = vm.pad_page.as_str();
    let own = in_use(vm).unwrap_or(PAD_YOURS);
    (!page.is_empty()
        && page != own
        && !vm.pad_matched.iter().any(|name| name == page)
        && stored_rows(vm, page).is_some_and(|rows| !rows.is_empty()))
    .then_some(page)
}

/// The preset the bindings the Bindings tab shows are compared with: the
/// one whose page the Layout tab shows (`browsed`), else the one in use,
/// else on the modified page the one they came from.
fn compared(vm: &ViewModel) -> &str {
    match browsed(vm) {
        Some(PAD_YOURS) => vm.pad_yours.as_ref().map_or(PAD_YOURS, |(base, _)| base),
        Some(page) => page,
        None => in_use(vm).unwrap_or(&vm.pad_base),
    }
}

/// What the Bindings tab's row of `action` bound to `key` (every button it
/// is on, `keys_value`) is drawn in: the accent colour where it differs
/// from its preset as saved (on the modified page, a change since its
/// preset), the presets' colour where it differs from Default's, as the
/// Layout tab's drawing colours its callouts.
fn pad_row_tint(vm: &ViewModel, action: &str, key: &str) -> Option<[f32; 3]> {
    let own = compared(vm);
    let bound = |rows: &[KeyRow]| {
        (rows.iter())
            .find(|row| row.action == action && !row.also)
            .map(|row| keys_value(&row_keys(row)))
    };
    let saved = stored_rows(vm, own).and_then(bound);
    let default = stored_rows(vm, PAD_PRESETS[0].0).and_then(bound);
    if saved.is_some() && saved.as_deref() != Some(key) {
        Some(crate::paint::accent())
    } else if default.is_some() && default.as_deref() != Some(key) {
        Some(super::pad_presets::preset_tint(vm))
    } else {
        None
    }
}

/// What sets `changes` to the controller's bindings: every edit is made
/// to the bindings in use at once, and nothing waits for a save. An edit
/// on another preset's page (`browsed`) applies that preset first, so that
/// the edit starts from it. Custom bindings the edit would lose, in use or
/// kept aside, are asked about first (`pad_presets::ask_replace_yours`), and
/// the answer makes the edit.
pub(super) fn pad_changes(vm: &ViewModel, changes: Vec<(String, String)>) -> Vec<Intent> {
    pad_changes_on(vm, browsed(vm), changes)
}

/// `pad_changes`, on the page of the preset `page`, where that is not the
/// one in use.
pub(super) fn pad_changes_on(
    vm: &ViewModel,
    page: Option<&str>,
    changes: Vec<(String, String)>,
) -> Vec<Intent> {
    let mut out = Vec::new();
    // New Custom bindings would replace the ones kept aside, or the ones in
    // use, which another preset applied keeps aside: asked first
    // (`pad_presets::ask_replace_yours`), with the edit made after.
    let moves = page.is_some() && super::pad_presets::yours_live(vm);
    if (vm.pad_yours.is_some() || moves) && page != Some(PAD_YOURS) {
        out.push(super::pad_presets::ask_replace_yours(page, &changes));
        return out;
    }
    if let Some(page) = page
        && !super::pad_presets::apply_preset(vm, page, &mut out)
    {
        return out;
    }
    out.extend((changes.into_iter()).map(|(key, value)| Intent::Setting(key, value)));
    out
}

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
            Device::Pad => pad_rows(vm),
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

/// What the screen shows: the keyboard's and the mouse's bindings, the
/// mouse's settings (the two tabs of Mouse and Keyboard), or the
/// controller's bindings (the controller menu's Bindings tab).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Keys,
    Mouse,
    Pad,
}

impl Tab {
    /// The control the focus starts on.
    fn first(self) -> &'static str {
        match self {
            Tab::Mouse => "SLI_MOUSESEN",
            Tab::Keys | Tab::Pad => "LST_EventList",
        }
    }
}

pub struct KeyMapping {
    /// The button just pressed, whose picture lights (`Screen::pushed`).
    pushed: super::section_filter::Pressed<&'static str>,
    tab: Tab,
    /// The switch to the "Guns" bindings (`GunSwitch`).
    gun: GunSwitch,
    /// The switch's picture of X while a pad plays, as the switch is
    /// measured (`fit_drawn`).
    switch_badge: Option<String>,
    /// The one the line of boxes was last placed with: a pad taken up while
    /// the page is open makes the switch wider.
    switch_placed: Option<String>,
    /// The words of the switch's two sides (`control_sets::weapon_words`), and
    /// those it was last placed with.
    weapons: [String; 2],
    weapons_placed: [String; 2],
    /// The names' shorter wordings (`control_sets::shorter`).
    shorter: Vec<(String, Vec<String>)>,
    /// The switch as it fits (`fit_drawn`).
    switch_fit: Option<SwitchFit>,
    /// A save's note and the light of Save, as the Layout tab has them
    /// (`pad_presets::SavedNote`).
    saved_note: super::pad_presets::SavedNote,
    /// The buttons of the row after Back and their weights, as the Layout
    /// tab has them for its page (`pad_presets::Foot::wanted`), as of this
    /// frame and as the row was last placed for them.
    foot: Vec<(&'static str, i32)>,
    foot_placed: Vec<(&'static str, i32)>,
    /// The row's buttons with their weights and shortest words, as it is
    /// fitted at the size it is drawn (`pad_presets::fit_foot`), as of this
    /// frame and as last fitted.
    foot_fit: Vec<super::pad_presets::FootFit>,
    foot_fitted: Vec<super::pad_presets::FootFit>,
    /// The tab shown when the lists were last asked (`lists_anew`).
    listed: Tab,
    /// Each binding's setting when the page opened (`key.jump` = `Space`),
    /// and on Mouse and Keyboard each of the mouse's settings too.
    before: Vec<(String, String)>,
    /// The set of controls whose bindings `before` has
    /// (`PAD_SET_LIVE`), and the others' looked at since the page opened: the
    /// changes since are each set's own.
    before_of: String,
    before_others: std::collections::BTreeMap<String, Vec<(String, String)>>,
    /// On Mouse and Keyboard, the shown tab's settings are the defaults
    /// already (its keys, or its mouse settings): Default is greyed. As of
    /// this frame's view.
    at_default: bool,
    /// Whether any of them differs from `before`, as of this frame's view
    /// (`window`).
    changed: bool,
    /// The control with the focus, which the Settings tab's help tells.
    focus: Option<String>,
    /// The control a tab just opened sends the focus to (`focus_to`).
    sent: Option<&'static str>,
    /// The controller's list's section filter (`section_filter`).
    filter: section_filter::Filter,
    /// View was pressed (`Key::Third`): the presets' dropdown opens at the
    /// next `cursor_to`.
    presets_due: bool,
    /// The pad's Y went down on this tab: its letting go opens or closes
    /// the section filter (`raw`).
    y_down: bool,
    /// The presets' dropdown under the "Using:" line, which A or a click
    /// on its box opens; a preset picked there is applied.
    presets: section_filter::Dropdown,
    /// The switch of sets of controls in the title bar (`control_sets`), on
    /// the lists of bindings, not Mouse and Keyboard's Settings tab.
    sets: super::control_sets::SetSwitch,
    /// Mouse and Keyboard just opened: its switch starts on the mode in
    /// force, whatever the controller menu last showed (`advance`).
    fresh: bool,
    /// The presets' dropdown's rows' words, as of this frame's view.
    presets_words: Vec<Vec<u8>>,
    /// The rows the presets' dropdown was last fitted to (`fit_drawn`): the
    /// layout is shaped again when they change.
    presets_placed: Vec<Vec<u8>>,
    /// How many sections the filter's dropdown has room for, as `shape`
    /// last made it.
    drop_rows: std::sync::atomic::AtomicUsize,
    /// How many sections the list has, as of this frame's view: the
    /// dropdown is shaped again when it changes.
    section_count: usize,
    /// The words at the list's top, the preset matched, as of this
    /// frame's view.
    matches: String,
    /// The line's longest words, which it keeps room for (`fit_drawn`), and as the layout was last fitted for them.
    matches_room: String,
    matches_placed: String,
    /// The presets box's words as last fitted left of its arrow and View's
    /// button (`fit_drawn`), and the line they were fitted for: its first
    /// form that fits, down to the preset's name cut (`cut_names`).
    box_words: Vec<u8>,
    box_for: String,
    /// Each section's name, for the filter's room (`fit_drawn`).
    section_names: Vec<String>,
    /// The filter names its section alone, as "Preset: " and a long
    /// preset's name leave it too little room (`fit_drawn`).
    filter_labels: Vec<Vec<u8>>,
    /// The dropdown's words, cut to its rows (`section_filter::drop_labels`).
    drop_labels: Vec<Vec<u8>>,
    /// The row of the controller's list the cursor is on (none yet: the
    /// first binding's), and the button of its binding the cursor is on,
    /// "+ Add" after them included.
    at_row: Option<usize>,
    at_cell: usize,
    /// The action the list is to put its cursor on, shown from the Layout
    /// tab (`pad_menu::show`), until it has (`cursor_to`).
    show: Option<String>,
}

/// The line at the controller's list's top that names the preset the
/// bindings match. It stays as the list scrolls, with the section filter
/// at its right (`add_filter`).
const MATCHES: &str = "LST_MATCHES";
/// The box round the "Using:" line, which says it drops down, as the
/// section box does: framed, with an arrow at its right. Left from the
/// list's first button reaches it, and A or a click opens its dropdown,
/// which lists the presets; the one picked is applied
/// (`pad_presets::apply_row`). Right takes the cursor back to the row it
/// came from.
const PRESETS_BOX: &str = "LST_MATCHES_BOX";
const PRESETS: &str = "LST_BIND_PRESETS";
const PRESETS_FILL: &str = "LBL_BIND_PRESETS_FILL";
const PRESETS_PARTS: section_filter::Parts = section_filter::Parts {
    boxed: PRESETS_BOX,
    drop: PRESETS,
    fill: PRESETS_FILL,
    foot: section_filter::FOOT_ROOM,
};
/// Layout pixels the "Using:" box reaches out left of its words.
const PRESETS_INSET: i32 = 6;
/// A's hint on the "Using:" box.
const PRESETS_HINT: &str = "Presets";
/// What the presets' box's words start with where they fit: the box
/// says what it is beside the gun switch, whose words are a view.
pub const PRESET_LABEL: &str = "Preset: ";
/// The switch to the "Guns" bindings, on the line at the list's top
/// (`GunSwitch`).
pub const GUN_SWITCH: &str = "LST_GUN_SWITCH";
/// The list's frame, drawn apart from it while the line stands at its
/// top.
const FRAME: &str = "LBL_LIST_FRAME";

/// Each of `device`'s bindings' settings in `vm`, in the rows' order: the
/// bindings in use, not edits that wait for Save.
fn bindings(device: Device, vm: &ViewModel) -> Vec<(String, String)> {
    let rows = match device {
        Device::Keys => &vm.keys,
        Device::Pad => &vm.pad_keys,
    };
    rows.iter()
        .filter(|row| !row.action.is_empty())
        .flat_map(|row| {
            // A controller binding's "Guns" binding beside it, where it has
            // one apart.
            let apart = row.gun.is_some() || row.gun_key.is_some();
            let gun = (device == Device::Pad && gunned(row) && apart).then(|| {
                let (key, _) = layer_setting(device, true, &row.action, "");
                (key, gun_value(row))
            });
            // Every button the controller's action is on, joined
            // (`keys_value`); the chord modifier's as it is kept.
            let key = if device == Device::Pad && row.action != PAD_MODIFIER {
                keys_value(&row_keys(row))
            } else {
                row.key.clone()
            };
            std::iter::once(setting(device, &row.action, &key)).chain(gun)
        })
        .collect()
}

/// The settings that put the bindings back to `before`.
fn restored(before: &[(String, String)]) -> Vec<Intent> {
    (before.iter())
        .map(|(key, value)| Intent::Setting(key.clone(), value.clone()))
        .collect()
}

impl KeyMapping {
    /// Mouse and Keyboard, on its Bindings tab: the keyboard's and the
    /// mouse's bindings.
    pub fn new(vm: &ViewModel) -> KeyMapping {
        KeyMapping::on(Tab::Keys, vm)
    }

    /// Mouse and Keyboard on its Settings tab: the mouse's settings.
    pub fn mouse(vm: &ViewModel) -> KeyMapping {
        KeyMapping::on(Tab::Mouse, vm)
    }

    fn on(tab: Tab, vm: &ViewModel) -> KeyMapping {
        KeyMapping {
            tab,
            listed: tab,
            before: kept(tab, vm),
            before_of: live_set(vm),
            before_others: std::collections::BTreeMap::new(),
            changed: false,
            at_default: false,
            focus: None,
            sent: None,
            filter: section_filter::Filter::default(),
            presets_due: false,
            y_down: false,
            presets: section_filter::Dropdown::default(),
            sets: if tab == Tab::Pad {
                super::control_sets::SetSwitch::default()
            } else {
                super::control_sets::SetSwitch::of_keys()
            },
            fresh: tab != Tab::Pad && !vm.pad_set_view.is_empty(),
            presets_words: Vec::new(),
            presets_placed: Vec::new(),
            drop_rows: std::sync::atomic::AtomicUsize::new(0),
            section_count: 0,
            matches: String::new(),
            matches_room: String::new(),
            matches_placed: String::new(),
            box_words: Vec::new(),
            box_for: String::new(),
            section_names: Vec::new(),
            filter_labels: Vec::new(),
            drop_labels: Vec::new(),
            gun: GunSwitch::new(vm),
            switch_badge: None,
            switch_placed: None,
            weapons: [ALL_WEAPONS, WITH_GUNS].map(String::from),
            weapons_placed: [ALL_WEAPONS, WITH_GUNS].map(String::from),
            shorter: super::control_sets::shorter(vm).to_vec(),
            switch_fit: None,
            saved_note: super::pad_presets::SavedNote::new(vm),
            foot: Vec::new(),
            foot_placed: Vec::new(),
            foot_fit: Vec::new(),
            foot_fitted: Vec::new(),
            pushed: super::section_filter::Pressed::default(),
            at_row: None,
            at_cell: 0,
            show: None,
        }
    }

    /// The list with "(Default: LT)" right after the name of the cursor's
    /// action, where the mode's Default preset has it otherwise (Mouse and
    /// Keyboard's too).
    /// In the "Guns" view (`shown`), Default's with a gun.
    fn with_default(
        &self,
        mut state: ControlState,
        (vm, shown): (&ViewModel, &ViewModel),
    ) -> ControlState {
        let pad = self.of_pad();
        let Some(at) = self.cursor_row(vm) else {
            return state;
        };
        let lines = self.lines(shown);
        let Some(Line::Binding(own)) = lines.get(at) else {
            return state;
        };
        let now = if pad {
            keys_value(&row_keys(own))
        } else {
            bound_key(own).to_string()
        };
        let Some(default) = default_otherwise(shown, (pad, false), &own.action, &now) else {
            return state;
        };
        let row = (state.list.as_mut()).and_then(|list| list.rows.get_mut(at));
        let Some(row) = row else {
            return state;
        };
        let key = if default == UNBOUND_KEY {
            default
        } else {
            super::control_sets::aside_keys(vm, !pad, &default)
        };
        let words = pictured_aside(
            Row {
                aside: vec![strings::bytes(&DEFAULT_ASIDE.replace("{key}", &key))],
                ..Row::default()
            },
            vm,
        );
        row.beside = words
            .aside
            .into_iter()
            .next()
            .map(|own| crate::paint::Beside {
                words: own,
                buttons: words.aside_buttons,
                tint: Some(super::pad_presets::preset_tint(vm)),
            });
        state
    }

    /// The controller's list's row of the cursor (`at_row`): the first
    /// binding's until the cursor moves.
    fn cursor_row(&self, vm: &ViewModel) -> Option<usize> {
        self.at_row
            .or_else(|| (self.lines(vm).iter()).position(|line| matches!(line, Line::Binding(_))))
    }

    /// The buttons of row `index` of the controller's list as its boxes
    /// show them, in the view shown (`shown_vm`), with whether each is one
    /// the "Guns" view has from Any weapon, and how many it may
    /// have. None for a row of no binding.
    fn boxes_of(&self, index: usize, vm: &ViewModel) -> Option<(Vec<(String, bool)>, usize)> {
        self.shown_lines(vm, |lines| match lines.get(index) {
            Some(Line::Binding(row)) => self.boxes_for(row, vm),
            _ => None,
        })
    }

    /// `with` given the list's lines in the view shown (`shown_vm`). The
    /// "Guns" view's are made from the rows alone: the hint bar asks
    /// for them each frame (`box_hint`, `layout_target`), and the whole
    /// view model is not copied for that.
    fn shown_lines<R>(&self, vm: &ViewModel, with: impl FnOnce(&[Line<'_>]) -> R) -> R {
        if self.tab != Tab::Mouse && vm.gun_view && !vm.gun_layer {
            let rows = gun_rows(self.device().rows(vm));
            with(&self.lines_of(&rows, vm))
        } else {
            with(&self.lines(vm))
        }
    }

    /// `boxes_of` for `row`, a row of the list in the view shown, which the
    /// list's own drawing has already (`list_state`): the view is made once
    /// for the whole list, not again for each of its rows.
    fn boxes_for(&self, row: &KeyRow, vm: &ViewModel) -> Option<(Vec<(String, bool)>, usize)> {
        if row.action.is_empty() {
            return None;
        }
        let gun = vm.gun_view && self.of_pad();
        // The Any weapon row the list shows, with its edits not yet saved
        // (`pad_rows`), not the bindings in use: a button is inherited
        // where that row has it.
        let base: Vec<&str> = (pad_rows(vm).iter())
            .find(|own| own.action == row.action && !own.also)
            .map_or_else(Vec::new, row_keys);
        let keys = (row_keys(row).into_iter())
            .map(|key| (key.to_string(), gun && base.contains(&key)))
            .collect();
        Some((keys, row_cap(row, Device::Pad)))
    }

    /// The box of row `index` the cursor is on (`at_cell`): one of its
    /// buttons, or its `+`. None on a button the "Guns" view has
    /// from Any weapon: it is set there.
    fn box_at(&self, index: usize, vm: &ViewModel) -> Option<At> {
        let (keys, cap) = self.boxes_of(index, vm)?;
        let count = keys.len() + usize::from(keys.len() < cap);
        let cell = self.at_cell.min(count.saturating_sub(1));
        match keys.get(cell) {
            Some((_, true)) => None,
            Some(_) => Some(At::Box(cell)),
            None => Some(At::Add),
        }
    }

    /// What the hint bar says on the list's button the cursor is on: on a
    /// button the "Guns" view has from Any weapon, where it is set
    /// and that X switches there; on "+ Add", that it adds a button.
    fn box_hint(&self, vm: &ViewModel) -> Option<String> {
        let index = self.cursor_row(vm)?;
        let (keys, cap) = self.boxes_of(index, vm)?;
        let count = keys.len() + usize::from(keys.len() < cap);
        let cell = self.at_cell.min(count.saturating_sub(1));
        let gun = vm.gun_view;
        match keys.get(cell) {
            Some((_, true)) => Some(inherited_hint(vm)),
            Some(_) => None,
            None if gun => Some(super::bind_more::add_gun_button(vm)),
            None => Some(super::bind_more::ADD_BUTTON.to_string()),
        }
    }

    /// `shown_row`, the controller's list's row `index` of `bound`, with
    /// its buttons in words joined with commas ("D-pad down, RS"), and
    /// "+ Add" after them on the cursor's row. In the "Guns" view the
    /// buttons it has from Any weapon are faded and its gun ones in the
    /// gun's colour. `cursor` is the row of the cursor (`cursor_row`), found
    /// once for the whole list.
    fn dup_row(
        &self,
        mut shown_row: Row,
        bound: Option<&KeyRow>,
        (index, cursor): (usize, Option<usize>),
        gun: bool,
        vm: &ViewModel,
    ) -> Row {
        let Some(row) = bound else {
            return shown_row;
        };
        if !self.of_pad() || row.action.is_empty() {
            return shown_row;
        }
        let keys = row_keys(row);
        // The alternate attack where Aim covers it with a gun shows Aim's,
        // faded, as its own buttons are.
        if gun && row.action == AIM_ALSO.0 && keys.is_empty() {
            if let Some(aim) = (self.device().rows(vm).iter())
                    .find(|other| other.action == AIM_ALSO.1 && !other.also)
                    // Aim's button with a gun: its first "Guns" one, else
                    // its own.
                    .and_then(|aim| {
                        (aim.gun_key.as_deref())
                            .and_then(|keys| keys.split(',').next())
                            .filter(|key| !key.is_empty())
                            .or(Some(bound_key(aim)))
                            .filter(|key| !key.is_empty())
                            .map(str::to_string)
                    })
            {
                let (words, badge) = comma_shown(AIM_ALSO.1, &aim, vm);
                shown_row.boxes = vec![crate::paint::BindBox {
                    words,
                    badge,
                    faded: true,
                    ..crate::paint::BindBox::default()
                }];
                shown_row.commas = true;
            }
            return shown_row;
        }
        let Some((keys, cap)) = self.boxes_for(row, vm) else {
            return shown_row;
        };
        let selected = cursor == Some(index);
        let count = keys.len() + usize::from(keys.len() < cap);
        let cell = self.at_cell.min(count.saturating_sub(1));
        let gold = shown_row
            .tint
            .filter(|tint| *tint == crate::paint::accent());
        let gun_colour = gun.then(|| gold.unwrap_or_else(|| gun_tint(vm)));
        let mut boxes: Vec<crate::paint::BindBox> = (keys.iter().enumerate())
            .map(|(at, (key, inherited))| {
                // A chord's buttons as one picture ("[LB][RB]"), as the
                // commas name them: a box has no room for "With LB:" in
                // words, which a small window cut to "With".
                let (words, badge) = comma_shown(&row.action, key, vm);
                crate::paint::BindBox {
                    words,
                    badge,
                    tint: if *inherited { None } else { gun_colour },
                    faded: *inherited,
                    chosen: selected && cell == at,
                    adds: false,
                }
            })
            .collect();
        if selected && keys.len() < cap {
            boxes.push(crate::paint::BindBox {
                words: Some(strings::bytes(ADD_WORDS)),
                tint: gun_colour,
                chosen: cell == keys.len(),
                adds: true,
                ..crate::paint::BindBox::default()
            });
        }
        shown_row.boxes = boxes;
        shown_row.boxes_open = selected;
        shown_row.commas = true;
        shown_row
    }

    /// The sections of the controller's list, for its filter. Mouse and
    /// Keyboard has none.
    fn sections(&self, vm: &ViewModel) -> Vec<section_filter::Section> {
        if !self.of_pad() {
            return Vec::new();
        }
        section_filter::sections(self.lines(vm).into_iter().map(|line| match line {
            Line::Heading(words) => Some(words),
            _ => None,
        }))
    }

    /// The Bindings tab of the controller menu (`pad_menu`): the
    /// controller's bindings alone.
    pub fn pad(vm: &ViewModel) -> KeyMapping {
        KeyMapping::on(Tab::Pad, vm)
    }

    /// The controller's Bindings tab with its cursor on the row of the
    /// action `show` names, shown from the Layout tab (`pad_menu::show`),
    /// or as it opens by itself with none.
    pub fn pad_showing(vm: &ViewModel, show: Option<&str>) -> KeyMapping {
        let mut screen = KeyMapping::pad(vm);
        screen.show = show.map(str::to_string);
        screen
    }

    /// What the Layout tab shows for the list's row `index`
    /// (`pad_menu::show`): its action and the button whose callout lights,
    /// `next_feat:RightThumb`. The button is the one of the box the cursor
    /// is on, or on its `+` the first, in the view shown ("Guns" or
    /// not). None on a heading or a row of no binding.
    fn layout_target(&self, index: usize, vm: &ViewModel) -> Option<String> {
        let (action, keys) = self.shown_lines(vm, |lines| match lines.get(index) {
            Some(Line::Binding(row)) => Some((row.action.clone(), self.boxes_for(row, vm)?.0)),
            _ => None,
        })?;
        let cell = if self.at_row == Some(index) {
            self.at_cell
        } else {
            0
        };
        let (key, _) = keys.get(cell).or(keys.first())?;
        // No callout has it where the mode of the set shown has its button.
        if super::control_sets::acts(vm).is_some_and(|acts| acts.idle(&action, key)) {
            return None;
        }
        let button = super::pad_presets::callout_button(key)?;
        // A slot of the second set (`SecondSet+South`) shows on its face
        // button's callout ("LB+RB: Slot 5"), which lights.
        let button = (button.strip_prefix(SECOND_SET_NAME))
            .and_then(|rest| rest.strip_prefix('+'))
            .unwrap_or(button);
        Some(format!("{action}:{button}"))
    }

    /// The Layout tab showing the action of the list's row `index`
    /// (`layout_target`), where it has a binding.
    fn show_on_layout(&self, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let Some(what) = self.layout_target(index, vm) else {
            return false;
        };
        out.extend(super::pad_menu::show(super::pad_menu::LAYOUT, &what));
        true
    }

    /// Shows `tab` of Mouse and Keyboard, with the focus on its first
    /// control, and remembers it for the next time the screen opens
    /// (`TAB_SETTING`).
    fn open_tab(&mut self, tab: Tab, out: &mut Vec<Intent>) {
        if self.tab != tab {
            self.tab = tab;
            // The Settings tab has no mode switch: its dropdown left open
            // there would keep the focus from every control.
            self.sets.drop.close();
            self.sent = Some(tab.first());
            let screen = if tab == Tab::Mouse { MOUSE } else { NAME };
            out.push(Intent::Setting(TAB_SETTING.into(), screen.into()));
        }
    }

    /// Whether this is the controller menu's Bindings tab.
    fn of_pad(&self) -> bool {
        self.tab == Tab::Pad
    }

    fn device(&self) -> Device {
        match self.tab {
            Tab::Pad => Device::Pad,
            Tab::Keys | Tab::Mouse => Device::Keys,
        }
    }

    /// The list's lines, always in one order: a rebound or unbound action
    /// keeps its place. The controller's start with the preset the
    /// bindings match and a row for each custom preset's slot, which
    /// saves them there. Both
    /// devices' bindings follow under the same headings (`sectioned`). The
    /// Settings tab has no list.
    fn lines<'a>(&self, vm: &'a ViewModel) -> Vec<Line<'a>> {
        if self.tab == Tab::Mouse {
            return Vec::new();
        }
        self.lines_of(self.device().rows(vm), vm)
    }

    /// The lines of `rows`, the device's, as the set of controls shown has them.
    fn lines_of<'a>(&self, rows: &'a [KeyRow], vm: &'a ViewModel) -> Vec<Line<'a>> {
        let lines = sectioned(rows);
        // Without any set (the game told none), every binding, to be bound
        // before its mode is on.
        if vm.pad_sets.is_empty() {
            return lines;
        }
        let shows = if self.of_pad() {
            super::control_sets::shows
        } else {
            super::control_sets::shows_key
        };
        grouped(vm, only_shown(lines, |row| shows(vm, row)))
    }
}

/// `lines` in the sections of the set of controls shown (`PadSet::sections`):
/// each takes the controls it names, the game's own or the mode's, wherever
/// they were. A section of the game's has them first, before its own; any
/// other comes before the game's, after the chord modifier's. What a mode's
/// sections do not name stays under its name, before those.
pub(super) fn grouped<'a>(vm: &'a ViewModel, lines: Vec<Line<'a>>) -> Vec<Line<'a>> {
    let own = |row: &KeyRow| super::control_sets::of_mode(vm, row);
    let is = |row: &KeyRow, name: &str| {
        row.action == name
            || (own(row) && (row.action.strip_suffix(name)).is_some_and(|id| id.ends_with('.')))
    };
    let mut groups: Vec<(&str, Vec<&KeyRow>)> = Vec::new();
    for line in lines {
        match line {
            Line::Heading(words) => groups.push((words, Vec::new())),
            Line::Binding(row) => {
                if let Some((_, rows)) = groups.last_mut() {
                    rows.push(row);
                }
            }
        }
    }
    let mut new: Vec<(&str, Vec<&KeyRow>)> = Vec::new();
    let sections = super::control_sets::shown(vm).map_or(&[][..], |set| &set.sections);
    for (heading, controls) in sections {
        let found: Vec<&KeyRow> = (controls.iter())
            .filter_map(|name| {
                (groups.iter_mut()).find_map(|(_, rows)| {
                    let at = rows.iter().position(|row| is(row, name))?;
                    Some(rows.remove(at))
                })
            })
            .collect();
        if found.is_empty() {
            continue;
        }
        let there = (groups.iter_mut().chain(&mut new))
            .find(|(words, _)| words.eq_ignore_ascii_case(heading));
        match there {
            Some((_, rows)) => drop(rows.splice(0..0, found)),
            None => new.push((heading, found)),
        }
    }
    groups.retain(|(_, rows)| !rows.is_empty());
    let (mut first, rest): (Vec<_>, Vec<_>) =
        (groups.into_iter()).partition(|(_, rows)| rows.iter().all(|row| own(row)));
    first.extend(new);
    let (chords, rest): (Vec<_>, Vec<_>) =
        (rest.into_iter()).partition(|(words, _)| *words == SECTIONS[0].0);
    (chords.into_iter().chain(first).chain(rest))
        .flat_map(|(words, rows)| {
            std::iter::once(Line::Heading(words)).chain(rows.into_iter().map(Line::Binding))
        })
        .collect()
}

/// The controller's list in the set of controls shown: each heading with its
/// actions by their settings' names.
pub fn listed_groups(vm: &ViewModel) -> Vec<(String, Vec<String>)> {
    let shows = |row: &KeyRow| super::control_sets::shows(vm, row);
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for line in grouped(vm, only_shown(sectioned(&vm.pad_keys), shows)) {
        match line {
            Line::Heading(words) => groups.push((words.to_string(), Vec::new())),
            Line::Binding(row) => {
                if let Some((_, actions)) = groups.last_mut() {
                    actions.push(row.action.clone());
                }
            }
        }
    }
    groups
}

/// A line of the key mapping's list.
pub(super) enum Line<'a> {
    /// A section's heading (`SECTIONS`), or a mod's name over its bindings.
    Heading(&'a str),
    Binding(&'a KeyRow),
}

/// The sections of a list of bindings, in order: each one's heading and its
/// actions by their settings' names, in the order shown. The keyboard's list
/// and the controller's are both laid out from this one table (`sectioned`),
/// so the two always have the same headings in the same order. A section a
/// device has no action of is left out of its list: the keyboard has no
/// chord modifier, and the controller moves with its stick.
pub const SECTIONS: [(&str, &[&str]); 12] = [
    ("Chords", &[PAD_MODIFIER]),
    (
        "Movement",
        &[
            "forward",
            "backward",
            "left",
            "right",
            "jump",
            "crouch",
            "crouch_toggle",
            "walk",
            "stealth",
        ],
    ),
    (
        "Combat",
        &[
            "attack",
            "alt_attack",
            "aim",
            "block",
            "lock_on",
            "kick",
            "duel_alt_attack",
            "kata",
            "next_feat",
        ],
    ),
    // What the character holds, and how.
    (
        "Weapons",
        &[
            "saber_style",
            "next_form",
            "previous_form",
            "holster",
            "switch_weapons",
            "right_hand",
            "left_hand",
        ],
    ),
    // The wheel's button, then what acts only while it is open
    // (`WHEEL_ONLY`), under one heading, as the drawing's "Power wheel:"
    // lines name them.
    (
        WHEEL_SECTION,
        &[
            "wheel",
            WHEEL_ONLY[0],
            WHEEL_ONLY[1],
            WHEEL_ONLY[2],
            WHEEL_ONLY[3],
            WHEEL_ONLY[4],
            WHEEL_ONLY[5],
        ],
    ),
    // The bar's slots, then the item a step back and on while a slot is
    // held (`PICKING_ONLY`).
    (
        PICKING_SECTION,
        &[
            "bar_setup",
            "bar_1",
            "bar_2",
            "bar_3",
            "bar_4",
            SECOND_SET,
            "bar_5",
            "bar_6",
            "bar_7",
            "bar_8",
            "bar_9",
            "bar_10",
            PICKING_ONLY[0],
            PICKING_ONLY[1],
        ],
    ),
    (
        "Interaction",
        &[
            "use",
            "previous_interaction",
            "next_interaction",
            "security",
            "leave_talk",
        ],
    ),
    ("Party", &["leader", "solo"]),
    (
        "Camera",
        &[
            "view",
            "orbit",
            "free_look",
            "zoom_in",
            "zoom_out",
            "swap_shoulder",
            "photo_mode",
        ],
    ),
    (
        "Menus",
        &[
            "inventory",
            "equipment",
            "character",
            "abilities",
            "messages",
            "journal",
            "map",
            "party",
        ],
    ),
    (
        "Game",
        &[
            "break",
            "switch_combat_mode",
            "quick_save",
            "quick_load",
            "hide_interface",
            "screenshot",
            "report",
            "console",
        ],
    ),
    (
        "Co-op",
        &[
            "follow",
            "follow_previous",
            "ready",
            "accept_call",
            "end_call",
        ],
    ),
];
/// The heading over the actions that `SECTIONS` names nowhere, after its
/// sections. The settings' probes keep it unused.
pub const OTHER_SECTION: &str = "Other";

/// The actions that act only while the power wheel is open, by their
/// settings' names: its highlight a step back and on, and the swaps to the
/// previous and next interaction there, and the next party member to
/// lead through, and shutting it with nothing used (the game's `pad::WHEEL_ONLY`).
/// Only a controller binds them. They may share a button with any other
/// action, as their moments never meet, but not with each other
/// (`Asking::others`).
pub const WHEEL_ONLY: [&str; 6] = [
    "previous_power",
    "next_power",
    "wheel_previous_interaction",
    "wheel_next_interaction",
    "wheel_next_character",
    "wheel_cancel",
];
/// The heading over them, after the wheel's own button, in the controller's
/// list and the Layout tab's picker: a slot in the wheel picks among them
/// under it alone.
pub const WHEEL_SECTION: &str = "Power wheel";

/// The actions that act only while an item slot's buttons are held with
/// kinds of item to choose among, by their settings' names: the item a
/// step back and on (the game's `pad::PICKING`). Only a controller binds
/// them, on the D-pad's left and right by default. As the power wheel's,
/// they may share a button with any other action, but not with each other.
pub const PICKING_ONLY: [&str; 2] = ["previous_item", "next_item"];
/// The heading over them, after the action bar's slots, in the controller's
/// list and the Layout tab's picker.
pub const PICKING_SECTION: &str = "Action bar";
/// What a callout's line for them has after the chord modifier's name, the
/// button it is bound to: "LB + face button: Next item" (`pad_presets::aside_lines`).
pub const PICKING_WORDS: &str = crate::components::pad_diagram::PICKING;

/// Where `action` (a settings' name) acts: everywhere (0), only in the
/// power wheel (`WHEEL_ONLY`, 1) or only while an item slot is held
/// (`PICKING_ONLY`, 2), as the game's `pad::situation`.
pub fn situation(action: &str) -> u8 {
    if WHEEL_ONLY.contains(&action) {
        1
    } else if PICKING_ONLY.contains(&action) {
        2
    } else {
        0
    }
}

/// Whether `one` and `other` (settings' names) act at moments that never
/// meet: each in another situation (`situation`).
fn apart(one: &str, other: &str) -> bool {
    situation(one) != situation(other)
}

/// The actions that act only for a moment (the game's `pad::MOMENT_ONLY`:
/// Leave, and a join request's answers, which have rows of their own):
/// a "Guns" binding takes no button from one, nor gives one's away.
const MOMENT_ONLY: [&str; 3] = ["leave_talk", "accept_call", "end_call"];

/// Whether a "Guns" binding of `over` takes a button `base` is on
/// (the game's `pad::gun_displaces`): never across the power wheel's
/// moments (`apart`) nor from or for an action only for a moment.
pub fn gun_takes(over: &str, base: &str) -> bool {
    !apart(over, base) && !MOMENT_ONLY.contains(&over) && !MOMENT_ONLY.contains(&base)
}

/// Beside a binding on a button the combat mode has for itself
/// (`control_sets::elsewhere`).
const IDLE_HERE: &str = "(does nothing on this button)";
const IDLE_HERE_SHORT: &str = "(no effect)";

const IDLE_KEY: &str = "(does nothing on this key)";

/// A list's `lines` with only the bindings of the set of controls shown
/// (`shows`): a heading left with no binding under it goes too.
pub(super) fn only_shown<'a>(
    lines: Vec<Line<'a>>,
    shows: impl Fn(&KeyRow) -> bool,
) -> Vec<Line<'a>> {
    let kept: Vec<Line<'a>> = (lines.into_iter())
        .filter(|line| match line {
            Line::Binding(row) => shows(row),
            Line::Heading(_) => true,
        })
        .collect();
    let mut out = Vec::with_capacity(kept.len());
    let mut kept = kept.into_iter().peekable();
    while let Some(line) = kept.next() {
        let empty =
            matches!(line, Line::Heading(_)) && !matches!(kept.peek(), Some(Line::Binding(_)));
        if !empty {
            out.push(line);
        }
    }
    out
}

/// A device's rows as its list's lines: the game's own actions under the
/// headings of `SECTIONS`, each section's in its order there, and then each
/// mod's bindings under the mod's name, as the rows have them (a row with
/// no action is a mod's name).
pub(super) fn sectioned(rows: &[KeyRow]) -> Vec<Line<'_>> {
    let own = rows
        .iter()
        .position(|row| row.action.is_empty())
        .unwrap_or(rows.len());
    let (own, mods) = rows.split_at(own);
    let placed = |row: &KeyRow| {
        SECTIONS
            .iter()
            .any(|(_, actions)| actions.contains(&row.action.as_str()))
    };
    // A row `gun_rows` adds for an action's second binding with a gun is
    // not listed.
    let others: Vec<&KeyRow> = own.iter().filter(|row| !placed(row) && !row.also).collect();
    let sections = SECTIONS
        .iter()
        .map(|(heading, actions)| {
            let found: Vec<&KeyRow> = actions
                .iter()
                .filter_map(|action| own.iter().find(|row| row.action == *action))
                .collect();
            (*heading, found)
        })
        .chain([(OTHER_SECTION, others)]);
    let mut lines = Vec::new();
    for (heading, found) in sections {
        if !found.is_empty() {
            lines.push(Line::Heading(heading));
            lines.extend(found.into_iter().map(Line::Binding));
        }
    }
    lines.extend(mods.iter().filter(|row| !row.also).map(|row| {
        if row.action.is_empty() {
            Line::Heading(&row.label)
        } else {
            Line::Binding(row)
        }
    }));
    lines
}

/// A heading's row: its words, which the focus passes over, with a rule
/// under them.
pub(super) fn heading(words: &str) -> Row {
    Row {
        text: strings::bytes(words),
        section: true,
        rule: true,
        ..Row::default()
    }
}

/// The headings of a device's list (`SECTIONS`' and the mods'), in order.
pub fn headings(rows: &[KeyRow]) -> Vec<String> {
    sectioned(rows)
        .into_iter()
        .filter_map(|line| match line {
            Line::Heading(words) => Some(words.to_string()),
            _ => None,
        })
        .collect()
}

/// The actions of a device's list in the order shown, headings left out.
pub fn listed_actions(rows: &[KeyRow]) -> Vec<String> {
    sectioned(rows)
        .into_iter()
        .filter_map(|line| match line {
            Line::Binding(row) => Some(row.action.clone()),
            _ => None,
        })
        .collect()
}

/// The mouse's settings, which Mouse and Keyboard's Settings tab changes:
/// the look's sensitivity and whether looking up and down is inverted.
pub const MOUSE_SENSITIVITY: &str = "mouse.sensitivity";
pub const MOUSE_INVERT: &str = "camera.invert";
/// The name the settings reset the mouse's settings by (`reset`), which was
/// the Mouse Settings page's and still opens Mouse and Keyboard on its
/// Settings tab.
pub const MOUSE: &str = "options_mouse";
/// Mouse and Keyboard's name, which opens it on its Bindings tab.
pub const NAME: &str = "options_keymap";
/// The setting that remembers Mouse and Keyboard's tab last open: `NAME`
/// for Bindings, `MOUSE` for Settings. It is written when a tab is pressed
/// and read when the screen opens from the options (`remembered`).
pub const TAB_SETTING: &str = "menu.keys_tab";

/// The screen Mouse and Keyboard opens as from the options: on the tab
/// last open (`TAB_SETTING`), else on Bindings.
pub fn remembered(vm: &ViewModel) -> &'static str {
    if vm.settings.get(TAB_SETTING).is_some_and(|tab| tab == MOUSE) {
        MOUSE
    } else {
        NAME
    }
}

/// Mouse and Keyboard's layout (`data/ui/layouts/mouse_keyboard.toml`).
const LAYOUT: &str = "kjk:mouse_keyboard";
/// Its two tabs.
pub const TAB_BINDINGS: &str = "BTN_TAB_BINDINGS";
pub const TAB_SETTINGS: &str = "BTN_TAB_SETTINGS";
/// KOTOR 2's words on the mouse's sensitivity (its talk table's line).
const MOUSE_SENSITIVITY_HELP: u32 = 48721;

/// What Discard changes puts back on `tab`'s screen: the bindings of its
/// device alone, and on Mouse and Keyboard the mouse's settings that are
/// set. The controller's bindings are never sent from Mouse and Keyboard:
/// the game takes each as an edit, which could replace the Custom bindings
/// kept aside.
fn kept(tab: Tab, vm: &ViewModel) -> Vec<(String, String)> {
    let device = match tab {
        Tab::Pad => Device::Pad,
        Tab::Keys | Tab::Mouse => Device::Keys,
    };
    let mut kept = bindings(device, vm);
    if tab != Tab::Pad {
        kept.extend(
            [MOUSE_SENSITIVITY, MOUSE_INVERT]
                .into_iter()
                .filter_map(|key| Some((key.to_string(), vm.settings.get(key)?.clone()))),
        );
    }
    kept
}

/// Whether the setting `key` is the same in every set of controls: one of the
/// mouse's settings, or a control of a mod that no set has.
fn in_every_set(key: &str, vm: &ViewModel) -> bool {
    if [MOUSE_SENSITIVITY, MOUSE_INVERT].contains(&key) {
        return true;
    }
    let of =
        |id: &str, rest: &str| (rest.strip_prefix(id)).is_some_and(|rest| rest.starts_with('.'));
    (key.strip_prefix("modkey.").or(key.strip_prefix("modpad.")))
        .is_some_and(|rest| !(vm.pad_sets.iter().flat_map(|set| &set.mods)).any(|id| of(id, rest)))
}

/// The set of controls whose bindings are in use (`PAD_SET_LIVE`).
fn live_set(vm: &ViewModel) -> String {
    vm.settings
        .get(PAD_SET_LIVE)
        .map_or_else(String::new, Clone::clone)
}

/// Whether Mouse and Keyboard's tab `tab` shows its defaults already, so
/// that its Default has nothing to do: on Bindings each of the game's own
/// keyboard and mouse bindings is the default's (a mod's binding is left
/// out, as Default on the controller leaves it), on Settings each of the
/// mouse's settings. False where the defaults are not known.
fn keys_at_default(tab: Tab, vm: &ViewModel) -> bool {
    match tab {
        Tab::Keys => {
            !vm.key_defaults.is_empty()
                // The mode's own keys are its Default's too.
                && !super::control_sets::shown(vm).is_some_and(|set| {
                    let own = format!("modkey.{}.", set.id);
                    vm.settings.keys().any(|name| name.starts_with(&own))
                })
                && (vm.keys.iter())
                    .filter(|row| !row.action.is_empty() && !row.action.starts_with("modkey."))
                    .all(|row| key_default(vm, &row.action).is_some_and(|key| key == row.key))
        }
        Tab::Mouse => {
            !vm.mouse_defaults.is_empty()
                && (vm.mouse_defaults.iter()).all(|(key, default)| {
                    vm.settings
                        .get(key)
                        .is_some_and(|value| same_value(value, default))
                })
        }
        Tab::Pad => false,
    }
}

/// The default binding of the keyboard's action `action`; None for an
/// action the defaults do not have (a mod's).
fn key_default<'a>(vm: &'a ViewModel, action: &str) -> Option<&'a str> {
    (vm.key_defaults.iter())
        .find(|row| row.action == action)
        .map(|row| row.key.as_str())
}

/// What the mode's Default preset has `action` on (`UNBOUND_KEY` for nothing),
/// of the controller's (`pad`) or the keyboard's, where that is not `now`, its
/// buttons (`keys_value`) or key; with `gun` its buttons with a gun, where `vm`
/// has them not already (`shown_vm`).
fn default_otherwise(
    vm: &ViewModel,
    (pad, gun): (bool, bool),
    action: &str,
    now: &str,
) -> Option<String> {
    let default = if pad {
        let rows = stored_rows(vm, PAD_PRESETS[0].0)?;
        let rows = if gun && !vm.gun_layer {
            std::borrow::Cow::Owned(gun_rows(rows))
        } else {
            std::borrow::Cow::Borrowed(rows)
        };
        (rows.iter())
            .find(|row| row.action == action && !row.also)
            .map(|row| keys_value(&row_keys(row)))
    } else {
        key_default(vm, action).map(str::to_string)
    }?;
    let word = |key: &str| if key.is_empty() { UNBOUND_KEY } else { key }.to_string();
    (word(&default) != word(now)).then(|| word(&default))
}

/// Two settings' values alike, numbers by their value (`0.5`, `0.50`).
fn same_value(value: &str, other: &str) -> bool {
    match (value.parse::<f32>(), other.parse::<f32>()) {
        (Ok(value), Ok(other)) => (value - other).abs() < 1e-4,
        _ => value == other,
    }
}

/// The colour of a row of Mouse and Keyboard's bindings, as the
/// controller's rows have theirs (`pad_row_tint`): gold while its binding
/// is changed and not yet saved (it differs from `before`), else the
/// presets' colour while it differs from the default's, else none.
fn key_row_tint(vm: &ViewModel, before: &[(String, String)], row: &KeyRow) -> Option<[f32; 3]> {
    let (setting_name, value) = setting(Device::Keys, &row.action, &row.key);
    let saved = (before.iter())
        .find(|(name, _)| *name == setting_name)
        .map(|(_, saved)| saved.as_str());
    let shown = |key: &str| if key.is_empty() { "none" } else { key }.to_string();
    if saved.is_some_and(|saved| saved != value) {
        Some(crate::paint::accent())
    } else if key_default(vm, &row.action).is_some_and(|default| shown(default) != value) {
        Some(super::pad_presets::preset_tint(vm))
    } else {
        None
    }
}

/// The controller presets, in the order the presets screen steps through
/// them (`pad_presets`): each one's settings name (`pad.preset`, which sets
/// its bindings) and its name as shown, where `{lt}` is the pad's name for
/// the left trigger ("LT Block", "L2 Block": `builtin_title`).
pub const PAD_PRESETS: [(&str, &str); 2] = [("default", "Default"), ("lt_block", "{lt} Block")];

/// The settings' name of the built-in preset `number` (from 1) of a set of
/// controls' own (`PadSet::presets`): `set_1`.
pub fn set_preset_name(number: usize) -> String {
    format!("{SET_PRESET}{number}")
}

/// The number `set_preset_name` gave the name `name`.
pub fn set_preset_number(name: &str) -> Option<usize> {
    name.strip_prefix(SET_PRESET)?
        .parse()
        .ok()
        .filter(|number| *number > 0)
}

const SET_PRESET: &str = "set_";

/// The set shown's built-in preset of the name `name`.
pub fn set_preset<'v>(vm: &'v ViewModel, name: &str) -> Option<&'v crate::vm::SetPreset> {
    let set = super::control_sets::shown(vm)?;
    set.presets.get(set_preset_number(name)?.checked_sub(1)?)
}

/// The left trigger in a built-in preset's name (`PAD_PRESETS`), and the
/// trigger's name in the settings.
const LT_MARK: (&str, &str) = ("{lt}", "LeftTrigger2");

/// A built-in preset's name as shown (`PAD_PRESETS`), the left trigger
/// named as the pad in use names it.
pub fn builtin_title(vm: &ViewModel, shown: &str) -> String {
    let (mark, button) = LT_MARK;
    let named = (vm.pad_names.iter())
        .find(|(name, _)| name == button)
        .map_or("LT", |(_, named)| named.as_str());
    shown.replace(mark, named)
}
/// What the Layout tab and the "Using:" row name the bindings that match
/// no preset (`pad_presets::Page::Yours`).
pub const CUSTOM_LABEL: &str = "Custom bindings";
/// The same after a mode's name (`preset_title`).
pub const CUSTOM_SHORT: &str = "Custom";
/// What an empty custom slot, or a saved one the player has not named, is
/// called before its number ("Preset #3").
const SLOT_LABEL: &str = "Preset";
/// The line of the controller's list where its bindings start: after the
/// preset matched and the first section's heading.
pub const PAD_BINDINGS_FROM: usize = 1;
/// The setting a controller preset is chosen by.
pub const PAD_PRESET: &str = "pad.preset";
/// What the settings of the "Guns" overrides start with, before the
/// action's name (`pad_gun.aim`): the binding while the body
/// the player moves has a gun equipped, `none` to leave it unbound then, or
/// `GUN_SAME` to keep its own.
pub const PAD_GUN_PREFIX: &str = "pad_gun.";
pub const GUN_SAME: &str = "same";
/// The setting the bindings screens' switch sets (`true` shows the
/// "Guns" bindings, `ViewModel::gun_view`). The game keeps it while it runs.
pub const GUN_VIEW: &str = "gun_view";
/// The controller menu's switch of sets of controls (`ViewModel::pad_set_view`):
/// the id of the set it shows (`PadSet::id`). No binding changes.
pub const PAD_SET_VIEW: &str = "pad_set_view";
/// The setting that names the set of controls whose bindings are in use
/// (`game::settings::PAD_LIVE`), sent with a pick on the switch, so that its
/// bindings show in the same frame.
pub const PAD_SET_LIVE: &str = "pad_set";
/// The words that name the "Guns" bindings everywhere: the switch,
/// the callouts' lines, the picker's note, the Bindings list and its
/// hints. One change here changes them all.
pub const WITH_GUNS: &str = "Guns";
/// The switch's other side: the bindings with whatever weapon is held,
/// where the "Guns" ones do not stand in for them.
pub const ALL_WEAPONS: &str = "Any weapon";
/// What joins an action's "Guns" bindings, in its setting and its
/// row (`KeyRow::gun`): `pad_gun.saber_style = RightThumb,West`.
pub const GUN_SEPARATOR: char = ',';
/// What some actions are called as a gun's (`gun_rows`): with a pistol,
/// Saber style switches its grip, and with a blaster the saber throw,
/// kata and ranged feat action fires the ranged feat.
pub const GUN_NAMES: [(&str, &str); 2] = [
    ("saber_style", "Pistol grip"),
    ("duel_alt_attack", "Ranged feat"),
];
/// What clears an override: the binding is the one for every weapon.
pub const SAME_AS_ALL: &str = "Same as any weapon";
/// `SAME_AS_ALL` with `any`, a mode's word for "Any weapon", in it.
pub fn same_as_any(any: &str) -> String {
    SAME_AS_ALL.replace(&ALL_WEAPONS.to_lowercase(), &any.to_lowercase())
}
/// The setting that tells the game which preset's page the Layout tab
/// shows (its settings name, empty for an empty slot's), so that the
/// Bindings tab shows the same (`ViewModel::pad_page`). It changes no
/// binding, and is not kept in the file.
pub const PAD_PAGE: &str = "menu.controller_page";
/// The first line's words before the name of what the list shows
/// (`matches_row`): none for the bindings in use (the box names them, and
/// a change makes them Custom), "Showing: " for a page only shown.
const MATCHES_ROW: &str = "";
const SHOWING_ROW: &str = "Showing: ";
const NOT_IN_USE: &str = " (not in use)";
const BASED_ON: &str = "based on ";

/// What follows the name of a custom preset's slot with nothing saved in
/// it.
pub const EMPTY_MARK: &str = "(empty)";

/// The first line of the controller's bindings: what the list shows. The
/// preset in use, "Using: Trigger Block"; the Custom bindings in use, with
/// the preset they come from, "Using: Custom bindings (based on Default)";
/// or the page the Layout tab shows while it is not in use, "Showing:
/// Default (not in use)".
pub fn matches_row(vm: &ViewModel) -> String {
    if let Some(title) = browsed(vm).and_then(|page| preset_title(vm, page)) {
        return format!("{SHOWING_ROW}{title}{NOT_IN_USE}");
    }
    if let Some(title) = preset_title(vm, &vm.pad_preset) {
        return format!("{MATCHES_ROW}{title}");
    }
    match preset_title(vm, &vm.pad_base) {
        Some(base) => format!("{MATCHES_ROW}{CUSTOM_LABEL} ({BASED_ON}{base})"),
        None => format!("{MATCHES_ROW}{CUSTOM_LABEL}"),
    }
}

/// The first line's shorter words for a narrow window, longest first:
/// without "based on", then without the preset they come from, then
/// without "Using: " or "(not in use)".
pub fn matches_shorter(row: &str) -> Vec<Vec<u8>> {
    let mut shorter = Vec::new();
    let mut words = row.to_string();
    if words.contains(BASED_ON) {
        words = words.replace(BASED_ON, "");
        shorter.push(words.clone());
        if let Some(open) = words.find(" (") {
            words.truncate(open);
            shorter.push(words.clone());
        }
    }
    let bare = (words.strip_prefix(SHOWING_ROW))
        .or_else(|| words.strip_prefix(MATCHES_ROW))
        .unwrap_or(&words);
    let bare = bare.strip_suffix(NOT_IN_USE).unwrap_or(bare).to_string();
    if bare != words {
        shorter.push(bare);
    }
    shorter.iter().map(|words| strings::bytes(words)).collect()
}

/// The settings that save the controller's bindings as a custom preset
/// and delete a saved one. Each one's value is the preset's name
/// (`custom_2`), which names its slot. A save into a slot that is saved
/// already replaces it. A delete empties the slot, and the other slots
/// stay as they are.
pub const PAD_PRESET_SAVE: &str = "pad.preset_save";
pub const PAD_PRESET_DELETE: &str = "pad.preset_delete";
/// How many custom presets may be saved: enough for any player, and few
/// enough that stepping through them stays quick. The list shows the saved
/// ones and one empty slot alone (`pad_presets::pages`); with all
/// ten saved, Save as new preset is greyed. Each keeps its slot, and a new one
/// goes after the last (`custom_free`), numbered after it (`numbered_name`).
pub const PAD_CUSTOM_MAX: usize = 10;
/// The page of the Custom bindings (`pad_presets::Page::Yours`), by its
/// name in the settings: `PAD_PRESET` with it puts the Custom bindings kept
/// aside back in use.
pub const PAD_YOURS: &str = "yours";
/// The settings that let go of the Custom bindings kept aside, and save
/// them as the preset of the empty slot named (`custom_3`).
pub const PAD_YOURS_DROP: &str = "pad.yours_drop";
pub const PAD_YOURS_SAVE: &str = "pad.yours_save";

/// Whether the custom preset's slot `number` (from 1) holds a saved
/// preset. An empty slot has no rows (`ViewModel::pad_customs`).
pub fn custom_saved(vm: &ViewModel, number: usize) -> bool {
    number
        .checked_sub(1)
        .and_then(|at| vm.pad_customs.get(at))
        .is_some_and(|rows| !rows.is_empty())
}

/// The slot a new preset goes in, if any is empty: the one after the last
/// saved, so that they are listed in the order they were saved, else the first
/// empty one.
pub fn custom_free(vm: &ViewModel) -> Option<usize> {
    let empty = |number: &usize| !custom_saved(vm, *number);
    let after = (1..=PAD_CUSTOM_MAX).rev().take_while(empty).last();
    after.or_else(|| (1..=PAD_CUSTOM_MAX).find(empty))
}

/// The name a new preset gets, beside those saved, by their names shown
/// without Old Controls: "Preset #3", one more than the highest number among
/// them and than how many there are, so that they count up as they are saved.
pub fn numbered_name<'a>(saved: impl Iterator<Item = &'a str>) -> String {
    let (count, highest) = saved.fold((0, 0), |(count, highest), name| {
        let number = (name.strip_prefix(SLOT_LABEL))
            .and_then(|rest| rest.strip_prefix(" #")?.parse::<usize>().ok())
            .unwrap_or(0);
        (count + 1, highest.max(number))
    });
    slot_name(count.max(highest) + 1)
}

/// `numbered_name` beside the presets saved.
pub fn next_name(vm: &ViewModel) -> String {
    let saved: Vec<String> = (1..=PAD_CUSTOM_MAX)
        .filter(|number| custom_saved(vm, *number))
        .filter(|number| !super::pad_menu::original_kept(vm, *number))
        .map(|number| custom_title(vm, number))
        .collect();
    numbered_name(saved.iter().map(String::as_str))
}

/// The name a slot is shown by where it may be empty: its saved preset's
/// name ("Custom #3", or the name the player gave it), or the name a new one
/// gets, "Custom #3 (empty)" (`next_name`).
pub fn slot_title(vm: &ViewModel, number: usize) -> String {
    if custom_saved(vm, number) {
        custom_title(vm, number)
    } else {
        format!("{} {EMPTY_MARK}", next_name(vm))
    }
}
/// What a saved custom preset's settings name starts with, before its
/// number from 1.
const CUSTOM_NAME: &str = "custom_";

/// The settings name of the saved custom preset `number` (from 1).
pub fn custom_name(number: usize) -> String {
    format!("{CUSTOM_NAME}{number}")
}

/// The number of the saved custom preset `name` names, from 1.
pub fn custom_number(name: &str) -> Option<usize> {
    let number: usize = name.strip_prefix(CUSTOM_NAME)?.parse().ok()?;
    (1..=PAD_CUSTOM_MAX).contains(&number).then_some(number)
}

/// The name a slot has until the player names its preset: "Custom #3".
pub fn slot_name(number: usize) -> String {
    format!("{SLOT_LABEL} #{number}")
}

/// The name the custom preset `number` is shown by: the one the player
/// gave it (`ViewModel::pad_custom_names`), else its slot's ("Custom #3").
/// An empty slot's preset has no name of its own. The slot's number, not
/// this name, is what names the preset in the settings (`custom_name`), so
/// two presets may have the same name, or a built-in preset's.
pub fn custom_title(vm: &ViewModel, number: usize) -> String {
    let given = number
        .checked_sub(1)
        .and_then(|at| vm.pad_custom_names.get(at))
        .filter(|name| !name.is_empty() && custom_saved(vm, number));
    given.cloned().unwrap_or_else(|| slot_name(number))
}

/// The name the preset `name` is shown by: a built-in one's, or a custom
/// one's.
pub fn preset_title(vm: &ViewModel, name: &str) -> Option<String> {
    // Each mode's Default and Custom bindings are its own: with more than one
    // to pick, they say whose ("Classic Default", "Classic Custom").
    let mode = (super::control_sets::shown(vm))
        .filter(|_| vm.pad_sets.len() > 1)
        .map(super::control_sets::plain_name);
    match (name, mode) {
        (PAD_YOURS, Some(mode)) => return Some(format!("{mode} {CUSTOM_SHORT}")),
        (PAD_YOURS, None) => return Some(CUSTOM_LABEL.to_string()),
        (_, Some(mode)) if name == PAD_PRESETS[0].0 => {
            return Some(format!("{mode} {}", PAD_PRESETS[0].1));
        }
        _ => {}
    }
    PAD_PRESETS
        .iter()
        .find(|(preset, _)| *preset == name)
        .map(|(_, shown)| builtin_title(vm, shown))
        .or_else(|| set_preset(vm, name).map(|preset| builtin_title(vm, &preset.title)))
        .or_else(|| custom_number(name).map(|number| custom_title(vm, number)))
}

/// The setting that writes the saved custom preset its value names (`custom_2`)
/// as a mod to share (`game::control_share`). It is never kept.
pub const PAD_PRESET_SHARE: &str = "pad.preset_share";

/// The setting that renames a saved custom preset. Its value is the
/// preset's settings name (`custom_2`), a line break and the new name. An
/// empty name gives the preset its slot's name back (`slot_name`).
pub const PAD_PRESET_RENAME: &str = "pad.preset_rename";

/// The most letters a custom preset's name has. Where a long name has
/// no room at the window's size it is cut, with "..." (`cut_name`).
pub const PRESET_NAME_LONGEST: usize = 32;

/// What ends a preset's name cut to fit (`cut_names`).
pub const CUT_MARK: &str = "...";
/// The fewest letters of a name its cut versions keep (`cut_names`).
const CUT_SHORTEST: usize = 4;

/// A preset's name cut shorter and shorter, each ending `CUT_MARK`, for a
/// spot with no room for it whole at the window's size: the longest first,
/// down to its first `CUT_SHORTEST` letters. A name that short has none.
pub fn cut_names(name: &str) -> Vec<String> {
    let letters: Vec<char> = name.chars().collect();
    (CUT_SHORTEST..letters.len())
        .rev()
        .map(|count| {
            let kept: String = letters[..count].iter().collect();
            format!("{}{CUT_MARK}", kept.trim_end())
        })
        .collect()
}

/// The preset a "Using:" or "Showing:" line names (`matches_row`), alone.
fn row_title(row: &str) -> &str {
    let words = row.strip_suffix(NOT_IN_USE).unwrap_or(row);
    (words.strip_prefix(SHOWING_ROW))
        .or_else(|| words.strip_prefix(MATCHES_ROW))
        .unwrap_or(words)
}

/// The value of `PAD_PRESET_RENAME` that gives the preset `number` the
/// name `name`.
pub fn rename_word(number: usize, name: &str) -> String {
    format!(
        "{}
{name}",
        custom_name(number)
    )
}

/// A custom preset's name as it is kept: the letters the fonts draw alone
/// (`edit::printable`), without spaces at either end, at most
/// `PRESET_NAME_LONGEST` letters long. A name typed into a file by hand is
/// made so too. The name is a `String` with a character for each of the
/// game's bytes, as `EditBox::as_str` gives it.
pub fn preset_name(name: &str) -> String {
    let bytes: Vec<u8> = fmt_odyssey::code_page_bytes(name)
        .into_iter()
        .filter(|byte| crate::edit::printable(*byte))
        .collect();
    let kept = fmt_odyssey::code_page(&bytes);
    let short: String = kept.trim().chars().take(PRESET_NAME_LONGEST).collect();
    short.trim_end().to_string()
}

/// A row's height and its words' indent (layout pixels): a line of the
/// list's font with a binding's buttons beside it.
const ROW: i32 = 24;
const INDENT: i32 = 10;
/// Layout pixels round the section filter at the controller list's top.
const FILTER_GAP: i32 = 4;
/// The section filter's right end (RT's picture) kept this part of its
/// box's height clear of the list's frame, which it otherwise touches.
pub const FRAME_CLEAR: f32 = 0.3;

/// A binding's setting: its key and value (`none` for no binding). Mod keys
/// and mod pad bindings already carry their full `modkey.<mod>.<input>` /
/// `modpad.<mod>.<input>` prefix in `action`.
pub(super) fn setting(device: Device, action: &str, key: &str) -> (String, String) {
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
    fn pushed(&self) -> Option<&super::section_filter::Pressed<&'static str>> {
        Some(&self.pushed)
    }

    fn still(&self) -> bool {
        self.filter.still() && self.pushed.still() && self.gun.still() && self.saved_note.still()
    }

    fn keeps_states(&self) -> bool {
        true
    }

    fn tabs(&self) -> Vec<&'static str> {
        if self.of_pad() {
            super::pad_menu::tags()
        } else {
            vec![TAB_BINDINGS, TAB_SETTINGS]
        }
    }

    /// Edits wait for Save, and Back asks about them first (`back`), on
    /// Mouse and Keyboard as on the controller's tab: its hint says Back.
    fn cancels(&self) -> bool {
        false
    }

    /// Neither page has an OK: its Save button saves and stays, and the
    /// pad's Menu leaves as Back does.
    fn accept(&self) -> Option<&str> {
        None
    }

    fn id(&self) -> ScreenId {
        ScreenId(if self.of_pad() {
            super::pad_menu::BINDINGS
        } else {
            NAME
        })
    }

    /// The controller's Bindings tab is on KOTOR's key mapping. Mouse and
    /// Keyboard is on a layout of its own, which is that page with its two
    /// tabs and the Mouse Settings page's controls.
    fn layout(&self) -> &str {
        if self.of_pad() {
            "optkeymapping"
        } else {
            LAYOUT
        }
    }

    fn focused(&mut self, tag: &str, _: &ViewModel) {
        self.focus = Some(tag.to_string());
    }

    fn select(&mut self, list: &str, index: usize, _: &ViewModel) {
        if list == "LST_EventList" {
            self.at_row = Some(index);
        }
    }

    fn select_cell(&mut self, list: &str, index: usize, cell: usize, _: &ViewModel) {
        if list == "LST_EventList" {
            self.at_row = Some(index);
            self.at_cell = cell;
        }
    }

    /// A right click on a row of the controller's list shows its action on
    /// the Layout tab. LB only steps the tabs, as
    /// everywhere in the menu.
    fn other_click(
        &mut self,
        list: &str,
        index: usize,
        click: crate::screen::RowClick,
        vm: &ViewModel,
        out: &mut Vec<Intent>,
    ) -> bool {
        self.of_pad()
            && list == "LST_EventList"
            && click == crate::screen::RowClick::Right
            && self.show_on_layout(index, vm, out)
    }

    /// Without a pad, the hint bar says what a right click on a row does.
    fn mouse_hints(&self, _: &ViewModel) -> Option<Vec<(&'static str, Vec<u8>)>> {
        self.of_pad().then(|| {
            vec![(
                crate::icons::RIGHT_CLICK,
                strings::bytes(super::pad_menu::SHOW_ON_LAYOUT),
            )]
        })
    }

    fn slide(&mut self, tag: &str, value: f32, out: &mut Vec<Intent>) {
        if tag == "SLI_MOUSESEN" {
            out.push(Intent::Setting(
                MOUSE_SENSITIVITY.into(),
                format!("{value:.2}"),
            ));
        }
    }

    fn list_mode(&self, list: &str) -> ListMode {
        if [
            "LST_EventList",
            section_filter::BOX,
            section_filter::DROP,
            GUN_SWITCH,
            PRESETS_BOX,
            PRESETS,
            super::control_sets::BOX,
            super::control_sets::DROP,
        ]
        .contains(&list)
        {
            ListMode::Instant
        } else {
            ListMode::Scroll
        }
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let device = self.device();
        if let Some(state) = self.sets.state(&control.tag, vm, true) {
            return if self.tab != Tab::Mouse {
                state
            } else {
                ControlState {
                    hidden: true,
                    ..ControlState::default()
                }
            };
        }
        // In the "Guns" view the list's frame is washed with the
        // gun's colour (`gun_wash`), under its rows.
        if control.tag == FRAME {
            return ControlState {
                wash: (self.of_pad() && vm.gun_view).then(|| gun_wash(vm)),
                ..ControlState::default()
            };
        }
        if self.of_pad()
            && let Some(tab) = super::pad_menu::state(&control.tag, super::pad_menu::BINDINGS)
        {
            return tab;
        }
        let hidden = |hidden: bool, state: ControlState| ControlState { hidden, ..state };
        let mouse = self.tab == Tab::Mouse;
        match control.tag.as_str() {
            "LST_EventList" if mouse => hidden(true, ControlState::default()),
            // The Settings tab's controls, which the Mouse Settings page had.
            "LBL_MOUSE_BOX" | "LBL_MOUSESEN" => hidden(!mouse, ControlState::default()),
            "SLI_MOUSESEN" => hidden(
                !mouse,
                ControlState {
                    value: Some(
                        vm.settings
                            .get(MOUSE_SENSITIVITY)
                            .and_then(|value| value.parse::<f32>().ok())
                            // As the game reads it (`Settings::mouse`): a
                            // word that is no number, or NaN, is the
                            // default, and the rest kept to the slider.
                            .filter(|value| !value.is_nan())
                            .unwrap_or(0.5)
                            .clamp(0.0, 1.0),
                    ),
                    ..ControlState::default()
                },
            ),
            "CB_REVBUTTONS" => hidden(
                !mouse,
                ControlState {
                    selected: vm
                        .settings
                        .get(MOUSE_INVERT)
                        .is_some_and(|value| value == "true"),
                    text: Some(strings::bytes(strings::INVERT_LOOK)),
                    ..ControlState::default()
                },
            ),
            // What the focused control does, as the options' pages say it.
            "LB_DESC" => hidden(
                !mouse,
                match self.focus.as_deref() {
                    Some("SLI_MOUSESEN") => ControlState {
                        strref: Some(MOUSE_SENSITIVITY_HELP),
                        skin_strref: true,
                        ..ControlState::default()
                    },
                    Some("CB_REVBUTTONS") => ControlState {
                        text: Some(strings::bytes(strings::INVERT_CAMERA_HELP)),
                        ..ControlState::default()
                    },
                    _ => ControlState::default(),
                },
            ),
            "LST_EventList" => {
                // The "Guns" view's copy of the bindings, made once.
                let shown = if self.of_pad() {
                    shown_vm(vm)
                } else {
                    std::borrow::Cow::Borrowed(vm)
                };
                self.with_default(self.list_state(vm, &shown), (vm, &shown))
            }
            // The list's frame and its line's switch are the Bindings tab's.
            GUN_SWITCH => ControlState {
                hidden: !self.of_pad() || !super::control_sets::guns(vm),
                list: Some(ListView {
                    rows: vec![{
                        let mut row = self.gun.on_row(Row::default(), vm);
                        // The first side's words as they fit (`fit_drawn`).
                        if let Some(fit) = &self.switch_fit {
                            row.aside = (fit.all.iter())
                                .map(|words| strings::bytes(words))
                                .collect();
                            row.value = Some(strings::bytes(&fit.guns));
                        }
                        row
                    }],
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
            TAB_BINDINGS => filter(self.tab == Tab::Keys),
            TAB_SETTINGS => filter(mouse),
            section_filter::BOX => {
                self.filter
                    .box_state(&self.sections(vm), &self.filter_labels, vm)
            }
            PRESETS_BOX | PRESETS | PRESETS_FILL if !self.of_pad() => ControlState {
                hidden: true,
                ..ControlState::default()
            },
            // The preset the bindings match (`matches_row`), and View's
            // picture at its right end while a pad plays, as the section box
            // has Y's: View opens it (`key`). A preset only shown,
            // not in use (picked from the dropdown, not yet applied), is dim.
            PRESETS_BOX => {
                // "Preset: Default", so the box says what it is; the name
                // alone, then shorter, where it has no room (`PRESET_LABEL`).
                let name = matches_row(vm);
                let mut state = section_filter::box_state(
                    strings::bytes(&format!("{PRESET_LABEL}{name}")),
                    vm.pad_playing.then_some(super::pad_menu::PRESETS_BUTTON),
                    vm,
                );
                if let Some(row) = state.list.as_mut().and_then(|list| list.rows.first_mut()) {
                    row.shorter = std::iter::once(strings::bytes(&name))
                        .chain(matches_shorter(&name))
                        // Then the preset's name cut, where even it alone
                        // has no room.
                        .chain(cut_names(row_title(&name)).iter().map(|words| strings::bytes(words)))
                        .collect();
                    if !self.box_words.is_empty() && self.box_for == name {
                        row.text.clone_from(&self.box_words);
                        row.shorter = Vec::new();
                    }
                    // Custom bindings in use (they match no preset) in the
                    // accent colour (gold), as the Layout tab names them.
                    row.tint = if browsed(vm).is_some() {
                        Some(dim_tint(vm))
                    } else if in_use(vm).is_none() {
                        Some(crate::paint::accent())
                    } else {
                        None
                    };
                }
                if self.presets.open {
                    section_filter::heading_box(&mut state, section_filter::PRESET_HEADING);
                }
                self.presets.backed_box(state)
            }
            PRESETS_FILL => self.presets.fill_state(),
            PRESETS => self.presets.drop_state(super::pad_presets::jump_list(
                super::pad_presets::apply_rows(vm),
                super::pad_presets::page_in_use(vm),
            )),
            // The preset the bindings match, at the list's top, which
            // stays as the list scrolls: the presets' box shows its words
            // (`PRESETS_BOX`), and this row, drawn over the box, would dim
            // the box's Y. It keeps them for the probes.
            MATCHES => ControlState {
                hidden: true,
                list: Some(ListView {
                    rows: vec![Row {
                        text: strings::bytes(&matches_row(vm)),
                        shorter: matches_shorter(&matches_row(vm)),
                        section: true,
                        // A preset only shown, not in use (picked from the
                        // presets' dropdown, not yet applied): dim.
                        tint: browsed(vm).is_some().then(|| dim_tint(vm)),
                        ..Row::default()
                    }],
                    ..ListView::default()
                }),
                ..ControlState::default()
            },
            section_filter::DROP => self
                .filter
                .drop_state(&self.sections(vm), &self.drop_labels),
            // The controller's row reads as the Layout tab's for its page
            // (`pad_presets::Foot`): the same buttons and words.
            "BTN_Accept" if self.of_pad() => self
                .saved_note
                .lit(super::pad_presets::Foot::shown(vm).state(super::pad_presets::FOOT_APPLY)),
            tag if self.of_pad() && foot_role(tag).is_some() => foot_role(tag)
                .map_or_else(ControlState::default, |role| {
                    super::pad_presets::Foot::shown(vm).state(role)
                }),
            "BTN_Cancel" => ControlState {
                text: Some(strings::bytes(strings::BACK)),
                ..ControlState::default()
            },
            // Mouse and Keyboard's row: Default and Discard changes, each
            // greyed where it has nothing to do (`kbm_foot`). It has no
            // Save: its edits are in use and kept at once.
            "BTN_Accept" => ControlState {
                hidden: true,
                ..ControlState::default()
            },
            "BTN_Default" => foot_button(KBM_DEFAULT, &[], self.at_default),
            DISCARD_BUTTON => foot_button(
                super::pad_presets::DISCARD_BUTTON,
                &[super::pad_presets::DISCARD_SHORT],
                !self.changed,
            ),
            section_filter::FILL => self.filter.fill_state(),
            section_filter::PREV_PROMPT | section_filter::NEXT_PROMPT => {
                section_filter::prompt_state(
                    &self.filter,
                    &self.sections(vm),
                    control.tag == section_filter::NEXT_PROMPT,
                )
            }
            section_filter::PREV_ARROW | section_filter::NEXT_ARROW => {
                section_filter::arrow_state(&self.sections(vm))
            }
            // The controller's bindings are the controller menu's.
            "BTN_Filter_Mini" => ControlState {
                hidden: true,
                ..ControlState::default()
            },
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        self.saved_note.clear();
        if self.of_pad() && super::pad_menu::press(tag, super::pad_menu::BINDINGS, out) {
            return;
        }
        match tag {
            TAB_BINDINGS => self.open_tab(Tab::Keys, out),
            TAB_SETTINGS => self.open_tab(Tab::Mouse, out),
            "CB_REVBUTTONS" => {
                let on = vm
                    .settings
                    .get(MOUSE_INVERT)
                    .is_some_and(|value| value == "true");
                out.push(Intent::Setting(MOUSE_INVERT.into(), (!on).to_string()));
            }
            // The controller's: Save, Back, Default and Discard changes,
            // as the Layout tab's page has them.
            "BTN_Accept" if self.of_pad() => {
                super::pad_presets::Foot::shown(vm).press(super::pad_presets::FOOT_APPLY, out);
            }
            "BTN_Cancel" if self.of_pad() => self.back(out),
            // Greyed where the bindings are Default's already.
            "BTN_Default" if self.of_pad() => {
                let foot = super::pad_presets::Foot::shown(vm);
                if !foot.state(super::pad_presets::FOOT_DEFAULT).disabled
                    && !foot.state(super::pad_presets::FOOT_DEFAULT).hidden
                {
                    out.push(Intent::OpenFor(
                        super::pad_presets::CONFIRM,
                        super::pad_presets::DEFAULT_WORD.to_string(),
                    ));
                }
            }
            tag if self.of_pad() && foot_role(tag).is_some() => {
                if let Some(role) = foot_role(tag) {
                    super::pad_presets::Foot::shown(vm).press(role, out);
                }
            }
            // A click on the filter's arrows steps as the triggers do.
            section_filter::PREV_ARROW | section_filter::NEXT_ARROW if !self.filter.drop.open => {
                self.filter
                    .step(tag == section_filter::NEXT_ARROW, &self.sections(vm));
            }
            "BTN_Cancel" => self.back(out),
            // The shown tab's own defaults, as an edit that waits for Save.
            "BTN_Default" if !self.at_default => {
                let reset = match self.tab {
                    Tab::Keys => "keys",
                    Tab::Mouse => MOUSE,
                    Tab::Pad => "pad",
                };
                out.push(Intent::Setting("reset".into(), reset.into()));
            }
            // Discard changes puts back what the page had when it opened,
            // at once: it is the page's undo.
            DISCARD_BUTTON if self.changed => out.extend(restored(&self.before)),
            _ => {}
        }
    }

    /// A click on a row's gun note in the controller's list with all
    /// weapons ("(Guns: also Y (hold))") switches to the "Guns"
    /// view, as X does, the row it is on selected (`select`) and the list
    /// where it was. Mouse and Keyboard's list takes none, nor the
    /// "Guns" view's. A controller never focuses the note.
    fn aside(&mut self, list: &str, _: usize, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        // The switch's "Any weapon |" chooses that side.
        if list == GUN_SWITCH {
            GunSwitch::choose(false, vm, out);
            return true;
        }
        if list != "LST_EventList" || !self.of_pad() || vm.gun_view || self.filter.drop.open {
            return false;
        }
        GunSwitch::toggle(vm, out);
        true
    }

    /// The switch's "Guns" chooses that side.
    fn value(&mut self, list: &str, _: usize, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        if list != GUN_SWITCH {
            return false;
        }
        GunSwitch::choose(true, vm, out);
        true
    }

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        if [super::control_sets::BOX, super::control_sets::DROP].contains(&list) {
            self.work_sets(Some((list, index)), vm, out);
            return;
        }
        match list {
            // Elsewhere on the switch (its X picture): the other side, as X.
            GUN_SWITCH => {
                GunSwitch::toggle(vm, out);
                return;
            }
            section_filter::BOX => {
                self.filter.toggle(&self.sections(vm));
                return;
            }
            section_filter::DROP => {
                self.filter.chose(index, &self.sections(vm));
                return;
            }
            PRESETS_BOX => {
                if !self.filter.drop.open {
                    self.open_presets(vm);
                }
                return;
            }
            // A preset picked is shown, as the Layout tab's list shows it:
            // its Apply (`BTN_Accept`, which takes the focus) puts it in use.
            PRESETS => {
                super::pad_presets::browse_row(vm, index, out);
                self.presets.close();
                self.sent = Some("BTN_Accept");
                return;
            }
            _ => {}
        }
        match self.lines(vm).into_iter().nth(index) {
            Some(Line::Binding(row)) if !row.action.is_empty() => {
                // In the "Guns" view, the binding with a gun.
                let (key, _) = layer_setting(
                    self.device(),
                    vm.gun_view && self.of_pad(),
                    &row.action,
                    &row.key,
                );
                // On a controller an action on more than one button
                // (`bind_more`): the button the cursor is on, or "+ Add".
                if self.of_pad() && row_cap(row, Device::Pad) > 1 {
                    let Some(at) = self.box_at(index, vm) else {
                        return;
                    };
                    out.push(Intent::OpenFor("key_entry", format!("{key}{}", at.word())));
                    return;
                }
                out.push(Intent::OpenFor("key_entry", key));
            }
            _ => {}
        }
    }

    /// Back closes the page, and asks nothing: every edit is in use and
    /// kept already. On the controller's tab an open section filter
    /// closes first.
    fn back(&mut self, out: &mut Vec<Intent>) {
        if self.sets.drop.close() {
            self.sent = Some(Tab::Pad.first());
            return;
        }
        if self.filter.close() {
            self.sent = Some(Tab::Pad.first());
            return;
        }
        if self.presets.close() {
            self.sent = Some(Tab::Pad.first());
            return;
        }
        out.push(Intent::Close);
    }

    /// Notes whether a binding changed since the page opened, for `back`.
    fn window(&mut self, _: (f32, f32), vm: &ViewModel) {
        self.gun.changed(vm);
        self.sets.sync(vm);
        self.presets_words = (super::pad_presets::apply_rows(vm).into_iter())
            .map(|(_, words)| strings::bytes(&words))
            .collect();
        self.weapons = super::control_sets::weapon_words(vm);
        self.shorter = super::control_sets::shorter(vm).to_vec();
        self.switch_badge = vm
            .pad_playing
            .then(|| crate::icons::pad_texture(&vm.pad_kind, SWITCH_BUTTON));
        let live = live_set(vm);
        if live != self.before_of {
            let mut opened =
                (self.before_others.remove(&live)).unwrap_or_else(|| kept(self.tab, vm));
            // What every set shares is as it was when the page opened, not
            // as it is now that this set is first looked at.
            for (key, value) in (opened.iter_mut()).filter(|(key, _)| in_every_set(key, vm)) {
                if let Some((_, was)) = self.before.iter().find(|(own, _)| own == key) {
                    value.clone_from(was);
                }
            }
            let left = std::mem::replace(&mut self.before, opened);
            let of = std::mem::replace(&mut self.before_of, live);
            self.before_others.insert(of, left);
        }
        self.changed = kept(self.tab, vm) != self.before;
        let sections = self.sections(vm);
        self.section_count = sections.len();
        let foot = super::pad_presets::Foot::shown(vm);
        self.saved_note.watch(vm, false);
        self.at_default = !self.of_pad() && keys_at_default(self.tab, vm);
        self.foot = if self.of_pad() {
            foot.wanted()
        } else {
            Vec::new()
        };
        self.foot_fit = if self.of_pad() {
            (foot.fits().into_iter())
                .filter_map(|(role, weight, words)| Some((foot_tag(role)?, weight, words)))
                .collect()
        } else {
            (kbm_foot().into_iter())
                .zip([KBM_DEFAULT, super::pad_presets::DISCARD_SHORT])
                .map(|((tag, weight), words)| (tag, weight, strings::bytes(words)))
                .collect()
        };
        if self.of_pad() {
            self.matches = matches_row(vm);
            // The room the line keeps is at least the Custom bindings'
            // name's, so that the first edit never moves the filter.
            let custom = format!("{MATCHES_ROW}{CUSTOM_LABEL}");
            self.matches_room = if self.matches.len() >= custom.len() {
                self.matches.clone()
            } else {
                custom
            };
            self.section_names = (sections.into_iter()).map(|section| section.name).collect();
        }
    }

    /// While a pad plays, its bumpers step the tabs and its triggers the
    /// sections: moving stops on none of them, nor on the section's arrows.
    fn passed_by(&self, tag: &str, vm: &ViewModel) -> bool {
        super::pad_menu::passes(tag, vm)
            || (vm.pad_playing && self.of_pad() && section_filter::STEPPED.contains(&tag))
    }

    /// The description box only tells the focused row, so it takes no
    /// focus itself. With the focus it would tell nothing, and nothing on
    /// the page would be lit.
    fn takes_focus(&self, tag: &str, vm: &ViewModel) -> bool {
        // The switch of sets of controls: its dropdown alone while open;
        // its box by the pointer, and by a pad's right stick's click,
        // never reached by moving.
        if self.sets.drop.open {
            return tag == super::control_sets::DROP;
        }
        if tag == super::control_sets::DROP || (tag == super::control_sets::BOX && vm.pad_playing) {
            return false;
        }
        if self.filter.drop.open {
            return tag == section_filter::DROP;
        }
        if self.presets.open {
            return tag == PRESETS;
        }
        // While a pad plays, the dropdowns' boxes are opened by Y alone
        // (a tap, a hold), never reached by moving: the mouse still clicks
        // them.
        if vm.pad_playing && self.of_pad() && [section_filter::BOX, PRESETS_BOX].contains(&tag) {
            return false;
        }
        ![
            "LB_DESC",
            section_filter::DROP,
            section_filter::PREV_PROMPT,
            section_filter::NEXT_PROMPT,
            MATCHES,
            PRESETS,
            FRAME,
        ]
        .contains(&tag)
    }

    /// The section filter's words as its box has room for them
    /// (`section_filter::labels`), and its dropdown as wide as its
    /// sections' names need, out to the list's left.
    fn fit_drawn(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        if self.tab != Tab::Mouse {
            self.sets.fit(gui, textures, source);
        }
        // The row's save buttons narrower where another button's words
        // would not fit (`pad_presets::fit_foot`).
        let frame = if gui.find(FRAME).is_some() {
            FRAME
        } else {
            "LST_EventList"
        };
        super::pad_presets::fit_foot(
            gui,
            textures,
            source,
            frame,
            ("BTN_Cancel", strings::BACK.as_bytes()),
            &self.foot_fit,
        );
        // The switch's widths with each of its first side's words, in the
        // order they are tried: "Any weapon" at full size, tighter, then
        // smaller (`SWITCH_SIZES`); then "All" so; last "Guns"
        // alone, only where neither side fits beside the other at all.
        let switch_proto = gui
            .find(GUN_SWITCH)
            .and_then(|switch| switch.proto.as_deref())
            .cloned();
        let base = (switch_proto.as_ref())
            .and_then(|proto| proto.own.text_size)
            .unwrap_or(1.0);
        // A mode's own names for them in each of their wordings, at one size
        // before a smaller.
        let steps = [0, 1].map(|side: usize| {
            let whole = self.weapons[side].clone();
            let forms = super::control_sets::forms(&self.shorter, &whole);
            std::iter::once(whole).chain(forms).collect::<Vec<_>>()
        });
        let step = |side: usize, at: usize| {
            (steps[side].get(at).or(steps[side].last())).map_or_else(String::new, String::clone)
        };
        let count = steps[0].len().max(steps[1].len());
        let mut tried: Vec<SwitchFit> = Vec::new();
        for (from, to) in [(0, 2), (2, SWITCH_ALL.len())] {
            for size in SWITCH_SIZES {
                for at in 0..count {
                    tried.extend(
                        switch_all(&step(0, at))
                            .into_iter()
                            .take(to)
                            .skip(from)
                            .map(|all| SwitchFit {
                                all: Some(all),
                                guns: step(1, at),
                                size,
                            }),
                    );
                }
            }
        }
        let alone = |guns: String| SwitchFit {
            all: None,
            guns,
            size: 1.0,
        };
        tried.extend(steps[1].iter().cloned().map(alone));
        let mut switch_wide = |fit: &SwitchFit| {
            let mut proto = switch_proto.clone()?;
            proto.own.text_size = Some(base * fit.size);
            let wide = crate::paint::aside_row_wide(
                textures,
                source,
                &proto,
                (
                    &strings::bytes(fit.all.as_deref().unwrap_or("")),
                    &strings::bytes(&fit.guns),
                    self.switch_badge.as_deref(),
                ),
            )?;
            Some(wide.ceil() as i32)
        };
        let switch_wides: Vec<(i32, SwitchFit)> = (tried.into_iter())
            .filter_map(|fit| Some((switch_wide(&fit)?, fit)))
            .collect();
        // A mode's name for guns cut short, for a line where not even its
        // shortest leaves the presets' box any room.
        let switch_cuts: Vec<(i32, SwitchFit)> = (self.weapons[1] != WITH_GUNS)
            .then(|| cut_names(&step(1, count)))
            .into_iter()
            .flatten()
            .map(alone)
            .filter_map(|fit| Some((switch_wide(&fit)?, fit)))
            .collect();
        let narrowest = switch_wides.last().map_or(0, |(wide, _)| *wide);
        if !self.of_pad() {
            return;
        }
        // The filter keeps to the line's right three fifths, so that the
        // preset's name keeps its room in a small window: the filter's
        // words shorten first.
        let list = gui.find("LST_EventList").map(|list| list.extent);
        let leftmost = list.map_or(0, |list| list.left + list.width * 2 / 5);
        // Further right where the line's shortest words still need the
        // room (a long name in a small window), so that they are never cut
        // off: the filter's words are cut first. The filter keeps two fifths of the line at least.
        let ends = |words: &[u8], textures: &mut dyn crate::draw::Textures| {
            gui.find(MATCHES)
                .and_then(|matches| matches.proto.as_deref())
                .and_then(|proto| {
                    let wide = crate::paint::row_wide(textures, source, proto, words, &[])?;
                    let extra =
                        proto.extent.width as f32 - crate::paint::row_room(textures, proto, false);
                    Some(
                        proto.extent.left
                            + (wide
                                + extra
                                + proto.extent.height as f32 * section_filter::BADGE_ROOM)
                                .ceil() as i32,
                    )
                })
        };
        // Its shortest form, else its whole name where it has none
        // ("Default", "Custom bindings").
        let shortest = matches_shorter(&self.matches_room)
            .pop()
            .unwrap_or_else(|| strings::bytes(&self.matches_room));
        let shortest = super::control_sets::row_forms(&self.shorter, &shortest)
            .pop()
            .unwrap_or(shortest);
        let words_end = ends(&shortest, textures);
        // The least of the name the box shows, cut (`cut_names`).
        let least_end = cut_names(&fmt_odyssey::code_page(&shortest))
            .pop()
            .and_then(|words| ends(&strings::bytes(&words), textures));
        // The switch beside them at its narrowest with both its sides
        // ("All |" and "Guns", at the smallest size): the filter's
        // words shorten for it first, so that "Guns" stands alone
        // only where even that does not fit.
        // The first of them, in the order tried, that leaves the filter its
        // three fifths, else the narrowest.
        let boths: Vec<i32> = (switch_wides.iter())
            .filter(|(_, fit)| fit.all.is_some())
            .map(|(wide, _)| *wide)
            .collect();
        let most = list.map(|list| list.left + list.width * 3 / 5);
        let both = (boths.iter().copied())
            .find(|wide| {
                words_end
                    .zip(most)
                    .is_some_and(|(end, most)| end + FILTER_GAP + wide + FILTER_GAP <= most)
            })
            .or(boths.iter().copied().min())
            .unwrap_or(narrowest);
        let needed = words_end.map(|end| end + FILTER_GAP + both + FILTER_GAP);
        let leftmost = match (needed, list) {
            (Some(needed), Some(list)) => leftmost.max(needed.min(list.left + list.width * 3 / 5)),
            _ => leftmost,
        };
        // The box as wide as the game's own sections' names need, and the
        // line's words up to it. A mod's section (named for the mod) takes
        // no room from the presets' box: a longer name is cut in the box
        // (`section_filter::labels`), and shows whole in the dropdown.
        let own: Vec<String> = (self.section_names.iter())
            .filter(|name| {
                SECTIONS.iter().any(|(heading, _)| heading == name) || *name == OTHER_SECTION
            })
            .cloned()
            .collect();
        // "Any weapon | Guns" in the line's middle where it leaves the
        // presets' box its shortest words and the section box its names:
        // both boxes reach to it, wider than they need.
        // The section filter in from the list's frame, so that RT's picture
        // at its end stays clear of the frame's line.
        let clear = gui.find(section_filter::BOX).map_or(0, |boxed| {
            (boxed.extent.height as f32 * FRAME_CLEAR).round() as i32
        });
        for control in &mut gui.controls {
            if [
                section_filter::BOX,
                section_filter::DROP,
                section_filter::FILL,
            ]
            .contains(&control.tag.as_str())
            {
                control.extent.width -= clear;
                if let Some(proto) = control.proto.as_deref_mut() {
                    proto.extent.width -= clear;
                }
                if let Some(bar) = control.scrollbar.as_deref_mut() {
                    bar.extent.left -= clear;
                }
            }
        }
        // Its divider ("|") under the middle of the menu's title, where the
        // tabs are centred too.
        let centre = gui
            .find("LBL_Title")
            .map(|title| title.extent.left + title.extent.width / 2);
        let widest = switch_wides.first().map(|(wide, _)| *wide);
        let divider = switch_proto.as_ref().and_then(|proto| {
            let mut proto = proto.clone();
            proto.own.text_size = Some(base * SWITCH_SIZES[0]);
            crate::paint::aside_mark_from_right(
                textures,
                source,
                &proto,
                (
                    b"|",
                    &strings::bytes(&self.weapons[1]),
                    self.switch_badge.as_deref(),
                ),
            )
        });
        let middle = match (centre, widest, divider) {
            (Some(centre), Some(wide), Some(divider)) => {
                let switch_left = centre + divider.round() as i32 - wide;
                words_end
                    .is_none_or(|end| end + FILTER_GAP <= switch_left)
                    .then_some((switch_left + wide + FILTER_GAP, wide))
            }
            _ => None,
        };
        let placed = section_filter::fit_box_from(
            gui,
            (textures, source),
            &own,
            leftmost,
            middle.map(|(from, _)| from),
            self.switch_badge.is_some(),
        );
        // In the middle: the switch at its widest, whatever room it has.
        let centred = middle
            .filter(|(from, _)| placed == Some(*from))
            .map(|(_, wide)| wide);
        if let Some(left) = placed {
            // The switch just left of the filter, and the line's words up
            // to it.
            // At its widest that leaves the line's shortest words their
            // room: "Any weapon |", "All |", or "Guns" alone.
            let room = left - FILTER_GAP - words_end.map_or(0, |end| end + FILTER_GAP);
            let most = left - FILTER_GAP - least_end.map_or(0, |end| end + FILTER_GAP);
            let (switch_wide, fit) = (switch_wides.iter())
                .find(|(wide, _)| centred.is_some_and(|centred| *wide == centred) || *wide <= room)
                .or(switch_wides
                    .last()
                    .filter(|(wide, _)| *wide <= most || switch_cuts.is_empty()))
                .or(switch_cuts.iter().find(|(wide, _)| *wide <= most))
                .or(switch_cuts.last())
                .cloned()
                .unwrap_or_else(|| (narrowest, alone(self.weapons[1].clone())));
            let size = fit.size;
            self.switch_fit = Some(fit);
            self.switch_placed.clone_from(&self.switch_badge);
            self.weapons_placed.clone_from(&self.weapons);
            let left = fit_switch(gui, left - FILTER_GAP, switch_wide);
            for control in &mut gui.controls {
                if control.tag == GUN_SWITCH
                    && let Some(proto) = control.proto.as_deref_mut()
                {
                    proto.own.text_size = Some(base * size);
                }
            }
            for control in &mut gui.controls {
                if control.tag == MATCHES {
                    control.extent.width = left - FILTER_GAP - control.extent.left;
                    if let Some(proto) = control.proto.as_deref_mut() {
                        proto.extent.width = left - FILTER_GAP - proto.extent.left;
                    }
                }
            }
        }
        self.place_presets(gui, textures, source);
        self.filter_labels =
            section_filter::labels(gui, textures, source, &self.section_names, &self.shorter);
        let list_left = gui.find("LST_EventList").map_or(0, |list| list.extent.left);
        // The dropdown from the box's left, at least as wide as the box
        // and as wide as its longest section's name, its right edge no
        // further than the box's (a longer name widens it leftward).
        let names: Vec<Vec<u8>> = (self.section_names.iter())
            .map(|name| strings::bytes(name))
            .collect();
        let under = gui
            .find(section_filter::BOX)
            .map_or([0, 0], |boxed| [boxed.extent.left, boxed.extent.width]);
        section_filter::fit_width(
            gui,
            (textures, source),
            section_filter::PARTS,
            &names,
            under,
            [list_left, under[0] + under[1]],
        );
        self.drop_labels = section_filter::drop_labels(gui, textures, source, &self.section_names);
        // The presets box's words: the first of its forms that fits left of
        // its arrow and View's button, which the painter's own choice
        // (`shown_words`) counts as room for words.
        self.box_words = Vec::new();
        if let Some(proto) = gui
            .find(PRESETS_BOX)
            .and_then(|boxed| boxed.proto.as_deref())
            .cloned()
        {
            let room = crate::paint::row_room(textures, &proto, false)
                - proto.extent.height as f32 * section_filter::BADGE_ROOM;
            let name = self.matches.clone();
            // A mod's names in their shorter wordings, then the last of them
            // cut.
            let named = super::control_sets::forms(&self.shorter, row_title(&name));
            let cuts = cut_names(named.last().map_or(row_title(&name), String::as_str));
            let whole = std::iter::once(strings::bytes(&name))
                .chain(matches_shorter(&name))
                .collect();
            let mut forms = std::iter::once(strings::bytes(&format!("{PRESET_LABEL}{name}")))
                .chain(super::control_sets::with_forms(&self.shorter, whole))
                .chain(cuts.iter().map(|words| strings::bytes(words)));
            let mut fits = |words: &[u8]| {
                crate::paint::row_wide(textures, source, &proto, words, &[])
                    .is_none_or(|wide| wide <= room)
            };
            self.box_words = forms.find(|words| fits(words)).unwrap_or_else(Vec::new);
            self.box_for = name;
        }
        let foot = gui
            .find("LST_EventList")
            .map(|list| list.extent.top + list.extent.height);
        if let Some(foot) = foot {
            section_filter::fit_drop(gui, section_filter::PARTS, self.section_names.len(), foot);
        }
    }

    /// Shown from the Layout tab (`pad_menu::show`), the list puts its
    /// cursor on the action's row once.
    fn cursor_to(&mut self, vm: &ViewModel) -> Option<(&'static str, usize)> {
        if self.sets.drop.open {
            return self.sets.drop.cursor_to(super::control_sets::DROP);
        }
        if let Some(action) = self.show.take() {
            let index = (self.lines(vm).iter())
                .position(|line| matches!(line, Line::Binding(row) if row.action == action));
            if let Some(index) = index {
                self.at_row = Some(index);
                self.at_cell = 0;
                self.focus = Some("LST_EventList".into());
                return Some(("LST_EventList", index));
            }
        }
        if std::mem::take(&mut self.presets_due) && !self.presets.open && !self.filter.drop.open {
            self.open_presets(vm);
            self.sent = Some(PRESETS);
        }
        if self.presets.open {
            return self.presets.cursor_to(PRESETS);
        }
        self.filter.cursor_to()
    }

    /// The section filter's arrows and its lit heading
    /// (`section_filter::quads`).
    fn quads(
        &self,
        gui: &fmt_odyssey::gui::Gui,
        vm: &ViewModel,
        painter: &mut crate::paint::Painter,
    ) -> Vec<crate::draw::Quad> {
        if !self.of_pad() {
            return if self.tab == Tab::Keys {
                self.sets.quads(gui, vm, painter)
            } else {
                Vec::new()
            };
        }
        let mut quads = section_filter::quads(
            gui,
            &self.filter,
            &self.sections(vm),
            "LST_EventList",
            vm.pad_playing,
            painter,
        );
        // The presets' box's arrow.
        if let Some(proto) = gui
            .find(PRESETS_BOX)
            .and_then(|boxed| boxed.proto.as_deref())
        {
            let colour = section_filter::words_colour(proto, painter);
            quads.extend(section_filter::drop_arrow(
                proto,
                self.presets.open,
                vm.pad_playing,
                colour,
            ));
            if self.presets.open {
                quads.extend(section_filter::drop_outline(gui, PRESETS_PARTS, colour));
            }
        }
        let mut quads = self.sets.uncovered(gui, quads);
        quads.extend(self.sets.quads(gui, vm, painter));
        quads
    }

    fn jump_to(&mut self, _: &ViewModel) -> Option<(&'static str, usize, usize)> {
        self.filter.jump_to("LST_EventList")
    }

    fn list_scrolled(&mut self, list: &str, first: usize, row: usize) {
        if list == super::control_sets::DROP {
            self.sets.drop.drop_scrolled(row);
        }
        if list == "LST_EventList" {
            self.filter.listed(first, row);
        } else if list == section_filter::DROP {
            self.filter.drop_scrolled(row);
        } else if list == PRESETS {
            self.presets.drop_scrolled(row);
        }
    }

    /// On the controller's list the pad's Y opens the section filter
    /// (`raw`), and the triggers jump the list a section back or on,
    /// stopping at its ends, in place of stepping the menu's tabs, which
    /// the bumpers still step.
    fn key(&mut self, key: crate::input::Key, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        use crate::input::Key;
        self.saved_note.clear();
        // On Mouse and Keyboard the pad's Y is held to discard, and a tap
        // does nothing: it does not press Default.
        if !self.of_pad() {
            return key == Key::Second;
        }
        // The list waits while a dropdown is open over it.
        let dropped = self.filter.drop.open || self.presets.open || self.sets.drop.open;
        match key {
            // Left and Right step along a row's buttons: at the ends they
            // stop. Neither dropdown's box takes the focus from them: Y
            // opens the section filter (`raw`), and View the presets' (`key`).
            Key::Left | Key::Right
                if self.focus.as_deref() == Some("LST_EventList") && !self.filter.drop.open =>
            {
                let boxes = (self.cursor_row(vm)).and_then(|index| self.boxes_of(index, vm));
                let cell = boxes.as_ref().map_or(0, |(keys, cap)| {
                    let count = keys.len() + usize::from(keys.len() < *cap);
                    self.at_cell.min(count.saturating_sub(1))
                });
                if key == Key::Left && cell == 0 {
                    return true;
                }
                let last = boxes.as_ref().is_none_or(|(keys, cap)| {
                    cell + 1 >= keys.len() + usize::from(keys.len() < *cap)
                });
                key == Key::Right && last
            }
            Key::Second => true,
            // X switches the list between the bindings with any weapon and
            // those with a gun (`GunSwitch`).
            Key::Primary => {
                if !dropped {
                    GunSwitch::toggle(vm, out);
                }
                true
            }
            Key::PrevPage | Key::NextPage => {
                if !dropped {
                    self.filter.step(key == Key::NextPage, &self.sections(vm));
                }
                true
            }
            // View opens the presets' dropdown, or closes it, as on the
            // Layout tab (`pad_menu::PRESETS_BUTTON`): the dropdown opens
            // at the next cursor (`cursor_to`), which has the bindings. The
            // mode switch's dropdown it only closes, as there.
            Key::Third => {
                if self.sets.drop.close() || self.presets.close() {
                    self.sent = Some(Tab::Pad.first());
                } else if !self.filter.drop.open {
                    self.presets_due = true;
                }
                true
            }
            _ => false,
        }
    }

    /// The pad's Y opens the section filter, or closes it, as it is let
    /// go: Y went down on this tab, so a release left over from a box over
    /// it (`covered`) does nothing. The left stick's click on a binding's
    /// row shows it on the Layout tab, its button's callout lit, as a
    /// right click on the row does (`pad_menu::SHOW_BUTTON`).
    fn raw(&mut self, key: &str, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        self.pushed.note(key);
        // The right stick's click works the switch of sets of controls.
        if self.tab != Tab::Mouse && key == super::control_sets::DOWN && vm.pad_sets.len() > 1 {
            self.work_sets(None, vm, out);
            return true;
        }
        if !self.of_pad() || self.presets.open || self.sets.drop.open {
            return false;
        }
        if key == super::pad_menu::Y_DOWN {
            self.y_down = true;
        }
        if key == super::pad_menu::Y_UP && std::mem::take(&mut self.y_down) {
            let was = self.filter.drop.open;
            self.filter.toggle(&self.sections(vm));
            if was {
                self.sent = Some(Tab::Pad.first());
            }
        }
        if key == super::pad_menu::SHOW_DOWN
            && !self.filter.drop.open
            && self.focus.as_deref() == Some("LST_EventList")
            && let Some(index) = self.cursor_row(vm)
        {
            self.show_on_layout(index, vm, out);
            return true;
        }
        false
    }

    /// A click outside the section filter's open dropdown closes it, as
    /// in the Layout tab's picker: on its box too, which does not take the
    /// focus while it is open. So does the wheel turned outside it, which
    /// then scrolls the list under it: left open, the dropdown stood over
    /// a list scrolled away from the section it named.
    fn pointer(&mut self, pointer: crate::screen::Pointer<'_>, _: &ViewModel, _: &mut Vec<Intent>) {
        if self.sets.pointer(&pointer) {
            self.sent = Some(Tab::Pad.first());
        }
        // A click anywhere but on the presets' rows closes them.
        if pointer.press && self.presets.open && self.presets.outside(PRESETS_PARTS, pointer.under)
        {
            self.presets.close();
            self.sent = Some(Tab::Pad.first());
        }
        if (pointer.press || pointer.notches != 0.0)
            && (self.filter.drop).outside(section_filter::PARTS, pointer.under)
        {
            self.filter.close();
            self.sent = Some(Tab::Pad.first());
        }
    }

    /// A box over the tab (its questions, the key entry) takes Y's letting
    /// go: Y down before it opens nothing after.
    fn covered(&mut self) {
        self.y_down = false;
    }

    fn animate(&mut self, dt: f32, _: Option<&str>) {
        self.pushed.tick(dt);
        self.filter.tick(dt);
        self.gun.tick(dt);
        self.saved_note.tick(dt);
    }

    /// Tells the game the first edit's note was shown (`pad_presets::
    /// CUSTOM_TOLD`).
    fn advance(&mut self, _: f32, out: &mut Vec<Intent>) {
        if std::mem::take(&mut self.fresh) {
            out.push(Intent::Setting(PAD_SET_VIEW.into(), String::new()));
        }
        self.saved_note.told(out);
    }

    fn hint_note(&self) -> Option<(Vec<u8>, f32)> {
        self.saved_note.hint()
    }

    fn pad_hints(&self, vm: &ViewModel) -> Option<Vec<(&'static [&'static str], Vec<u8>)>> {
        const NORTH: &[&str] = &["North"];
        const SETS: &[&str] = &[super::control_sets::BUTTON];
        // Mouse and Keyboard's Y does nothing.
        if !self.of_pad() {
            let words = self.sets.hint(vm).filter(|_| self.tab == Tab::Keys);
            return Some(
                (words.iter())
                    .map(|words| (SETS, strings::bytes(words)))
                    .collect(),
            );
        }
        const TRIGGERS: &[&str] = &["LeftTrigger2", "RightTrigger2"];
        // While the dropdown is open, Y closes it, and the triggers wait
        // for it to close.
        if self.filter.drop.open {
            return Some(vec![(NORTH, strings::bytes(section_filter::OPEN_HINT))]);
        }
        if self.presets.open || self.sets.drop.open {
            return Some(Vec::new());
        }
        const VIEW: &[&str] = &[super::pad_menu::PRESETS_BUTTON];
        const SHOW: &[&str] = &[super::pad_menu::SHOW_BUTTON];
        let mut hints: Vec<(&'static [&'static str], Vec<u8>)> = vec![
            switch_hint(vm),
            (NORTH, strings::bytes(section_filter::OPEN_HINT)),
            (VIEW, strings::bytes(PRESETS_HINT)),
            (TRIGGERS, strings::bytes(section_filter::JUMP_HINT)),
        ];
        if !super::control_sets::guns(vm) {
            hints.remove(0);
        }
        if let Some(words) = self.sets.hint(vm) {
            hints.push((SETS, strings::bytes(&words)));
        }
        // The left stick's click shows the row's binding on the Layout tab (`raw`), where
        // the row has one.
        if self.focus.as_deref() == Some("LST_EventList")
            && (self.cursor_row(vm)).is_some_and(|index| self.layout_target(index, vm).is_some())
        {
            hints.push((SHOW, strings::bytes(super::pad_menu::SHOW_ON_LAYOUT)));
        }
        Some(hints)
    }

    fn pad_hint_shorter(&self, words: &[u8]) -> Vec<Vec<u8>> {
        switch_hint_shorter(words, &self.shorter)
    }

    /// A on the Save button says what it does, and nothing while it says
    /// Preset active.
    fn select_hint(&self, focus: &str, vm: &ViewModel) -> Option<String> {
        if !self.of_pad() {
            return None;
        }
        match focus {
            "BTN_Accept" => Some(super::pad_presets::Foot::shown(vm).apply_hint().to_string()),
            SAVE_NEW_BUTTON => Some(super::pad_presets::SAVE_NEW.to_string()),
            PRESETS_BOX => Some(PRESETS_HINT.to_string()),
            "LST_EventList" => self.box_hint(vm),
            _ => None,
        }
    }

    fn reshapes(&mut self) -> bool {
        if self.tab != Tab::Mouse && self.sets.reshapes() {
            return true;
        }
        if self.of_pad() && self.presets_words != self.presets_placed {
            return true;
        }
        if self.matches_room != self.matches_placed {
            self.matches_placed.clone_from(&self.matches_room);
            return true;
        }
        if self.of_pad()
            && self.switch_fit.is_some()
            && (self.switch_badge != self.switch_placed || self.weapons != self.weapons_placed)
        {
            self.switch_placed.clone_from(&self.switch_badge);
            self.weapons_placed.clone_from(&self.weapons);
            return true;
        }
        // The row placed and fitted again at once, as either changes.
        if self.foot != self.foot_placed || self.foot_fit != self.foot_fitted {
            self.foot_placed.clone_from(&self.foot);
            self.foot_fitted.clone_from(&self.foot_fit);
            return true;
        }
        self.of_pad()
            && self.section_count != self.drop_rows.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn reshape_keeps_focus(&self) -> bool {
        true
    }

    fn first_focus(&self) -> Option<&str> {
        Some(self.tab.first())
    }

    fn focus_to(&mut self, _: &ViewModel) -> Option<String> {
        self.sent.take().map(str::to_string)
    }

    /// Compact rows: a line each, the action at its left and its binding's
    /// buttons at its right, no framed box around each (KOTOR's are a
    /// box two lines tall).
    fn shape(&self, gui: &mut fmt_odyssey::gui::Gui) {
        // Mouse and Keyboard's two tabs show different controls, so the
        // focus moves to the nearest control in the direction pressed.
        if !self.of_pad() {
            super::unlink(gui);
        }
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
        plain_rows(proto);
        self.add_filter(gui);
        self.add_discard(gui);
    }

    /// Another tab's list starts at its top.
    fn lists_anew(&mut self) -> bool {
        std::mem::replace(&mut self.listed, self.tab) != self.tab
    }
}

/// A list's rows (`proto`) with no frame, the focused one a bar of the
/// highlight's fill, edgeless, and their words at the left.
pub(super) fn plain_rows(proto: &mut fmt_odyssey::gui::Control) {
    use fmt_odyssey::gui::align;
    proto.border = None;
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

/// The binding `key` as the lists name it: the keyboard's or the mouse's
/// (`keys`), or the controller's by the pad in use.
pub(super) fn binding_name(keys: bool, key: &str, vm: &ViewModel) -> String {
    let device = if keys { Device::Keys } else { Device::Pad };
    (key.split(','))
        .map(|key| device.shown(key, vm))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `text` with each `{action}` (a settings' name, as `{zoom_in}`) as what
/// the action is bound to now, in the bindings in use (`ViewModel::pad_keys`,
/// not the preset the Layout tab last showed): the pad's button while a pad plays, falling
/// back to the keyboard binding for keyboard-only actions (such as
/// `{console}`). A brace that names no action stays as written.
pub fn with_bindings(text: &str, vm: &ViewModel) -> String {
    let substitute = |text: String, device: Device| {
        let rows = match device {
            Device::Keys => &vm.keys,
            Device::Pad => &vm.pad_keys,
        };
        rows.iter().fold(text, |text, row| {
            let key = match device {
                Device::Keys => row.key.clone(),
                Device::Pad => set_expanded_in(&row.key, rows),
            };
            text.replace(&format!("{{{}}}", row.action), &device.shown(&key, vm))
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

/// How a Commas row shows `action`'s button `chord`: the button's
/// picture, a chord's as one (the modifier's, a plus and the button's,
/// `icons::pad_texture`), and the words after it for a hold, "(hold)", or a
/// long one (`LONG_HOLD`), "(long hold)". A chord on an unbound chord
/// modifier keeps its words (`chord_name`), with no picture.
fn comma_shown(action: &str, chord: &str, vm: &ViewModel) -> (Option<Vec<u8>>, Option<String>) {
    // A slot of the second set (`SecondSet+South`) waits on the chord
    // modifier too where Second set does: no picture is named so
    // ("none+RightTrigger+South"), and its box was left empty.
    if chord.starts_with(UNBOUND_MODIFIER_PREFIX)
        || set_expanded(chord, vm).starts_with(UNBOUND_MODIFIER_PREFIX)
    {
        return (Some(strings::bytes(&chord_name(chord, vm))), None);
    }
    let (pressed, held) = match chord.strip_suffix(HOLD_SUFFIX) {
        Some(pressed) => (pressed, true),
        None => (chord, false),
    };
    let words = held.then(|| {
        strings::bytes(if long_hold(action) {
            LONG_HELD_WORD
        } else {
            HELD_WORD
        })
    });
    (
        words,
        Some(crate::icons::pad_texture(
            &vm.pad_kind,
            &set_expanded(pressed, vm),
        )),
    )
}

/// Words with each pad binding of `chords` as its picture, for a row's
/// words beside its binding (`Row::aside`): `{}` in `form` is where they
/// go, joined with commas, each as the key entry names it (`pad_token`,
/// "(hold)" after a held one). The words with a `paint::BUTTON_MARK` for
/// each picture, and the pictures in order (`button_words`).
pub fn pictured(form: &str, chords: &[&str], vm: &ViewModel) -> (Vec<u8>, Vec<String>) {
    let tokens: Vec<String> = chords.iter().map(|chord| pad_token(chord)).collect();
    button_words(&form.replace("{}", &tokens.join(", ")), vm)
}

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
    // A slot of the second set while Second set waits on an unbound chord
    // modifier waits on it too.
    let expanded = set_expanded(chord, vm);
    if expanded != chord && expanded.starts_with(UNBOUND_MODIFIER_PREFIX) {
        return chord_name(&expanded, vm);
    }
    // The second set's chords by Second set's own buttons, or with it
    // unbound by its name ("Second set+A"), never the stand-in's.
    (set_expanded(chord, vm).split('+'))
        .map(|part| {
            if part == SECOND_SET_NAME {
                SECOND_SET_LABEL.to_string()
            } else {
                button(modifier_button(part))
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Second set's chord (`SECOND_SET`) in `rows`, by its buttons' settings
/// names without its hold (`LB+RightTrigger`): its own binding, the first
/// where it has more (`second_sets_in`). None while it is unbound.
pub fn second_set_in(rows: &[KeyRow]) -> Option<&str> {
    second_sets_in(rows).into_iter().next()
}

/// Every chord Second set is on in `rows`, as `second_set_in` names its
/// first: each of them starts the second set.
pub fn second_sets_in(rows: &[KeyRow]) -> Vec<&str> {
    (rows.iter())
        .find(|row| row.action == SECOND_SET && !row.also)
        .map_or_else(Vec::new, row_keys)
        .into_iter()
        .filter(|key| *key != "none")
        .map(|key| key.strip_suffix(HOLD_SUFFIX).unwrap_or(key))
        .collect()
}

/// `chord` with the second set's stand-in (`SECOND_SET_NAME`) as Second
/// set's buttons in the bindings the controller menu shows (`pad_rows`):
/// `SecondSet+South` as `LB+RightTrigger+South`, and `SecondSet` alone as
/// `LB+RightTrigger`. Any other, or with Second set unbound, as it is.
pub fn set_expanded(chord: &str, vm: &ViewModel) -> String {
    set_expanded_in(chord, pad_rows(vm))
}

/// `set_expanded` by the bindings `rows`.
fn set_expanded_in(chord: &str, rows: &[KeyRow]) -> String {
    match (chord.strip_prefix(SECOND_SET_NAME), second_set_in(rows)) {
        (Some(rest), Some(set)) => format!("{set}{rest}"),
        _ => chord.to_string(),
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
/// The words before the picture of a button that is held, of one pressed
/// with the chord modifier (`{with}` is the modifier's name), and of one
/// held with it, as the Layout tab's callouts word them (`pad_presets`).
pub const HOLD_WORDS: &str = "Hold:";
pub const WITH_WORDS: &str = "With {with}:";
pub const WITH_HOLD_WORDS: &str = "With {with}, hold:";

/// A pad binding as a row shows it at its right end: the words that say
/// how its button is pressed, and the button's picture after them. A
/// click alone has no words. A hold has "Hold:", a chord "With LB:" and a
/// held chord "With LB, hold:", before the picture of the button alone. A
/// chord waiting on an unbound chord modifier keeps the words that say so
/// before its button. No binding shows nothing.
pub(super) fn pad_shown(binding: &str, vm: &ViewModel) -> (Option<Vec<u8>>, Option<String>) {
    if binding.is_empty() {
        return (None, None);
    }
    let waiting = binding.strip_prefix(UNBOUND_MODIFIER_PREFIX);
    let key = waiting.unwrap_or(binding);
    let (pressed, held) = match key.strip_suffix(HOLD_SUFFIX) {
        Some(pressed) => (pressed, true),
        None => (key, false),
    };
    let (modifier, button) = match pressed.split_once('+') {
        Some((modifier, button)) => (Some(modifier), button),
        None => (None, pressed),
    };
    let words = match (waiting, modifier, held) {
        (Some(_), _, true) => Some(format!("{UNBOUND_MODIFIER_WORDS} {HOLD_WORDS}")),
        (Some(_), _, false) => Some(UNBOUND_MODIFIER_WORDS.to_string()),
        (None, Some(modifier), held) => {
            let words = if held { WITH_HOLD_WORDS } else { WITH_WORDS };
            Some(words.replace("{with}", &chord_name(modifier_button(modifier), vm)))
        }
        (None, None, true) => Some(HOLD_WORDS.to_string()),
        (None, None, false) => None,
    };
    (
        words.map(|words| strings::bytes(&words)),
        Some(crate::icons::pad_texture(&vm.pad_kind, button)),
    )
}

/// The actions whose hold on a controller is a long one, by their settings
/// names (`game::pad::LONG_HOLD`): the list and the Layout tab's callouts
/// call it so (`LONG_WORD`).
pub const LONG_HOLD: [&str; 2] = ["quick_load", "switch_combat_mode"];
/// The actions that act only while the seat watches (spectating:
/// `game::pad::SPECTATING_ONLY`), by their settings names. They share the
/// D-pad's left and right with the interaction swaps, which act only while
/// it does not, and a callout there names the swaps alone.
pub const SPECTATING_ONLY: [&str; 2] = ["follow", "follow_previous"];

/// The context hold (`game::pad::SECURITY_HOLD`): the action whose own
/// button held does the other while the target offers it, by their
/// settings names. Use's button held picks a lock.
pub const SECURITY_HOLD: (&str, &str) = ("use", "security");
/// What the Layout tab's callout on Use's button names its context hold:
/// "Hold: Security (on a lock)".
pub const SECURITY_HOLD_WORDS: &str = "Security (on a lock)";
/// What Security's row in the Bindings list says beside its binding, where
/// `{button}` is Use's binding as the list names it: "(also hold X on a
/// lock)", or "(Hold X on a lock)" where Security has no button of its
/// own, then shorter.
pub fn security_hold_words(button: &str, bound: bool) -> Vec<Vec<u8>> {
    let forms = if bound {
        vec![
            format!("(also hold {button} on a lock)"),
            format!("(also hold {button})"),
        ]
    } else {
        vec![
            format!("(Hold {button} on a lock)"),
            format!("(Hold {button})"),
        ]
    };
    forms.iter().map(|words| strings::bytes(words)).collect()
}

/// What a long hold says in place of "hold": "Hold (long):", "With LB,
/// hold (long):".
pub const LONG_WORD: &str = "(long)";

/// Whether the hold of `action` (a settings name) is a long one
/// (`LONG_HOLD`).
pub fn long_hold(action: &str) -> bool {
    LONG_HOLD.contains(&action)
}

/// `words` that say a hold ("Hold:", "With LB, hold:") as a long hold's
/// ("Hold (long):", "With LB, hold (long):").
pub fn long_words(words: &str) -> String {
    words
        .replace("Hold:", &format!("Hold {LONG_WORD}:"))
        .replace(", hold:", &format!(", hold {LONG_WORD}:"))
}

/// `pad_shown` for `action`'s binding: a long hold's words say so
/// (`long_words`).
pub fn pad_shown_of(
    action: &str,
    binding: &str,
    vm: &ViewModel,
) -> (Option<Vec<u8>>, Option<String>) {
    let (words, badge) = pad_shown(binding, vm);
    if !long_hold(action) {
        return (words, badge);
    }
    let words = words.map(|words| strings::bytes(&long_words(&fmt_odyssey::code_page(&words))));
    (words, badge)
}

/// The button a chord's modifier names: `LB`, as the default modifier is
/// written in a chord, is the left bumper.
fn modifier_button(modifier: &str) -> &str {
    if modifier == "LB" {
        PAD_SHIFT
    } else {
        modifier
    }
}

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
    /// Whether the frame's last press only waits (`Screen::raw_more`).
    more: bool,
    /// The pad binding pressed and not yet let go (`LB+South`), with the
    /// button whose release binds it (`South`), and whether that button has
    /// been held for the hold time.
    pending: Option<Pending>,
    /// The lines the entry shows on a pad, with each one's pictures, as of
    /// this frame's view. The box is made wide enough for the longest
    /// (`fit_drawn`).
    lines: Vec<(Vec<u8>, Vec<String>, bool)>,
    /// The lines changed, so the layout is to be shaped again
    /// (`reshapes`).
    reshape: bool,
    /// The entry binds the action's "Guns" binding (`pad_gun.aim`):
    /// the device's rows as their "Guns" bindings (`gun_rows`), as the
    /// entry opened, among which it asks.
    gun_rows: Option<Vec<KeyRow>>,
    /// The box of the action's that the entry binds (`At`): its own
    /// binding unless the Bindings list's box or `+` opened it.
    at: At,
    /// Whether a box opened it (`at` named): unbinding clears that box
    /// alone.
    boxed: bool,
    /// Second set's chords in the bindings shown (`second_sets_in`): a face
    /// button pressed while one is down binds the second set's chord of it
    /// (`SecondSet+South`).
    sets: Vec<String>,
    /// The rows the entry binds among where the menu shows one set of
    /// controls (`control_sets::shows`), as it opened: an action the set
    /// leaves out is never asked about.
    shown_rows: Option<Vec<KeyRow>>,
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
    pad_rows(vm)
        .iter()
        .find(|row| row.action == PAD_MODIFIER)
        .map_or(PAD_SHIFT, bound_key)
}

/// A row's binding as the page shows it. The chord modifier's row names
/// the button it was while it is unbound (`none+LeftTrigger`), so that
/// Cancel can put it back as it was (`KeyMapping::back`); it is shown and
/// bound as unbound (empty).
pub(super) fn bound_key(row: &KeyRow) -> &str {
    if row.action == PAD_MODIFIER && row.key.starts_with(UNBOUND_MODIFIER_PREFIX) {
        ""
    } else {
        &row.key
    }
}

/// Every button `row`'s action is on, in order: its own binding
/// (`bound_key`), then its others (`KeyRow::more`). None while it is
/// unbound.
pub fn row_keys(row: &KeyRow) -> Vec<&str> {
    std::iter::once(bound_key(row))
        .filter(|key| !key.is_empty())
        .chain(row.more.iter().map(String::as_str))
        .collect()
}

/// `keys` as one setting's value, joined with commas
/// (`pad.jump = South,RightThumb`); empty for none.
pub fn keys_value(keys: &[&str]) -> String {
    keys.join(&GUN_SEPARATOR.to_string())
}

/// How many buttons `row`'s action may be on: `MAX_BUTTONS`, but one for
/// the chord modifier and a keyboard's binding.
pub fn row_cap(row: &KeyRow, device: Device) -> usize {
    if device == Device::Keys || row.action == PAD_MODIFIER || row.action.starts_with("modkey.") {
        1
    } else {
        MAX_BUTTONS
    }
}

/// `rows` with a row more for each other button an action has
/// (`KeyRow::more`), after its own, marked as one (`KeyRow::also`): the
/// Layout tab's drawing and picker read the rows by button, so an action
/// on three buttons stands on each. The lists leave those out.
pub fn spread<'a>(rows: impl IntoIterator<Item = &'a KeyRow>) -> Vec<KeyRow> {
    let mut spread = Vec::new();
    for row in rows {
        spread.push(row.clone());
        if row.also {
            continue;
        }
        spread.extend(row.more.iter().map(|key| KeyRow {
            key: key.clone(),
            more: Vec::new(),
            also: true,
            ..row.clone()
        }));
    }
    spread
}

impl KeyEntry {
    /// What sets `changes`: on the controller's, an edit that waits for
    /// Save (`pad_changes`); on the keyboard's, the settings.
    fn changes(&self, changes: Vec<(String, String)>, vm: &ViewModel) -> Vec<Intent> {
        match self.device {
            Device::Pad => pad_changes(vm, changes),
            Device::Keys => changes
                .into_iter()
                .map(|(key, value)| Intent::Setting(key, value))
                .collect(),
        }
    }

    /// For a binding's setting (`key.jump`, `pad.jump`, `modkey.<mod>.<input>`, `modpad.<mod>.<input>`),
    /// or its "Guns" one (`pad_gun.jump`).
    /// A setting may end with the box it binds (`At::word`: `pad.jump@1`,
    /// `pad.jump@+` for one more); without, the action's own binding.
    pub fn new(setting: &str, vm: &ViewModel) -> KeyEntry {
        let (setting, at) = At::read(setting);
        let mut entry = KeyEntry::unboxed(setting, vm);
        if let Some(at) = at {
            entry.at = at;
            entry.boxed = true;
            let keys: Vec<String> = (entry.rows(vm).iter())
                .find(|row| row.action == entry.action && !row.also)
                .map_or_else(Vec::new, |row| {
                    row_keys(row).into_iter().map(str::to_string).collect()
                });
            entry.current = match at {
                At::Box(at) => keys.get(at).cloned().unwrap_or(String::new()),
                At::Add => String::new(),
            };
        }
        entry
    }

    /// Whether the entry adds one more button to the action (its "+ Add"
    /// box, `At::Add`): it has no button to unbind, so the unbinding
    /// gestures do nothing there, and its points name none.
    fn adding(&self) -> bool {
        self.boxed && self.at == At::Add
    }

    /// Whether the entry's unbinding gestures unbind: not in the "+ Add"
    /// box (`adding`), and never the chord modifier, without which no
    /// chord works (as main has it).
    fn unbinds(&self) -> bool {
        !self.adding() && self.action != PAD_MODIFIER
    }

    /// The settings that unbind what the entry binds: its box alone where
    /// the Bindings list's box opened it (the action keeps its others, and
    /// with guns its other "Guns" ones), else the whole binding.
    fn unbound(&self, vm: &ViewModel) -> Vec<(String, String)> {
        if self.boxed {
            return self.asking(vm).settings("", &[]);
        }
        vec![layer_setting(
            self.device,
            self.gun_rows.is_some(),
            &self.action,
            "",
        )]
    }

    /// The rows the entry binds among: the device's, or their "Guns"
    /// bindings.
    fn rows<'a>(&'a self, vm: &'a ViewModel) -> &'a [KeyRow] {
        (self.gun_rows.as_deref())
            .or(self.shown_rows.as_deref())
            .unwrap_or(self.device.rows(vm))
    }

    /// `new` for the action's own binding.
    fn unboxed(setting: &str, vm: &ViewModel) -> KeyEntry {
        if let Some(action) = setting.strip_prefix(PAD_GUN_PREFIX) {
            let mut entry = KeyEntry::unboxed(&format!("{}.{action}", Device::Pad.prefix()), vm);
            let mut rows = gun_rows(Device::Pad.rows(vm));
            rows.retain(|row| super::control_sets::shows(vm, row));
            if let Some(row) = rows.iter().find(|row| row.action == action) {
                entry.current = bound_key(row).to_string();
            }
            let [_, guns] = super::control_sets::weapon_words(vm);
            entry.label = format!("{}, with {}", entry.label, guns.to_lowercase());
            entry.gun_rows = Some(rows);
            return entry;
        }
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
            more: false,
            pending: None,
            lines: Vec::new(),
            reshape: false,
            gun_rows: None,
            at: At::Box(0),
            boxed: false,
            sets: (second_sets_in(pad_rows(vm)).into_iter())
                .map(str::to_string)
                .collect(),
            shown_rows: (!vm.pad_sets.is_empty()).then(|| {
                let shows = match device {
                    Device::Pad => super::control_sets::shows,
                    Device::Keys => super::control_sets::shows_key,
                };
                (device.rows(vm).iter())
                    .filter(|row| shows(vm, row))
                    .cloned()
                    .collect()
            }),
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
        // Second set takes no face button, its slots' (`PRESS_PAD_SET`).
        if self.action == SECOND_SET && SET_BUTTONS.contains(&pressed) {
            // Nor does the chord modifier let go after it bind it alone.
            self.pad_waits = false;
            return None;
        }
        // Second set's chord down (its button waiting, its modifier held
        // before or after it): a face button is the second set's.
        if self.action != SECOND_SET
            && SET_BUTTONS.contains(&pressed)
            && let Some(pending) = self.pending.as_ref()
            && self.sets.iter().any(|set| {
                pending.chord == *set
                    || (self.modifier_held
                        && set
                            .strip_suffix(pending.button.as_str())
                            .is_some_and(|with| with.ends_with('+')))
            })
        {
            self.pad_waits = false;
            self.pending = Some(Pending {
                chord: format!("{SECOND_SET_NAME}+{pressed}"),
                button: pressed.to_string(),
                long: false,
            });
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

    /// The entry's action as an `Asking` among the device's rows in use.
    fn asking<'a>(&'a self, vm: &'a ViewModel) -> Asking<'a> {
        Asking {
            device: self.device,
            action: &self.action,
            current: &self.current,
            rows: self.rows(vm),
            gun: self.gun_rows.is_some(),
            at: self.at,
        }
    }

    /// What the entry says when `binding` is `others`'. When every one of
    /// them can take the old key, the next press swaps them. When some
    /// cannot (`refused_at_current`), it says which actions move to the old
    /// key and which are left without a key.
    /// A binding as the entry's words name it: a pad's by its picture
    /// (`pad_token`), a key by its name.
    fn named(&self, binding: &str, vm: &ViewModel) -> String {
        match self.device {
            // An action only on a long hold (`LONG_HOLD`, Quick load) says
            // so, as its row does: "(long hold)".
            Device::Pad if long_hold(&self.action) => match binding.strip_suffix(HOLD_SUFFIX) {
                Some(clicked) => format!("{{{clicked}}} {LONG_HELD_WORD}"),
                None => pad_token(binding),
            },
            Device::Pad => pad_token(binding),
            Device::Keys => self.device.shown(binding, vm),
        }
    }

    /// The action as the question's words name it: its row's name, as a
    /// gun's in the "Guns" view ("Pistol grip"), without the
    /// heading's ", with guns".
    fn named_as<'a>(&'a self, vm: &'a ViewModel) -> &'a str {
        (self.rows(vm).iter())
            .find(|row| row.action == self.action && !row.also)
            .map_or(self.label.as_str(), |row| row.label.as_str())
    }

    /// The heading of the key entry for one more button (`At::Add`): "Jump:
    /// Add a button", or with guns "Jump, with guns: Add a gun button".
    fn add_heading(&self, vm: &ViewModel) -> String {
        let add = if self.gun_rows.is_some() {
            super::bind_more::add_gun_button(vm)
        } else {
            super::bind_more::ADD_BUTTON.to_string()
        };
        format!("{}: {add}", self.label)
    }

    fn clash_message(&self, binding: &str, others: &[KeyRow], vm: &ViewModel) -> String {
        let shown = self.named(binding, vm);
        self.asking(vm).clash_words(
            &self.label,
            (&shown, &self.named(&self.current, vm)),
            others,
            &format!("Press {shown} again"),
        )
    }
}

/// An action whose binding is asked for, among the rows it is bound in:
/// the key entry's action among the bindings in use, or an action chosen
/// for a button on the controller's Layout tab among the bindings of the
/// preset shown (`pad_presets`). Both ask through it, so that a binding
/// another action has is handled alike wherever it is asked for.
pub struct Asking<'a> {
    pub device: Device,
    /// The action, by its name in the rows.
    pub action: &'a str,
    /// The binding the action has now where the one asked for goes (its
    /// box's, `at`), empty for none.
    pub current: &'a str,
    pub rows: &'a [KeyRow],
    /// The rows are the "Guns" bindings (`gun_rows`): the settings
    /// made are those (`layer_setting`).
    pub gun: bool,
    /// Which of the action's buttons the binding asked for goes on.
    pub at: At,
}

/// Which of an action's buttons a binding asked for goes on: the one in
/// its box (`Box(0)` is its own binding, and the only one on Mouse and
/// Keyboard), or one more (`Add`, the Bindings list's `+`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    Box(usize),
    Add,
}

impl At {
    /// As the key entry's setting names it after its action (`@1`, `@+`):
    /// `KeyEntry::new`.
    pub fn word(self) -> String {
        match self {
            At::Box(at) => format!("{AT_MARK}{at}"),
            At::Add => format!("{AT_MARK}{ADD_MARK}"),
        }
    }

    /// The box a setting's end names, and the setting without it:
    /// `pad.jump@1` is the second button of `pad.jump`.
    pub fn read(setting: &str) -> (&str, Option<At>) {
        match setting.rsplit_once(AT_MARK) {
            Some((setting, ADD_MARK)) => (setting, Some(At::Add)),
            Some((setting, at)) => match at.parse() {
                Ok(at) => (setting, Some(At::Box(at))),
                Err(_) => (setting, None),
            },
            None => (setting, None),
        }
    }
}

/// What ends a key entry's setting to name the box it binds (`At::word`).
const AT_MARK: char = '@';
const ADD_MARK: &str = "+";

/// How a button another action is on is taken (the question,
/// `bind_more::ask`): swapped, so the other takes the box's old button, or
/// replaced (Replace, in the Bindings list and the Layout tab's picker
/// alike): the action has it in its box's place (or beside its others,
/// adding one: `At::Add`) and the other has it no more, taking nothing in
/// its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    Swap,
    Replace,
}

impl Asking<'_> {
    /// The action's own row (not one `spread` or `gun_rows` adds).
    fn mine(&self) -> Option<&KeyRow> {
        (self.rows.iter()).find(|row| row.action == self.action && !row.also)
    }

    /// The buttons the action is on now (`row_keys`).
    pub fn keys(&self) -> Vec<String> {
        self.mine().map_or_else(Vec::new, |row| {
            row_keys(row).into_iter().map(str::to_string).collect()
        })
    }

    /// How many buttons the action may be on (`row_cap`).
    pub fn cap(&self) -> usize {
        self.mine().map_or(1, |row| row_cap(row, self.device))
    }

    /// The actions other than this one on `binding` that it may not share
    /// with. Several actions may share one binding (Block, the alternate
    /// attack and Aim share the right mouse button), so a swap moves them
    /// all. An action is on a binding where any of its buttons is it
    /// (`row_keys`).
    ///
    /// Guns (`gun`) the rows are as they act with a gun (`gun_rows`),
    /// so the others are those on the button with a gun, asked about as
    /// with any weapon.
    pub fn others(&self, binding: &str) -> Vec<KeyRow> {
        if self.device == Device::Pad && self.action == PAD_MODIFIER {
            return Vec::new();
        }
        let mine = self.mine();
        self.rows
            .iter()
            .filter(|row| {
                !row.action.is_empty()
                    && !row.also
                    && row_keys(row).contains(&binding)
                    && row.action != self.action
                    && !(self.device == Device::Pad && row.action == PAD_MODIFIER)
                    && !row
                        .shares
                        .iter()
                        .any(|shared| shared.as_str() == self.action)
                    && !mine.is_some_and(|mine| mine.shares.contains(&row.action))
                    && !apart(self.action, &row.action)
                    && !(self.gun && !gun_takes(self.action, &row.action))
            })
            .cloned()
            .collect()
    }

    /// Whether an action that stays on the binding this one leaves
    /// (`current`) may not share it with `moved`. Such a moved action is
    /// left unbound instead. For example, Aim bound onto E would move Use to
    /// the right mouse button, where Block and the alternate attack stay. So is
    /// Second set moved onto a face button, which its slots are on.
    pub fn refused_at_current(&self, moved: &KeyRow) -> bool {
        let button = (self.current.strip_suffix(HOLD_SUFFIX)).unwrap_or(self.current);
        let button = button.rsplit('+').next().unwrap_or(button);
        if moved.action == SECOND_SET && SET_BUTTONS.contains(&button) {
            return true;
        }
        !self.current.is_empty()
            && self.rows.iter().any(|row| {
                !row.action.is_empty()
                    && !row.also
                    && row_keys(row).contains(&self.current)
                    && row.action != self.action
                    && !(self.device == Device::Pad && row.action == PAD_MODIFIER)
                    && row.action != moved.action
                    && !row.shares.contains(&moved.action)
                    && !moved.shares.contains(&row.action)
                    && !apart(&row.action, &moved.action)
            })
    }

    /// Whether Replace from `+` (`At::Add`) may take `binding` from `others`, and the
    /// reason it may not (`Refused`): it is one's only button, or the
    /// action is on as many buttons as it may be already. Both: the first.
    pub fn add_refused(&self, binding: &str, others: &[KeyRow]) -> Option<Refused> {
        let last = others.iter().find(|other| row_keys(other) == [binding]);
        if let Some(last) = last {
            return Some(Refused::Last(last.label.clone()));
        }
        (self.keys().len() >= self.cap()).then_some(Refused::Full)
    }

    /// Whether a swap (`Taken::Swap`) would leave one of `others` with no
    /// button: `binding` is its only one and the action gives nothing back
    /// for it, as one more (`At::Add`), an empty box, or a button that
    /// other may not share where it would go (`refused_at_current`).
    /// Unbinding an action always needs the hold, so Swap is not offered
    /// then (`bind_more::ask`).
    pub fn swap_unbinds(&self, binding: &str, others: &[KeyRow]) -> bool {
        let old = match self.at {
            At::Box(at) => self.keys().get(at).cloned(),
            At::Add => None,
        };
        others.iter().any(|other| {
            row_keys(other) == [binding] && (old.is_none() || self.refused_at_current(other))
        })
    }

    /// The settings that bind the action to `binding` as a swap
    /// (`settings_as`).
    pub fn settings(&self, binding: &str, others: &[KeyRow]) -> Vec<(String, String)> {
        self.settings_as(binding, others, Taken::Swap)
    }

    /// The settings that bind the action to `binding` once it is agreed,
    /// in order: each of `others` given the binding this action's box
    /// leaves in its place (`Taken::Swap`), or left without it where it may
    /// not go there (`refused_at_current`), where the action takes one
    /// more (`At::Add`) or the binding replaces (`Taken::Replace`); and then
    /// the action itself, the binding in its box (`at`) or added after its
    /// others. An action keeps each button once, and at most its cap
    /// (`row_cap`).
    ///
    /// Guns (`gun`) each other action with a "Guns" binding on
    /// that button loses it there alone, and the action gains it, beside its own binding and
    /// any others it has with a gun: a button's "Guns" binding adds
    /// a button, or in its box (`at`) takes the place of the one there.
    /// None (`binding` empty) clears the action's, or the box's alone.
    pub fn settings_as(
        &self,
        binding: &str,
        others: &[KeyRow],
        taken: Taken,
    ) -> Vec<(String, String)> {
        if self.gun {
            return match taken {
                Taken::Replace => self.gun_settings(binding),
                Taken::Swap => self.gun_swap(binding, others),
            };
        }
        let mut list = self.keys();
        let old = match self.at {
            At::Box(at) => list.get(at).cloned(),
            At::Add => None,
        };
        let adds = self.at == At::Add;
        if binding.is_empty() {
            if let At::Box(at) = self.at
                && at < list.len()
            {
                list.remove(at);
            } else {
                list.clear();
            }
        } else if adds || old.is_none() {
            if !list.iter().any(|key| key == binding) {
                list.push(binding.to_string());
            }
        } else if let At::Box(at) = self.at {
            list[at] = binding.to_string();
        }
        let mut kept: Vec<String> = Vec::new();
        for key in list {
            if !kept.contains(&key) && kept.len() < self.cap() {
                kept.push(key);
            }
        }
        let mut settings: Vec<(String, String)> = others
            .iter()
            .map(|other| {
                let given = old.as_deref().filter(|_| {
                    !adds && taken != Taken::Replace && !self.refused_at_current(other)
                });
                let mut theirs: Vec<&str> = Vec::new();
                for key in row_keys(other) {
                    let key = if key == binding {
                        given.unwrap_or("")
                    } else {
                        key
                    };
                    if !key.is_empty() && !theirs.contains(&key) {
                        theirs.push(key);
                    }
                }
                layer_setting(self.device, false, &other.action, &keys_value(&theirs))
            })
            .collect();
        let mine: Vec<&str> = kept.iter().map(String::as_str).collect();
        settings.push(layer_setting(
            self.device,
            false,
            self.action,
            &keys_value(&mine),
        ));
        settings
    }

    /// `settings_as` with guns as a swap: as `gun_settings`, and each of
    /// `others` given the box's old button with a gun in the button's
    /// place, where the action takes none (one more, `At::Add`, or an
    /// empty box) or the other may not share it (`refused_at_current`)
    /// it is only left without the button.
    fn gun_swap(&self, binding: &str, others: &[KeyRow]) -> Vec<(String, String)> {
        let mut settings = self.gun_settings(binding);
        let old = match self.at {
            At::Box(at) => self.keys().get(at).cloned(),
            At::Add => None,
        };
        for other in others {
            let own = gun_own(other);
            let given =
                (old.as_deref()).filter(|old| *old != own && !self.refused_at_current(other));
            let mut list: Vec<&str> = (other.gun.as_deref().map_or_else(Vec::new, gun_list))
                .into_iter()
                .filter(|chord| *chord != binding)
                .collect();
            if let Some(given) = given
                && !list.contains(&given)
            {
                list.push(given);
            }
            let (key, value) = layer_setting(self.device, true, &other.action, &keys_value(&list));
            match settings.iter_mut().find(|(made, _)| *made == key) {
                Some(made) => made.1 = value,
                None => settings.insert(0, (key, value)),
            }
        }
        settings
    }

    /// What `settings` leave each of `others` and then the action on, as
    /// the question's result lines read them (`bind_more::Said`): the
    /// settings themselves without guns, and with guns each one's buttons
    /// as it acts with a gun after (`PadMap::gunned`): its own ones still
    /// in effect and its "Guns" ones, less any another's "Guns"
    /// binding now takes.
    pub fn shown_as(
        &self,
        others: &[KeyRow],
        settings: &[(String, String)],
    ) -> Vec<(String, String)> {
        if !self.gun {
            return settings.to_vec();
        }
        let prefix = PAD_GUN_PREFIX;
        let over = |row: &KeyRow| -> Vec<String> {
            let made = format!("{prefix}{}", row.action);
            match settings.iter().find(|(key, _)| *key == made) {
                Some((_, value)) if value == GUN_SAME => Vec::new(),
                Some((_, value)) => gun_list(value).into_iter().map(str::to_string).collect(),
                None => (row.gun.as_deref().map_or_else(Vec::new, gun_list))
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
            }
        };
        let rows: Vec<&KeyRow> = (self.rows.iter())
            .filter(|row| gunned(row) && !row.also)
            .collect();
        let after = |row: &KeyRow| -> String {
            let before = gun_list(row.gun.as_deref().unwrap_or(""));
            let taken = |chord: &str| {
                rows.iter().any(|other| {
                    other.action != row.action
                        && gun_takes(&other.action, &row.action)
                        && over(other).iter().any(|c| c == chord)
                })
            };
            let own = gun_own(row);
            let mut keys: Vec<String> = (row_keys(row).into_iter())
                .filter(|key| !before.contains(key))
                .chain((!own.is_empty() && !row_keys(row).contains(&own)).then_some(own))
                .filter(|key| !taken(key))
                .map(str::to_string)
                .collect();
            for chord in over(row) {
                if !keys.contains(&chord) {
                    keys.push(chord);
                }
            }
            keys.join(&GUN_SEPARATOR.to_string())
        };
        let mine = self.mine();
        (others.iter())
            .map(|other| (other.action.clone(), after(other)))
            .chain(mine.map(|row| (row.action.clone(), after(row))))
            .collect()
    }

    /// `settings_as` with guns: the action's "Guns" bindings with
    /// `binding` added (or in its box's place, where that is one of them),
    /// each other's there without it; `binding` empty clears them, or the
    /// box's alone.
    fn gun_settings(&self, binding: &str) -> Vec<(String, String)> {
        let prefix = PAD_GUN_PREFIX;
        let value = |list: Vec<&str>| {
            if list.is_empty() {
                GUN_SAME.to_string()
            } else {
                list.join(&GUN_SEPARATOR.to_string())
            }
        };
        let mut settings: Vec<(String, String)> = (self.rows.iter())
            .filter(|other| {
                gunned(other)
                    && !other.also
                    && other.action != self.action
                    && !binding.is_empty()
                    && gun_takes(self.action, &other.action)
                    && (other.gun.as_deref()).is_some_and(|gun| gun_list(gun).contains(&binding))
            })
            .map(|other| {
                let kept = (other.gun.as_deref().map_or_else(Vec::new, gun_list))
                    .into_iter()
                    .filter(|chord| *chord != binding)
                    .collect();
                (format!("{prefix}{}", other.action), value(kept))
            })
            .collect();
        let mine = self.mine();
        // Its own binding with any weapon (`gun_rows` keeps it in
        // `gun_key`).
        let own = mine.map_or("", |row| row.gun_key.as_deref().unwrap_or(&row.key));
        let mut list = mine
            .and_then(|row| row.gun.as_deref())
            .map_or_else(Vec::new, gun_list);
        // The box's button, where it is one of its "Guns" ones.
        let boxed = match self.at {
            At::Box(_) if !self.current.is_empty() => {
                list.iter().position(|chord| *chord == self.current)
            }
            _ => None,
        };
        if binding.is_empty() {
            match boxed {
                Some(at) => {
                    list.remove(at);
                }
                None => list.clear(),
            }
        } else if let Some(at) = boxed {
            list[at] = binding;
        } else if binding != own && !list.contains(&binding) {
            list.push(binding);
        }
        let mut kept: Vec<&str> = Vec::new();
        for chord in list {
            if chord != own && !kept.contains(&chord) {
                kept.push(chord);
            }
        }
        settings.push((format!("{prefix}{}", self.action), value(kept)));
        settings
    }
}

/// Why Replace is greyed (`Asking::add_refused`): the button is
/// the only one of the action named, or the action is on as many buttons
/// as it may be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Last(String),
    Full,
}

impl Asking<'_> {
    /// What is said when the binding shown as `shown.0` is `others'`, for
    /// the action shown as `label`, whose binding now is shown as
    /// `shown.1`. `again` is how the player agrees ("Press X again"). When
    /// every one of `others` can take the old binding, agreeing swaps
    /// them. When some cannot (`refused_at_current`), or the action has no
    /// binding now, it says which actions move to the old binding and which
    /// are left without one.
    pub fn clash_words(
        &self,
        label: &str,
        shown: (&str, &str),
        others: &[KeyRow],
        again: &str,
    ) -> String {
        let (shown, old) = shown;
        // A free binding asked for after another was.
        if others.is_empty() {
            return format!("{shown} is free. {again} to bind {label} to it.");
        }
        // An action with no binding now leaves none for `others` to take, so
        // they are left without one (`settings`), not swapped.
        let (left, moved): (Vec<&KeyRow>, Vec<&KeyRow>) = others
            .iter()
            .partition(|other| self.current.is_empty() || self.refused_at_current(other));
        let all: Vec<&KeyRow> = others.iter().collect();
        let verb = if all.len() == 1 { "is" } else { "are" };
        let named = format!("{} {verb} already on {shown}.", names(&all));
        if left.is_empty() {
            return format!("{named} {again} to swap.");
        }
        let mut message = format!("{named} {again} to bind {label} to it.");
        if !moved.is_empty() {
            message += &format!(" {} will move to {old}.", names(&moved));
        }
        // A controller has buttons, not keys.
        let input = match self.device {
            Device::Keys => "key",
            Device::Pad => "button",
        };
        message + &format!(" {} will be left without a {input}.", names(&left))
    }
}

/// Whether what is asked for as `asked` binds now. A binding other
/// actions have (`others`) is asked for twice. Once something is being
/// asked about (`clash`), anything else is asked for twice too, even
/// where it is free, so a wrong first choice is never agreed to by a
/// different one. None while it is to be asked for again, and `clash`
/// then holds it.
pub(super) fn agreed(
    clash: &mut Option<(String, Vec<KeyRow>)>,
    asked: &str,
    others: Vec<KeyRow>,
) -> Option<Vec<KeyRow>> {
    let before = clash.as_ref().map(|(before, _)| before.as_str());
    if before != Some(asked) && (!others.is_empty() || before.is_some()) {
        *clash = Some((asked.to_string(), others));
        return None;
    }
    Some(others)
}

/// The actions of `rows` by name, as the clash message lists them: "Use",
/// or "Block, Alt attack and Aim".
fn names(rows: &[&KeyRow]) -> String {
    let names: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
    listed(&names)
}

/// The face buttons, as `name` names them: "A, B, X or Y".
fn faces_named(name: &dyn Fn(&str) -> String) -> String {
    let named: Vec<String> = SET_BUTTONS.iter().map(|face| name(face)).collect();
    match named.split_last() {
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// `names` joined as a sentence lists them: "a", "a and b", "a, b and c".
pub(super) fn listed(names: &[&str]) -> String {
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

impl Screen for KeyEntry {
    fn still(&self) -> bool {
        true
    }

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
                } else if pad && self.action == SECOND_SET {
                    &PRESS_PAD_SET
                } else if pad && long_hold(&self.action) {
                    &PRESS_PAD_LONG
                } else if pad {
                    &PRESS_PAD
                } else {
                    &PRESS_KEY
                };
                // On a pad, the buttons are named by their pictures
                // (`pad_token`), and the message is a sentence a line.
                let name = |binding: &str| self.named(binding, vm);
                let how: Vec<String> = (points.iter())
                    // The "+ Add" box and the chord modifier unbind nothing (`unbinds`).
                    .filter(|point| self.unbinds() || !point.contains("{ls}"))
                    .filter_map(|point| {
                        let unbound = pad && self.modifier.is_empty();
                        let point = if !(unbound && point.contains("{shift}")) {
                            point
                        } else if self.action == PAD_MODIFIER {
                            return None;
                        } else {
                            MODIFIER_UNBOUND_POINT
                        };
                        let point = point
                            .replace("{shift}", &name(&self.modifier))
                            .replace("{menu}", &name(PAD_CANCEL))
                            .replace("{ls}", &name(UNBIND_STICKS[0]))
                            .replace("{rs}", &name(UNBIND_STICKS[1]))
                            .replace("{faces}", &faces_named(&name));
                        Some(format!("{BULLET}{point}"))
                    })
                    .collect();
                let waiting = self.pending.as_ref().filter(|_| pad);
                let now = match (&self.clash, waiting) {
                    _ if pad && self.unbinding && self.unbinds() => format!(
                        "Keep holding {} and {} clicks to unbind.",
                        name(UNBIND_STICKS[0]),
                        name(UNBIND_STICKS[1])
                    ),
                    (_, Some(pending)) if pending.long => {
                        format!("Release to bind {}.", name(&pending.binding()))
                    }
                    (_, Some(pending)) => format!(
                        "Release now to bind {}. Keep holding to bind {}.",
                        name(&pending.chord),
                        name(&format!("{}{HOLD_SUFFIX}", pending.chord))
                    ),
                    (Some((binding, others)), None) => self.clash_message(binding, others, vm),
                    (None, None) if pad && self.pad_waits => {
                        let shown = name(&self.modifier);
                        format!(
                            "You are holding {shown}. Press another button for a chord. Release to bind {shown} alone."
                        )
                    }
                    (None, None) => format!("{} {}", strings::NOW_ON, name(&self.current)),
                };
                let adding = self.boxed && self.at == At::Add;
                let now = if adding && now.starts_with(strings::NOW_ON) {
                    String::new()
                } else {
                    now
                };
                // What Default has it on, where that is something else, while
                // nothing is pressed yet.
                let gun = self.gun_rows.is_some();
                let default = (now.starts_with(strings::NOW_ON))
                    .then(|| {
                        let own = (self.rows(vm).iter())
                            .find(|row| row.action == self.action && !row.also)?;
                        let keys = keys_value(&row_keys(own));
                        let default = default_otherwise(vm, (pad, gun), &self.action, &keys)?;
                        let named: Vec<String> = default
                            .split(GUN_SEPARATOR)
                            .map(|key| {
                                if key == UNBOUND_KEY {
                                    key.to_string()
                                } else {
                                    name(key)
                                }
                            })
                            .collect();
                        Some(format!("{DEFAULT_ON} {}", named.join(", ")))
                    })
                    .flatten();
                let mut rows = vec![if adding {
                    self.add_heading(vm)
                } else {
                    self.label.clone()
                }];
                rows.extend(how);
                if pad {
                    rows.push(String::new());
                    rows.extend(sentences(&now));
                    rows.extend(default);
                    button_paragraphs(&rows, vm)
                } else {
                    rows.push(String::new());
                    rows.push(now);
                    rows.extend(default);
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

    /// Notes the lines a pad's entry shows. A line with pictures is drawn
    /// on one line and does not wrap, so the box is shaped again for lines
    /// that changed.
    fn window(&mut self, _: (f32, f32), vm: &ViewModel) {
        if self.device != Device::Pad {
            return;
        }
        let message = Control {
            tag: "LB_MESSAGE".into(),
            ..Control::default()
        };
        let lines: Vec<(Vec<u8>, Vec<String>, bool)> =
            (self.state(&message, vm).list).map_or_else(Vec::new, |list| {
                (list.rows.into_iter())
                    .map(|row| (row.text, row.buttons, row.left))
                    .collect()
            });
        if lines != self.lines {
            self.lines = lines;
            self.reshape = true;
        }
    }

    fn reshapes(&mut self) -> bool {
        std::mem::take(&mut self.reshape)
    }

    /// A pad's entry reads every button, so the hint bar names none. Its
    /// own lines say which button cancels.
    fn takes_every_button(&self) -> bool {
        self.device == Device::Pad
    }

    /// The box made wide enough for its longest line with its pictures. A
    /// small window draws its words larger, and the longest point then
    /// passes the width `shape` gives.
    fn fit_drawn(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        let Some(proto) = gui
            .find("LB_MESSAGE")
            .and_then(|list| list.proto.as_deref())
        else {
            return;
        };
        // A line without pictures wraps, and the box grows no wider for
        // it. A line set to the left has less room.
        let over = (self.lines.iter())
            .filter(|(_, buttons, _)| !buttons.is_empty())
            .filter_map(|(text, buttons, left)| {
                let wide = crate::paint::row_wide(textures, source, proto, text, buttons)?;
                Some(wide - crate::paint::row_room(textures, proto, *left))
            })
            .fold(0.0, f32::max);
        // An even number of pixels, so the box keeps its middle. At most
        // twice as wide as it was shaped, for a mod's longest name.
        let more = ((over / 2.0).ceil() as i32 * 2).min(gui.extent.width);
        if more > 0 {
            widen(gui, more);
        }
        // As tall as its lines too. A question about a button that another
        // action is left without takes three lines, and the list would
        // scroll for the last of them.
        let Some(list) = gui.find("LB_MESSAGE") else {
            return;
        };
        let Some(proto) = list.proto.as_deref() else {
            return;
        };
        let down = (proto.extent.top - list.extent.top).max(0);
        let between = list.padding * (self.lines.len() as i32 - 1).max(0);
        let rows: i32 = (self.lines.iter())
            .map(|(text, _, _)| crate::paint::row_height(textures, source, proto, true, text))
            .sum();
        let short = 2 * down + rows + between - list.extent.height;
        if short > 0 {
            super::message::taller(gui, short);
        }
    }

    /// Room for its title, the instructions a line each, and what it binds now,
    /// each line centred as the message box has them.
    fn shape(&self, gui: &mut fmt_odyssey::gui::Gui) {
        super::message::taller(gui, ENTRY_GROW);
        // Wider by `ENTRY_WIDEN`, so that each point fits on one line.
        widen(gui, ENTRY_WIDEN);
    }

    fn raw_more(&self) -> bool {
        self.more
    }

    /// Every key or button pressed is the entry's (none presses the page's
    /// own buttons); one of the other device is let be. A modifier key
    /// pressed, or any key let go, is noted and passed on.
    fn raw(&mut self, key: &str, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let pad = key.strip_prefix(PAD_RAW);
        self.more = false;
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
                // The chord modifier may be one of them, and its release below
                // is no more than a stick's.
                self.modifier_held = false;
                self.pad_waits = false;
                if stick(HELD_RAW).is_some() && self.unbinds() {
                    // Closed first: the changes may open a question.
                    out.push(Intent::Close);
                    out.extend(self.changes(self.unbound(vm), vm));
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
        // player does not want, such as Lock-On. Never the chord modifier.
        if matches!(key, "Backspace" | "Delete") {
            if self.unbinds() {
                out.push(Intent::Close);
                out.extend(self.changes(self.unbound(vm), vm));
            }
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
                    None => {
                        self.more = pad.is_some();
                        return self.more;
                    }
                }
            }
            _ => return true,
        };
        if binding == self.current {
            out.push(Intent::Close);
            return true;
        }
        // On a controller, a button another action is on (with a gun, in
        // the "Guns" view) asks whether to
        // swap or to add it here too (`bind_more::ask`); one free binds at
        // once. One the action is on already in another box changes
        // nothing.
        if self.device == Device::Pad {
            let asking = self.asking(vm);
            if asking.keys().iter().any(|key| key == binding) {
                out.push(Intent::Close);
                return true;
            }
            let others = asking.others(binding);
            out.push(Intent::Close);
            if others.is_empty() {
                out.extend(self.changes(asking.settings(binding, &[]), vm));
            } else {
                let ask =
                    super::bind_more::ask_word(&asking, self.named_as(vm), binding, &others, vm);
                out.push(Intent::OpenFor(super::bind_more::ASK, ask));
            }
            return true;
        }
        // On the keyboard, a binding other actions have is asked for twice
        // (`agreed`).
        let others = self.asking(vm).others(binding);
        let Some(others) = agreed(&mut self.clash, binding, others) else {
            return true;
        };
        let changes = self.asking(vm).settings(binding, &others);
        out.extend(self.changes(changes, vm));
        out.push(Intent::Close);
        true
    }
}

/// The key entry's box `by` wider about its middle (`message::wider`).
fn widen(gui: &mut fmt_odyssey::gui::Gui, by: i32) {
    if let Some(list) = (gui.controls.iter()).position(|control| control.tag == "LB_MESSAGE") {
        super::message::wider(gui, list, by);
    }
}

/// Words as a row shows them, with each `{Button}` (`{RightTrigger}`, or a
/// chord, `{LB+South}`) a `paint::BUTTON_MARK` where that button's picture
/// goes, and the pictures in order: the key entry's words on a pad.
pub fn button_words(label: &str, vm: &ViewModel) -> (Vec<u8>, Vec<String>) {
    let mut words = Vec::new();
    let mut buttons = Vec::new();
    let mut rest = label;
    while let Some((before, after)) = rest.split_once('{') {
        let Some((button, after)) = after.split_once('}') else {
            break;
        };
        words.extend(strings::bytes(before));
        let expanded = set_expanded(button, vm);
        if expanded.starts_with(UNBOUND_MODIFIER_PREFIX) {
            // On an unbound chord modifier, in words: there is no picture.
            words.extend(strings::bytes(&chord_name(button, vm)));
        } else {
            words.push(crate::paint::BUTTON_MARK);
            buttons.push(crate::icons::pad_texture(&vm.pad_kind, &expanded));
        }
        rest = after;
    }
    words.extend(strings::bytes(rest));
    (words, buttons)
}

/// A pad binding as the key entry's words name it, for `button_words`: its
/// picture (`{LB+South}`), with "(hold)" after it when it is held, or a
/// dash when it is unbound.
pub(super) fn pad_token(binding: &str) -> String {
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
pub(super) fn sentences(message: &str) -> Vec<String> {
    message
        .split_inclusive(". ")
        .map(|sentence| sentence.trim().to_string())
        .filter(|sentence| !sentence.is_empty())
        .collect()
}

/// The words of the key entry's message box on a pad, a line a row, with
/// the pictures of the buttons they name (`button_words`).
pub(super) fn button_paragraphs(lines: &[String], vm: &ViewModel) -> ControlState {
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

/// The Bindings tab's button that restores the preset the bindings came
/// from (`pad_presets::Undo`), after Default; on Mouse and Keyboard,
/// Discard changes.
const DISCARD_BUTTON: &str = "BTN_Discard";
/// The Bindings tab's Save as new, after Save with a custom preset's edits
/// (`pad_presets::save_new`).
const SAVE_NEW_BUTTON: &str = "BTN_SaveNew";
/// The Bindings tab's Rename, as the Layout tab has it on a saved preset's
/// page.
const RENAME_BUTTON: &str = "BTN_Rename";
/// The button that shares the saved preset, likewise.
const SHARE_BUTTON: &str = "BTN_Share";

/// Mouse and Keyboard's Default.
const KBM_DEFAULT: &str = "Default";

/// A button of Mouse and Keyboard's row: its words, on one line, with
/// shorter ones where they do not fit, greyed and not pressed where it
/// has nothing to do (`greyed`), as the controller's greyed buttons are.
fn foot_button(words: &str, shorter: &[&str], greyed: bool) -> ControlState {
    ControlState {
        text: Some(strings::bytes(words)),
        shorter: shorter.iter().map(|words| strings::bytes(words)).collect(),
        disabled: greyed,
        look: crate::paint::Look {
            greyed,
            one_line: true,
            ..crate::paint::Look::default()
        },
        ..ControlState::default()
    }
}

/// Mouse and Keyboard's row after Back, in order, each with its weight
/// (`pad_presets::place_foot`): Default and Discard changes.
fn kbm_foot() -> [(&'static str, i32); 2] {
    use super::pad_presets::PLAIN_WEIGHT;
    [
        ("BTN_Default", PLAIN_WEIGHT),
        (DISCARD_BUTTON, PLAIN_WEIGHT),
    ]
}

/// The Bindings tab's button that is the Layout tab's button `role`
/// (`foot_role`).
fn foot_tag(role: &str) -> Option<&'static str> {
    [
        "BTN_Accept",
        SAVE_NEW_BUTTON,
        "BTN_Default",
        DISCARD_BUTTON,
        RENAME_BUTTON,
        SHARE_BUTTON,
    ]
    .into_iter()
    .find(|tag| foot_role(tag) == Some(role))
}

/// The Layout tab's button (`pad_presets::Foot`) that a button of the
/// Bindings tab's row is.
fn foot_role(tag: &str) -> Option<&'static str> {
    use super::pad_presets::{
        FOOT_APPLY, FOOT_DEFAULT, FOOT_RENAME, FOOT_SAVE_NEW, FOOT_SHARE, FOOT_UNDO,
    };
    match tag {
        "BTN_Accept" => Some(FOOT_APPLY),
        SAVE_NEW_BUTTON => Some(FOOT_SAVE_NEW),
        "BTN_Default" => Some(FOOT_DEFAULT),
        DISCARD_BUTTON => Some(FOOT_UNDO),
        RENAME_BUTTON => Some(FOOT_RENAME),
        SHARE_BUTTON => Some(FOOT_SHARE),
        _ => None,
    }
}

/// What Default sets, once the player agrees (`pad_presets::confirm`):
/// the Default preset, applied as a whole. Every binding of the game's own
/// actions goes back to Default's: each action's every button, the
/// "Guns" bindings and the chord modifier. A mod's binding is left as it
/// is.
pub fn defaults() -> Vec<Intent> {
    vec![Intent::Setting(PAD_PRESET.into(), PAD_PRESETS[0].0.into())]
}

impl KeyMapping {
    /// The controller's row of buttons, as the Layout tab's for its page
    /// (`pad_presets::Foot`): after Back, Save, Save as new, Default,
    /// Discard changes (or Delete preset, or Restore), Rename and Share, each
    /// that shows, made from Default, at the same widths and placed alike
    /// (`pad_presets::place_foot`) in the list's frame, which is where the
    /// Layout tab's panel is.
    fn add_discard(&self, gui: &mut fmt_odyssey::gui::Gui) {
        let extent = |tag: &str| gui.find(tag).map(|control| control.extent);
        let (Some(back), Some(frame)) = (
            extent("BTN_Cancel"),
            extent("LBL_LIST_FRAME").or_else(|| extent("LST_EventList")),
        ) else {
            return;
        };
        let Some(proto) = gui.find("BTN_Default").cloned() else {
            return;
        };
        let added: &[&str] = if self.of_pad() {
            &[SAVE_NEW_BUTTON, DISCARD_BUTTON, RENAME_BUTTON, SHARE_BUTTON]
        } else {
            &[DISCARD_BUTTON]
        };
        for tag in added {
            let mut button = proto.clone();
            button.tag = (*tag).into();
            button.id = -1;
            gui.controls.push(button);
        }
        let gap = super::pad_presets::foot_gap(back.width);
        let wanted: Vec<(&'static str, i32)> = if self.of_pad() {
            (self.foot.iter())
                .filter_map(|(role, weight)| Some((foot_tag(role)?, *weight)))
                .collect()
        } else {
            kbm_foot().to_vec()
        };
        let placed = super::pad_presets::place_foot(
            [frame.left, frame.left + frame.width],
            "BTN_Cancel",
            &wanted,
            gap,
        );
        place(gui, &placed);
    }

    /// Opens the presets' dropdown, its cursor on the preset in use.
    fn open_presets(&mut self, vm: &ViewModel) {
        let rows = super::pad_presets::apply_rows(vm);
        // At the page shown (`PAD_PAGE`), else the one in use.
        let lit =
            super::pad_presets::page_shown(vm).or_else(|| super::pad_presets::page_in_use(vm));
        let at = rows
            .iter()
            .position(|(own, _)| own.is_some() && *own == lit);
        self.presets.toggle(Some(at.unwrap_or(0)));
    }

    /// The presets' box round the "Using:" words, from just left of them
    /// to their room's end, the words clear of its arrow; and the dropdown
    /// under it, as wide as the list's two fifths at least, down to the
    /// list's bottom.
    fn place_presets(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        self.presets_placed.clone_from(&self.presets_words);
        let (Some(matches), Some(list)) = (
            gui.find(MATCHES)
                .and_then(|matches| matches.proto.as_deref())
                .map(|proto| proto.extent),
            gui.find("LST_EventList").map(|list| list.extent),
        ) else {
            return;
        };
        let arrow = (matches.height as f32 * section_filter::BADGE_ROOM).ceil() as i32;
        let left = matches.left - PRESETS_INSET;
        let width = matches.width + PRESETS_INSET;
        let at = fmt_odyssey::gui::Rect {
            left,
            top: matches.top,
            width,
            height: matches.height,
        };
        let wide = width.max(list.width * 2 / 5);
        let top = matches.top + matches.height;
        for control in &mut gui.controls {
            match control.tag.as_str() {
                MATCHES => {
                    if let Some(proto) = control.proto.as_deref_mut() {
                        proto.extent.width -= arrow;
                    }
                }
                PRESETS_BOX => {
                    control.extent = at;
                    // Its words in from its frame, where the list's words
                    // start.
                    if let Some(proto) = control.proto.as_deref_mut() {
                        proto.extent = at;
                        proto.extent.left += PRESETS_INSET;
                        proto.extent.width -= PRESETS_INSET;
                    }
                }
                PRESETS | PRESETS_FILL => {
                    control.extent.left = left;
                    control.extent.top = top;
                    control.extent.width = wide;
                    if let Some(proto) = control.proto.as_deref_mut() {
                        proto.extent.left = left + 4;
                        proto.extent.top = top;
                        proto.extent.width = wide - 8;
                    }
                    if let Some(bar) = control.scrollbar.as_deref_mut() {
                        bar.extent.left = left + wide - bar.extent.width;
                    }
                }
                _ => {}
            }
        }
        // From the box's left, at least as wide as the box and as wide as
        // the longest preset's name.
        section_filter::fit_width(
            gui,
            (textures, source),
            PRESETS_PARTS,
            &self.presets_words,
            [at.left, at.width],
            [left, list.left + list.width],
        );
        section_filter::fit_drop(
            gui,
            PRESETS_PARTS,
            self.presets_words.len(),
            list.top + list.height,
        );
    }

    /// The line at the controller's list's top: the preset matched at its
    /// left (`MATCHES`) and the section filter at its right, its right
    /// edge in line with the list's frame's. The line stands where the
    /// list's first row stood, and stays as the list scrolls; the rows
    /// start under it (`section_filter`).
    /// The switch of sets of controls worked: by its box's or dropdown's
    /// row picked (`at`), or by the right stick's click. The presets' and
    /// the sections' dropdowns close first; the focus goes back to the
    /// list as the switch's closes.
    fn work_sets(&mut self, at: Option<(&str, usize)>, vm: &ViewModel, out: &mut Vec<Intent>) {
        let was = self.sets.drop.open;
        if !was {
            self.presets.close();
            self.filter.close();
        }
        match at {
            Some((list, index)) => {
                self.sets.row(list, index, vm, out);
            }
            None => {
                self.sets.work(vm);
            }
        }
        if was && !self.sets.drop.open {
            // The list is another set's: no box of a row is chosen in it.
            self.at_row = None;
            self.at_cell = 0;
            self.sent = Some(Tab::Pad.first());
        }
    }

    fn add_filter(&self, gui: &mut fmt_odyssey::gui::Gui) {
        let Some(list) = gui.find("LST_EventList").cloned() else {
            return;
        };
        if !self.of_pad() {
            if self.tab == Tab::Keys {
                super::control_sets::SetSwitch::add(gui, "LST_EventList", list.border.clone());
            }
            return;
        }
        let Some(proto) = list.proto.as_deref() else {
            return;
        };
        let row = proto.extent.height;
        // The rows are as far from the frame's top and bottom as they
        // were (`paint::rows_that_fit`), less half of that over the line,
        // so that as many rows show as without it.
        let inset = (proto.extent.top - list.extent.top).max(0);
        let line_top = list.extent.top + inset / 2;
        let right = list.extent.left + list.extent.width;
        let width = list.extent.width * 2 / 5;
        let left = right - width;
        let bottom = list.extent.top + list.extent.height - inset;
        let fit = ((bottom - line_top - row) / row.max(1)).max(1);
        let rows = self.section_count.clamp(1, fit as usize);
        self.drop_rows
            .store(self.section_count, std::sync::atomic::Ordering::Relaxed);
        // The frame stays where it was, drawn by a control of its own, and
        // the list starts under the line.
        let mut frame = list.clone();
        frame.tag = FRAME.into();
        frame.kind = fmt_odyssey::gui::Kind::Label;
        frame.proto = None;
        frame.scrollbar = None;
        frame.hilight = None;
        for control in &mut gui.controls {
            if control.tag == "LST_EventList" {
                control.border = None;
                control.extent.top += row;
                control.extent.height -= row;
                if let Some(proto) = control.proto.as_deref_mut() {
                    proto.extent.top += row - inset / 2;
                }
                if let Some(bar) = control.scrollbar.as_deref_mut() {
                    bar.extent.top += row + inset / 2;
                    bar.extent.height -= row + inset / 2;
                }
            }
        }
        gui.controls.insert(0, frame);
        // The switch of sets of controls in the title bar, made as the
        // dropdowns are, from the list.
        super::control_sets::SetSwitch::add(gui, "LST_EventList", list.border.clone());
        // The switch to the "Guns" bindings just left of the filter,
        // as wide as it needs (`fit_drawn`).
        let mut switch = list.clone();
        switch.tag = GUN_SWITCH.into();
        switch.border = None;
        switch.scrollbar = None;
        switch.extent.top = line_top;
        switch.extent.height = row;
        switch.extent.left = left - FILTER_GAP - width;
        switch.extent.width = width;
        if let Some(proto) = switch.proto.as_deref_mut() {
            proto.extent.top = line_top;
            proto.extent.left = switch.extent.left;
            proto.extent.width = width;
        }
        gui.controls.insert(0, switch);
        section_filter::add(gui, "LST_EventList", [left, line_top, width], rows);
        // The presets' box round the "Using:" line, and its dropdown,
        // placed in `fit_drawn`: made from the list as it is now, unframed,
        // as the section filter's are, so that the fill hides the rows
        // under it.
        let unframed = gui
            .find("LST_EventList")
            .cloned()
            .unwrap_or_else(|| list.clone());
        let [mut presets_box, presets_fill, presets] = section_filter::make(
            &unframed,
            PRESETS_PARTS,
            [list.extent.left, line_top, width],
            1,
        );
        presets_box.border.clone_from(&list.border);
        let mut matches = list.clone();
        matches.tag = MATCHES.into();
        matches.border = None;
        matches.scrollbar = None;
        matches.extent.top = line_top;
        matches.extent.height = row;
        matches.extent.width = left - FILTER_GAP - list.extent.left;
        if let Some(proto) = matches.proto.as_deref_mut() {
            proto.extent.top = line_top;
            proto.extent.width = left - FILTER_GAP - proto.extent.left;
        }
        gui.controls.insert(0, matches);
        // Over the list, whose ground would dim it (its words, its Y), and
        // under the dropdowns.
        let over = (gui.controls.iter())
            .position(|control| control.tag == "LST_EventList")
            .map_or(0, |at| at + 1);
        gui.controls.insert(over, presets_box);
        gui.controls.extend([presets_fill, presets]);
        for control in &mut gui.controls {
            if control.tag == section_filter::BOX {
                control.border = list.border.clone();
            }
        }
    }
}

/// Each button of a row as `placed` puts it (`pad_presets::place_foot`).
fn place(gui: &mut fmt_odyssey::gui::Gui, placed: &[(&'static str, i32, i32)]) {
    for control in &mut gui.controls {
        if let Some(&(_, left, width)) = placed.iter().find(|(tag, ..)| *tag == control.tag) {
            control.extent.left = left;
            control.extent.width = width;
        }
    }
}

/// Whether `row` is an action, the game's own or a mod's, which has "Guns"
/// bindings: not a heading, the chord modifier nor a mod's key.
pub(super) fn gunned(row: &KeyRow) -> bool {
    !row.action.is_empty() && row.action != PAD_MODIFIER && !row.action.starts_with("modkey.")
}

/// A row's own binding with all weapons in the "Guns" view
/// (`gun_rows` keeps it in `KeyRow::gun_key`), else its binding.
fn gun_own(row: &KeyRow) -> &str {
    row.gun_key.as_deref().unwrap_or(&row.key)
}

/// The binding `row` acts on with a gun (`KeyRow::gun_key`): its own where
/// it has no "Guns" binding apart.
pub fn gun_binding(row: &KeyRow) -> &str {
    match &row.gun_key {
        Some(gun) if gunned(row) => gun,
        _ => bound_key(row),
    }
}

/// Whether `row` acts otherwise with a gun: its binding with a gun is
/// another (its own "Guns" override, or another's taking its
/// binding then). An override the same as its own binding is no
/// difference.
pub fn gun_differs(row: &KeyRow) -> bool {
    gunned(row) && gun_binding(row) != bound_key(row)
}

/// `rows` as their "Guns" bindings: each row's binding with a gun in
/// its place (`gun_binding`), and its own binding where the gun's was
/// (`KeyRow::gun_key`), so that the screens show and edit the "Guns"
/// bindings as they do the others, and still know each row's own.
///
/// An action with more than one binding with a gun has a row more for
/// each (`KeyRow::also`), after its own, which the lists leave out but the
/// drawing and the picker read by button. Each action is named as a gun's
/// (`GUN_NAMES`): Saber style as "Pistol grip".
pub fn gun_rows(rows: &[KeyRow]) -> Vec<KeyRow> {
    gun_rows_as(rows, true)
}

/// `gun_rows`, each action named as a gun's where `renamed`, else as it
/// is.
pub fn gun_rows_as(rows: &[KeyRow], renamed: bool) -> Vec<KeyRow> {
    let mut gun = Vec::with_capacity(rows.len());
    // A row `spread` adds for another button with all weapons is in the
    // buttons the action has with a gun (`KeyRow::gun_key`) already.
    for row in rows.iter().filter(|row| !row.also) {
        let mut row = row.clone();
        if renamed && gunned(&row) {
            row.label = gun_name(&row).to_string();
        }
        let Some(list) = row.gun_key.take().filter(|_| gunned(&row)) else {
            // As with any weapon, on each of its buttons.
            gun.extend(spread([&row]));
            continue;
        };
        let chords = gun_list(&list);
        let own = std::mem::replace(
            &mut row.key,
            chords
                .first()
                .map_or_else(String::new, |chord| chord.to_string()),
        );
        row.gun_key = Some(own);
        // Its other buttons with a gun, as its other buttons
        // (`row_keys`).
        row.more = (chords.iter().skip(1))
            .map(|chord| chord.to_string())
            .collect();
        let more: Vec<KeyRow> = (chords.iter().skip(1))
            .map(|chord| KeyRow {
                key: chord.to_string(),
                more: Vec::new(),
                also: true,
                ..row.clone()
            })
            .collect();
        gun.push(row);
        gun.extend(more);
    }
    gun
}

/// A row's bindings with a gun (`KeyRow::gun_key`, `KeyRow::gun`) one by
/// one (`GUN_SEPARATOR`): none for an empty one.
pub fn gun_list(list: &str) -> Vec<&str> {
    list.split(GUN_SEPARATOR)
        .filter(|chord| !chord.is_empty())
        .collect()
}

/// What `row`'s action is called as a gun's (`GUN_NAMES`), else its label.
pub fn gun_name(row: &KeyRow) -> &str {
    (GUN_NAMES.iter())
        .find(|(action, _)| *action == row.action && !row.renamed)
        .map_or(row.label.as_str(), |(_, name)| name)
}

/// `vm` with every list of binding rows as their "Guns" bindings
/// (`gun_rows`), marked as such (`ViewModel::gun_layer`): the screens show
/// and edit the "Guns" bindings through it.
pub fn gun_vm(vm: &ViewModel) -> ViewModel {
    let mut gun = vm.clone();
    gun.gun_layer = true;
    gun.keys = gun_rows(&vm.keys);
    gun.key_defaults = gun_rows(&vm.key_defaults);
    gun.pad_keys = gun_rows(&vm.pad_keys);
    for (_, rows) in &mut gun.pad_presets {
        *rows = gun_rows(rows);
    }
    for rows in &mut gun.pad_customs {
        *rows = gun_rows(rows);
    }
    if let Some((_, rows)) = &mut gun.pad_yours {
        *rows = gun_rows(rows);
    }
    gun
}

/// `vm` as the bindings screens show it: as its "Guns" bindings
/// (`gun_vm`) while the switch shows them (`ViewModel::gun_view`).
pub(super) fn shown_vm(vm: &ViewModel) -> std::borrow::Cow<'_, ViewModel> {
    if vm.gun_view && !vm.gun_layer {
        std::borrow::Cow::Owned(gun_vm(vm))
    } else {
        std::borrow::Cow::Borrowed(vm)
    }
}

/// A binding's setting (`setting`), its "Guns" one where `gun`
/// (`PAD_GUN_PREFIX`): a key has none, and keeps its own.
pub fn layer_setting(device: Device, gun: bool, action: &str, key: &str) -> (String, String) {
    if !gun || device == Device::Keys || action.starts_with("modkey.") || action == PAD_MODIFIER {
        return setting(device, action, key);
    }
    // Unbound with a gun is as with any weapon: no "Guns" binding
    // is ever none.
    let value = if key.is_empty() { GUN_SAME } else { key };
    (format!("{PAD_GUN_PREFIX}{action}"), value.to_string())
}

/// The "Guns" override `row` has as its setting's value: its binding,
/// or `GUN_SAME` where it has none.
fn gun_value(row: &KeyRow) -> String {
    match row.gun.as_deref() {
        None | Some("") => GUN_SAME.to_string(),
        Some(binding) => binding.to_string(),
    }
}

/// How strong the gun's colour (`gun_tint`) washes the controller's
/// Bindings list and the Layout tab's picker in the "Guns" view, over
/// their own fill and under their words: a hint of it, so that the gun's
/// own words, the faded rows, the gold of an edit and the preset's colour
/// all still read on it.
pub const GUN_WASH: f32 = 0.12;

/// The wash of the gun's colour (`GUN_WASH`).
pub fn gun_wash(vm: &ViewModel) -> [f32; 4] {
    let [r, g, b] = gun_tint(vm);
    [r, g, b, GUN_WASH]
}

/// The guns' colour in the game's palette (`pad_diagram::gun_colour`).
pub fn gun_tint(vm: &ViewModel) -> [f32; 3] {
    let game = vm.session.campaign.unwrap_or(vfs::Game::Kotor1);
    crate::components::pad_diagram::gun_colour(crate::paint::Palette::of(game).base)
}

/// The game's words colour, dimmed: the switch's word not chosen.
pub(super) fn dim_tint(vm: &ViewModel) -> [f32; 3] {
    let game = vm.session.campaign.unwrap_or(vfs::Game::Kotor1);
    crate::paint::Palette::of(game)
        .base
        .map(|channel| channel * SWITCH_DIM)
}

/// How bright the switch's word not chosen is, of the words' colour.
const SWITCH_DIM: f32 = 0.5;
/// How long the switch's chosen word stays lit after a switch, in seconds,
/// as a section's heading is (`section_filter::FLASH_SECONDS`).
const SWITCH_FLASH: f32 = section_filter::FLASH_SECONDS;
/// The words of the switch's first side, longest first: in turn the
/// longest that fits beside what the row has at its left.
pub(super) const SWITCH_ALL: [&str; 4] = ["Any weapon  |", "Any weapon |", "Any  |", "Any |"];
/// `SWITCH_ALL` with `any` for "Any weapon", a mode's own name for it as it is
/// however little room there is.
pub(super) fn switch_all(any: &str) -> [String; 4] {
    SWITCH_ALL.map(|words| {
        if any == ALL_WEAPONS {
            words.to_string()
        } else {
            words
                .replace(ALL_WEAPONS, any)
                .replace("Any ", &format!("{any} "))
        }
    })
}
/// The switch's text sizes, tried in turn (`KeyMapping::fit_drawn`):
/// smaller before "Any weapon" gives way to "All", and before either
/// gives way to "Guns" alone.
pub(super) const SWITCH_SIZES: [f32; 3] = [1.0, 0.9, 0.8];
/// The keyboard's key for the switch, named in its hint.
pub const SWITCH_KEY: &str = "Tab";
/// The pad's button for the switch (X, or Square), named as the settings
/// name it.
pub const SWITCH_BUTTON: &str = "West";
/// The hint for the switch (`GunSwitch`): X, and the side it switches to.
pub(super) fn switch_hint(vm: &ViewModel) -> (&'static [&'static str], Vec<u8>) {
    const X: &[&str] = &[SWITCH_BUTTON];
    let [any, guns] = super::control_sets::weapon_words(vm);
    (X, strings::bytes(if vm.gun_view { &any } else { &guns }))
}

/// The switch between the bindings with any weapon and those with a gun
/// (`[ Any weapon | Guns ] X`): on the Layout tab's picker, the
/// Bindings list and Mouse and Keyboard's list. The game keeps which side
/// is chosen (`GUN_VIEW`, `ViewModel::gun_view`); the switch lights the
/// side chosen for a moment after each switch.
#[derive(Debug, Clone, Default)]
pub(super) struct GunSwitch {
    /// The side last seen chosen.
    seen: bool,
    /// How long the chosen side stays lit yet.
    flash: f32,
}

impl GunSwitch {
    pub(super) fn new(vm: &ViewModel) -> GunSwitch {
        GunSwitch {
            seen: vm.gun_view,
            flash: 0.0,
        }
    }

    /// The other side chosen.
    pub(super) fn toggle(vm: &ViewModel, out: &mut Vec<Intent>) {
        // Nothing where the set of controls shown has no "Guns" bindings
        // (`control_sets::guns`): the switch is hidden there.
        if !super::control_sets::guns(vm) {
            return;
        }
        out.push(Intent::Setting(GUN_VIEW.into(), (!vm.gun_view).to_string()));
    }

    /// The side `gun` chosen, as a click on its words chooses it: nothing
    /// where it is chosen already (a click on the side chosen flipped the
    /// switch to the other).
    pub(super) fn choose(gun: bool, vm: &ViewModel, out: &mut Vec<Intent>) {
        if vm.gun_view != gun {
            Self::toggle(vm, out);
        }
    }

    /// The side chosen now, where it changed since last seen: it lights.
    pub(super) fn changed(&mut self, vm: &ViewModel) -> Option<bool> {
        if vm.gun_view == self.seen {
            return None;
        }
        self.seen = vm.gun_view;
        self.flash = SWITCH_FLASH;
        Some(vm.gun_view)
    }

    pub(super) fn tick(&mut self, dt: f32) {
        self.flash = (self.flash - dt.max(0.0)).max(0.0);
    }

    pub(super) fn still(&self) -> bool {
        self.flash <= 0.0
    }

    /// The switch as a row's words at its right end: "Any weapon |" beside
    /// "Guns" (`Row::aside`, `Row::value`), the side chosen bright (the
    /// guns' in their colour) and the other dim, and the pad's X picture
    /// while a pad plays. `row` keeps its own words at its left.
    pub(super) fn on_row(&self, mut row: Row, vm: &ViewModel) -> Row {
        let lit = self.flash / SWITCH_FLASH.max(f32::EPSILON);
        let light =
            |colour: [f32; 3]| colour.map(|channel| channel + (1.0 - channel) * lit * SWITCH_LIGHT);
        let game = vm.session.campaign.unwrap_or(vfs::Game::Kotor1);
        let words = crate::paint::Palette::of(game).base;
        let (all, guns) = if vm.gun_view {
            (dim_tint(vm), light(gun_tint(vm)))
        } else {
            (light(words), dim_tint(vm))
        };
        let [any, with_guns] = super::control_sets::weapon_words(vm);
        let names = super::control_sets::shorter(vm);
        row.aside = (std::iter::once(any.clone()).chain(super::control_sets::forms(names, &any)))
            .flat_map(|any| switch_all(&any))
            .map(|words| strings::bytes(&words))
            .collect();
        row.aside_tint = Some(all);
        row.value = Some(strings::bytes(&with_guns));
        row.value_tint = Some(guns);
        row.badge = vm
            .pad_playing
            .then(|| crate::icons::pad_texture(&vm.pad_kind, SWITCH_BUTTON));
        row
    }
}

/// The switch as it stands in the Bindings list's line
/// (`KeyMapping::fit_drawn`): its first side ("Any weapon |"), None where only
/// the other has room, the other ("Guns"), and at which of `SWITCH_SIZES`.
#[derive(Debug, Clone, PartialEq)]
struct SwitchFit {
    all: Option<String>,
    guns: String,
    size: f32,
}

/// How far toward white the chosen side is as it lights, at the start.
const SWITCH_LIGHT: f32 = 0.6;

impl KeyMapping {
    /// The list of bindings: with any weapon, each row with a "Guns"
    /// binding apart has it beside its own binding ("(Guns: LT)", in
    /// the guns' colour, in gold while not yet saved, never underlined); in the
    /// "Guns" view (`ViewModel::gun_view`) each row's binding with a
    /// gun, a row the same as with any weapon dim, a row apart in the
    /// guns' colour, with what it has with any weapon where that is not
    /// among its buttons ("(Any weapon: RB)"). The accent and the presets' colours stand
    /// before the guns' (`pad_row_tint`, `key_row_tint`).
    /// `shown` is `vm` as the list shows it (`shown_vm`).
    fn list_state(&self, vm: &ViewModel, shown: &ViewModel) -> ControlState {
        let [any, with_guns] = super::control_sets::weapon_words(vm);
        let device = self.device();
        // Only the controller's bindings have the switch.
        let gun = vm.gun_view && device == Device::Pad;
        let lines = self.lines(shown);
        let cursor = self.cursor_row(vm);
        // Aim's binding as the list shows it, which presses the alternate
        // attack too with a gun (`AIM_ALSO`).
        let (also, by) = AIM_ALSO;
        let covering = lines.iter().find_map(|line| match line {
            Line::Binding(row) if row.action == by => Some(*row),
            _ => None,
        });
        // The rows as they are with all weapons: each action's bindings
        // with a gun (`gun_list`), and what takes a row's button from it
        // with a gun, by the button (each "Guns" binding's action, as
        // a gun's, `gun_name`).
        let raw = device.rows(vm);
        let with_gun = |action: &str| {
            (raw.iter())
                .find(|row| row.action == action && !row.also)
                .map_or_else(Vec::new, |row| match &row.gun_key {
                    Some(gun) if gunned(row) => gun_list(gun),
                    _ => row_keys(row),
                })
        };
        let takers: Vec<(&str, &str)> = (raw.iter())
            .filter(|row| gunned(row) && !row.also)
            .flat_map(|row| {
                (row.gun.as_deref().map_or_else(Vec::new, gun_list))
                    .into_iter()
                    .map(move |chord| (chord, gun_name(row)))
            })
            .collect();
        // A pad's buttons as their pictures (`pad_token`, `pictured_aside`).
        let names = |chords: &[&str]| {
            (chords.iter())
                .map(|chord| match device {
                    Device::Pad => pad_token(chord),
                    Device::Keys => device.shown(chord, vm),
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let acts = super::control_sets::acts(vm);
        let short = super::control_sets::shorter(vm);
        let rows: Vec<Row> = lines
            .into_iter()
            .enumerate()
            .map(|(index, line)| {
                let bound = match &line {
                    Line::Binding(row) => Some(*row),
                    Line::Heading(_) => None,
                };
                let shown_row = (|| {
                    let row = match line {
                        Line::Heading(words) => return heading(words),
                        Line::Binding(row) => row,
                    };
                    // The action at the row's left, its binding at its right:
                    // a pad's as its button (`icons`) after the words that say
                    // how it is pressed (`pad_shown`).
                    let (value, badge) = if device == Device::Pad && !bound_key(row).is_empty() {
                        pad_shown_of(&row.action, bound_key(row), vm)
                    } else {
                        let shown = device.shown(bound_key(row), vm);
                        (Some(strings::bytes(&shown)), None)
                    };
                    // The power wheel's own actions in its colour, as the
                    // Layout tab draws them. Mouse and Keyboard's in gold while
                    // changed and not yet saved, as the controller's.
                    let tint = match device {
                        Device::Pad => {
                            pad_row_tint(shown, &row.action, &keys_value(&row_keys(row)))
                        }
                        Device::Keys => key_row_tint(vm, &self.before, row),
                    };
                    let wheel = || {
                        WHEEL_ONLY
                            .contains(&row.action.as_str())
                            .then_some(WHEEL_COLOUR)
                    };
                    let label = match device {
                        Device::Pad => &*row.label,
                        Device::Keys => super::control_sets::key_name(vm, row),
                    };
                    let label = strings::bytes(label);
                    let mut shown_row = Row {
                        shorter: super::control_sets::row_forms(short, &label),
                        text: label,
                        badge,
                        value,
                        ..Row::default()
                    };
                    // A key the mode shown has, that the action does nothing
                    // there.
                    if device == Device::Keys && super::control_sets::key_idle(vm, row) {
                        shown_row.tint = tint;
                        shown_row.look.faded = true;
                        shown_row.aside = [IDLE_KEY, IDLE_HERE_SHORT].map(strings::bytes).to_vec();
                        shown_row.aside_tint = Some(dim_tint(vm));
                        return shown_row;
                    }
                    // Where the mode of the set of controls shown has its
                    // button, that it does nothing there.
                    if device == Device::Pad
                        && (acts.as_ref()).is_some_and(|acts| acts.idle_row(row))
                    {
                        shown_row.tint = tint;
                        shown_row.look.faded = true;
                        shown_row.aside = [IDLE_HERE, IDLE_HERE_SHORT].map(strings::bytes).to_vec();
                        shown_row.aside_tint = Some(dim_tint(vm));
                        return shown_row;
                    }
                    let differs = device == Device::Pad && gun_differs(row);
                    // Its bindings with a gun, its own first where it keeps it.
                    let list = with_gun(&row.action);
                    // A binding another's "Guns" binding takes from it
                    // (Lock-On where Saber style takes RS): unbound with a gun.
                    let shadowed = differs && list.is_empty();
                    // The alternate attack where Aim takes its button with a
                    // gun: Aim presses it there (`AIM_ALSO`), so it is no
                    // "none". With all weapons it says nothing; with guns it
                    // shows Aim's binding, saying so.
                    let covered = (shadowed && row.action == also)
                        .then_some(covering)
                        .flatten()
                        .filter(|aim| !bound_key(aim).is_empty());
                    if gun && let Some(aim) = covered {
                        (shown_row.value, shown_row.badge) = pad_shown(bound_key(aim), vm);
                        shown_row.tint = tint.or_else(wheel);
                        shown_row.look.faded = true;
                        shown_row.aside = covered_words(&aim.label);
                        return shown_row;
                    }
                    // What takes its button with a gun, by name: "(Guns: RS
                    // is Pistol grip)" with all weapons, "(RS is Pistol grip)" with
                    // guns, dim (`taken_words`).
                    let base = if gun {
                        row.gun_key.as_deref()
                    } else {
                        Some(bound_key(row))
                    };
                    let taker = base
                        .filter(|_| shadowed && covered.is_none())
                        .and_then(|base| takers.iter().find(|(gun, _)| *gun == base));
                    if let Some((button, taker)) = taker {
                        shown_row.tint = tint.or_else(wheel);
                        shown_row.look.faded = gun;
                        shown_row.aside = taken_words(&with_guns, (&names(&[button]), taker), gun);
                        shown_row.aside_tint = Some(dim_tint(vm));
                        return shown_row;
                    }
                    if gun && gunned(row) {
                        // Bright where it has an override of its own, with any
                        // more buttons it has with a gun: "(also RS)".
                        if row.gun.is_some() {
                            shown_row.tint = tint.or_else(|| Some(gun_tint(vm)));
                            let moved: Vec<&str> = (raw.iter())
                                .find(|own| own.action == row.action && !own.also)
                                .map_or_else(Vec::new, row_keys)
                                .into_iter()
                                .filter(|key| !list.contains(key))
                                .collect();
                            if !moved.is_empty() {
                                shown_row.aside = gun_words(&any, &names(&moved));
                                shown_row.aside_tint = Some(dim_tint(vm));
                            }
                        } else {
                            shown_row.tint = tint.or_else(wheel);
                            shown_row.look.faded = true;
                        }
                    } else {
                        shown_row.tint = tint.or_else(wheel);
                        if differs && !list.is_empty() {
                            // "(Guns: also RS)" where it keeps its own
                            // buttons, else "(Guns: RS)".
                            let mine = row_keys(row);
                            let added: Vec<&str> = list
                                .iter()
                                .copied()
                                .filter(|chord| !mine.contains(chord))
                                .collect();
                            let kept =
                                !mine.is_empty() && mine.iter().all(|key| list.contains(key));
                            shown_row.aside = if kept {
                                also_words(&with_guns, &names(&added))
                            } else {
                                gun_words(&with_guns, &names(&list))
                            };
                            shown_row.aside_tint = Some(gun_tint(vm));
                            shown_row.aside_marked = pad_gun_unsaved(vm, row);
                        }
                    }
                    // The kata's row, on no button of its own, names the two that
                    // make it pressed together. With a gun they do not.
                    if device == Device::Pad
                        && !gun
                        && row.action == "kata"
                        && bound_key(row).is_empty()
                        && shown_row.aside.is_empty()
                        && let Some((attack, other)) = super::pad_presets::kata_buttons(raw, None)
                    {
                        let words = format!("({} + {})", pad_token(other), pad_token(attack));
                        shown_row.aside = vec![strings::bytes(&words)];
                        shown_row.aside_tint = Some(dim_tint(vm));
                    }
                    // Security's row names its context hold: Use's button held
                    // on a lock (`SECURITY_HOLD`).
                    if device == Device::Pad
                        && row.action == SECURITY_HOLD.1
                        && shown_row.aside.is_empty()
                        && let Some(by) = (raw.iter())
                            .find(|other| other.action == SECURITY_HOLD.0 && !other.also)
                            .map(bound_key)
                            .filter(|key| !key.is_empty() && !key.ends_with(HOLD_SUFFIX))
                            // Nothing else held on it: a hold there of
                            // another action's is that action's, and Use's
                            // button has no Security then (`held_beside`).
                            .filter(|key| {
                                let held = format!("{key}{HOLD_SUFFIX}");
                                !raw.iter().any(|other| row_keys(other).contains(&held.as_str()))
                            })
                    {
                        shown_row.aside =
                            security_hold_words(&pad_token(by), !bound_key(row).is_empty());
                        shown_row.aside_tint = Some(dim_tint(vm));
                    }
                    shown_row
                })();
                let mut shown_row = shown_row;
                shown_row.aside = super::control_sets::with_forms(short, shown_row.aside);
                let shown_row = pictured_aside(shown_row, vm);
                self.dup_row(shown_row, bound, (index, cursor), gun, vm)
            })
            .collect();
        // While the section dropdown is open, the rows show their actions
        // alone: their bindings' boxes and the words beside them, at the
        // rows' right end, would show in halves past the dropdown, which
        // ends under its box's.
        let rows: Vec<Row> = if self.filter.drop.open {
            (rows.into_iter())
                .map(|mut row: Row| {
                    row.boxes.clear();
                    row.aside.clear();
                    row.aside_buttons.clear();
                    row
                })
                .collect()
        } else {
            rows
        };
        ControlState {
            list: Some(ListView {
                rows,
                ..ListView::default()
            }),
            ..ControlState::default()
        }
    }
}

/// `row` with each pad button its words beside its binding name
/// (`Row::aside`, `{RightThumb}` as `pad_token` names it) as its picture
/// (`button_words`): "(Guns: also [RS])".
pub(super) fn pictured_aside(mut row: Row, vm: &ViewModel) -> Row {
    if !row.aside.iter().any(|words| words.contains(&b'{')) {
        return row;
    }
    let mut buttons = Vec::new();
    row.aside = (row.aside.iter())
        .map(|words| {
            let (marked, pictures) = button_words(&fmt_odyssey::code_page(words), vm);
            if pictures.len() > buttons.len() {
                buttons = pictures;
            }
            marked
        })
        .collect();
    row.aside_buttons = buttons;
    row
}

/// A row's binding on the other side of the switch (`guns` the word for that
/// side) beside its own, `named` as the list names bindings (`Row::aside`):
/// "(Guns: LT)", and in the "Guns" view "(Any weapon: RB)".
pub fn gun_words(guns: &str, named: &str) -> Vec<Vec<u8>> {
    vec![strings::bytes(&format!("({guns}: {named})"))]
}

/// What a row that has more buttons with a gun than its own says beside
/// its binding with any weapon, `named` those as the list names them:
/// "(Guns: also RS)".
pub fn also_words(guns: &str, named: &str) -> Vec<Vec<u8>> {
    vec![strings::bytes(&format!("({guns}: also {named})"))]
}

/// What a button another action's "Guns" binding takes does with a
/// gun, `{button}` the button, `{action}` that action: "RS is Pistol
/// grip" (`taken_words`). One line for the words everywhere.
pub const TAKEN_WORDS: &str = "{button} is {action}";

/// What Default has the cursor's action on, beside it (`with_default`), and
/// the word for nothing.
const DEFAULT_ASIDE: &str = "(Default: {key})";
/// The same in the pop-up that binds the action, under "Now: ...".
const DEFAULT_ON: &str = "Default:";
const UNBOUND_KEY: &str = "none";

/// What a row whose button `taker`'s "Guns" binding takes says
/// beside its binding, `button` that button as the list names it, in turn
/// shorter where it would not fit: with all weapons "(Guns: RS is
/// Pistol grip)", "(Guns: Pistol grip)"; in
/// the "Guns" view (`gun`) "(RS is Pistol grip)".
pub fn taken_words(guns: &str, (button, taker): (&str, &str), gun: bool) -> Vec<Vec<u8>> {
    let taken = TAKEN_WORDS
        .replace("{button}", button)
        .replace("{action}", taker);
    let forms = if gun {
        vec![format!("({taken})")]
    } else {
        vec![format!("({guns}: {taken})"), format!("({guns}: {taker})")]
    };
    forms.iter().map(|words| strings::bytes(words)).collect()
}

/// The action Aim presses too with a gun, and Aim, by their settings
/// names (`pad::AIM_ALSO`): with a gun the alternate attack draws a gun
/// put away, so Aim sends it wherever Aim is bound.
pub const AIM_ALSO: (&str, &str) = ("alt_attack", "aim");

/// What the alternate attack's row says in the "Guns" view where
/// Aim takes its button (`AIM_ALSO`): "(with Aim)", or nothing where
/// that does not fit.
pub fn covered_words(aim: &str) -> Vec<Vec<u8>> {
    vec![strings::bytes(&format!("(with {aim})"))]
}

/// Whether the controller's row `row` has a "Guns" binding changed
/// since its preset as saved: it differs from the one that preset has
/// (`pad_row_tint`).
fn pad_gun_unsaved(vm: &ViewModel, row: &KeyRow) -> bool {
    if !gunned(row) {
        return false;
    }
    let own = compared(vm);
    stored_rows(vm, own)
        .and_then(|rows| rows.iter().find(|saved| saved.action == row.action))
        .is_some_and(|saved| saved.gun != row.gun)
}

/// The switch to the "Guns" bindings (`GUN_SWITCH`) `wide` across,
/// ending at `right`; its left edge.
fn fit_switch(gui: &mut fmt_odyssey::gui::Gui, right: i32, wide: i32) -> i32 {
    let left = right - wide;
    for control in &mut gui.controls {
        if control.tag == GUN_SWITCH {
            control.extent.left = left;
            control.extent.width = wide;
            if let Some(proto) = control.proto.as_deref_mut() {
                proto.extent.left = left;
                proto.extent.width = wide;
            }
        }
    }
    left
}

/// The switch's hint's shorter words (`Screen::pad_hint_shorter`):
/// "All" for "Any weapon", and a mode's own words for them as `shorter` has them.
pub(super) fn switch_hint_shorter(
    words: &[u8],
    shorter: &super::control_sets::Shorter,
) -> Vec<Vec<u8>> {
    let mut forms = super::control_sets::row_forms(shorter, words);
    forms.extend(super::control_sets::with_forms(
        shorter,
        hint_shorter(words),
    ));
    forms
}

/// `switch_hint_shorter` by the menu's own words alone.
fn hint_shorter(words: &[u8]) -> Vec<Vec<u8>> {
    if words == ALL_WEAPONS.as_bytes() {
        vec![strings::bytes("All")]
    } else if let Some(rest) = words.strip_prefix(b"Set under ")
        && let Some(end) = (rest.windows(2)).position(|pair| pair == b". ")
    {
        // A on a button the "Guns" view inherits (`INHERITED_HINT`), at
        // 800x600, whatever its mode calls Any weapon.
        let any = &rest[..end];
        vec![
            [b"Set under ", any, b"."].concat(),
            [b"Under ", any].concat(),
        ]
    } else if let Some((_, shorter)) =
        (super::pad_menu::SHOW_SHORTER.iter()).find(|(long, _)| long.as_bytes() == words)
    {
        // The links between the Layout and Bindings tabs, at 800x600.
        shorter.iter().map(|words| strings::bytes(words)).collect()
    } else {
        Vec::new()
    }
}
