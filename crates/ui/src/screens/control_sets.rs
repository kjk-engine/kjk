//! The controller menu's sets of controls (`vm::PadSet`): Jedi Academy's,
//! each combat mode's that changes the controls (Classic), and each mod's
//! own (`[controls]` in its `mod.toml`). The menu shows one set at a time,
//! on its Layout and Bindings tabs alike: the one in force
//! (`ViewModel::pad_set`), or the one picked on its switch
//! (`ViewModel::pad_set_view`, `key_mapping::PAD_SET_VIEW`), which changes
//! only what the menu shows, never the combat mode. Mouse and Keyboard has
//! the same switch over its Bindings tab: each set has its keys too, and
//! what they do in its mode (`PadSet::keys`).
//!
//! A set shows the game's own controls but those it leaves out, and the
//! controls of its own mods. A mod's controls that belong to no set (a mod
//! with no combat mode and no `[controls]`) show in every set while a game
//! is played. Without any set (the game has told the menu none), a combat
//! mode's controls show while its mode is on, as the bus says.

use crate::intent::Intent;
use crate::paint::ControlState;
use crate::strings;
use crate::vm::{KeyRow, PadSet, ViewModel};

/// The start of a mod's controller binding's settings name
/// (`modpad.<mod id>.<input id>`).
pub const MOD_PAD: &str = "modpad.";
/// The start of a mod's key's settings name (`modkey.<mod id>.<input id>`).
const MOD_KEY: &str = "modkey.";

/// The set the menu shows: the one picked on its switch, else the one in
/// force, else the first. None while the game has told it none.
pub fn shown(vm: &ViewModel) -> Option<&PadSet> {
    let find = |id: &str| vm.pad_sets.iter().find(|set| set.id == id);
    find(&vm.pad_set_view)
        .or_else(|| find(&vm.pad_set))
        .or_else(|| vm.pad_sets.first())
}

/// Whether the set shown (`shown`) has the row `row`, of the game's own
/// actions or of a mod's (a mod's heading, with no action, always).
pub fn shows(vm: &ViewModel, row: &KeyRow) -> bool {
    if row.action.is_empty() {
        return true;
    }
    let Some(rest) = row.action.strip_prefix(MOD_PAD) else {
        // The chord modifier wherever a control of the set's needs it.
        if row.action == super::key_mapping::PAD_MODIFIER {
            return !leaves_out(vm, &row.action)
                || (vm.pad_keys.iter()).any(|own| {
                    own.action.starts_with(MOD_PAD) && own.key.contains('+') && shows(vm, own)
                });
        }
        return !leaves_out(vm, &row.action);
    };
    let playing = !vm.party.is_empty();
    // The mod's id is all before its input's, and may itself have dots
    // (`author.game.mod.queue_clear`): each way it may end, longest
    // first.
    let ids = || (rest.match_indices('.').rev()).map(|(at, _)| &rest[..at]);
    // A set may leave out a mod's control by name too (Classic's
    // internal actions).
    if shown(vm).is_some_and(|set| set.off.contains(&row.action)) {
        return false;
    }
    let Some(set) = shown(vm) else {
        return ids()
            .find_map(|id| vm.bus.get(&crate::bus::mode_active_key(id)))
            .map_or(playing, |on| on.as_bool());
    };
    let owner =
        ids().find(|id| (vm.pad_sets.iter()).any(|set| set.mods.iter().any(|own| own == id)));
    match owner {
        Some(id) => set.mods.iter().any(|own| own == id),
        None => playing,
    }
}

/// Whether Mouse and Keyboard shows the row `row` in the set shown: all but
/// what a key does nothing for there (`KeySet::off`), and other modes' own.
pub fn shows_key(vm: &ViewModel, row: &KeyRow) -> bool {
    let Some(set) = shown(vm) else {
        return true;
    };
    match row.action.strip_prefix(MOD_KEY) {
        Some(rest) => {
            let of = |set: &PadSet| {
                (set.mods.iter())
                    .any(|id| (rest.strip_prefix(&**id)).is_some_and(|rest| rest.starts_with('.')))
            };
            !set.keys.off.contains(&row.action) && (of(set) || !vm.pad_sets.iter().any(of))
        }
        None => !set.all_off && !set.keys.off.contains(&row.action),
    }
}

/// Whether the row `row` is one of the own controls of the mode of the set
/// shown, on either device.
pub fn of_mode(vm: &ViewModel, row: &KeyRow) -> bool {
    let rest = (row.action.strip_prefix(MOD_PAD)).or_else(|| row.action.strip_prefix(MOD_KEY));
    rest.zip(shown(vm)).is_some_and(|(rest, set)| {
        (set.mods.iter())
            .any(|id| (rest.strip_prefix(&**id)).is_some_and(|rest| rest.starts_with('.')))
    })
}

/// Whether the key of the row `row` is one the mode of the set shown has, so
/// that the action does nothing there: one of its own inputs is on it.
pub fn key_idle(vm: &ViewModel, row: &KeyRow) -> bool {
    !row.key.is_empty()
        && !row.action.starts_with(MOD_KEY)
        && (vm.keys.iter())
            .any(|own| own.action.starts_with(MOD_KEY) && own.key == row.key && shows_key(vm, own))
}

/// What the row `row` of Mouse and Keyboard is named in the set shown
/// (`KeySet::named`).
pub fn key_name<'a>(vm: &'a ViewModel, row: &'a KeyRow) -> &'a str {
    shown(vm)
        .and_then(|set| {
            set.keys
                .named
                .iter()
                .find(|(action, _)| *action == row.action)
        })
        .map_or(&row.label, |(_, name)| name)
}

/// Whether the set shown leaves out the game's own action `action`.
pub fn leaves_out(vm: &ViewModel, action: &str) -> bool {
    shown(vm).is_some_and(|set| set.all_off || set.off.iter().any(|off| off == action))
}

/// Whether the set shown is another than Jedi Academy's.
pub fn apart(vm: &ViewModel) -> bool {
    shown(vm).is_some_and(|set| set.id != vm.pad_sets[0].id)
}

/// `set`'s name without a last part in brackets: "Classic".
pub fn plain_name(set: &PadSet) -> &str {
    match set.name.rsplit_once(" (") {
        Some((name, _)) if !name.is_empty() => name,
        _ => &set.name,
    }
}

fn key_words(vm: &ViewModel, keys: bool, key: &str) -> String {
    super::key_mapping::binding_name(keys, key, vm)
}

/// The binding `key` as words beside a row name it, a pad's buttons for their
/// pictures (`key_mapping::pictured_aside`), more than one with commas.
pub(super) fn aside_keys(vm: &ViewModel, keys: bool, key: &str) -> String {
    if keys {
        key_words(vm, keys, key)
    } else {
        (key.split(','))
            .map(
                |key| match key.strip_suffix(super::key_mapping::HOLD_SUFFIX) {
                    // Before it, not "(hold)" after it, in the aside's own
                    // brackets.
                    Some(clicked) => format!("hold {}", super::key_mapping::pad_token(clicked)),
                    None => super::key_mapping::pad_token(key),
                },
            )
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Whether `rows` have the chord modifier on a button, so that chords work.
fn has_chords(rows: &[KeyRow]) -> bool {
    (rows.iter())
        .find(|row| row.action == super::key_mapping::PAD_MODIFIER)
        .is_some_and(|row| !row.key.is_empty() && !row.key.contains('+'))
}

/// A binding's modifier, its button and whether it is held
/// (`LB+DPadUp:Hold`).
fn taken_apart(key: &str) -> (Option<&str>, &str, bool) {
    let (key, held) = (key.strip_suffix(super::key_mapping::HOLD_SUFFIX))
        .map_or((key, false), |clicked| (clicked, true));
    match key.split_once('+') {
        Some((modifier, button)) => (Some(modifier), button, held),
        None => (None, key, held),
    }
}

/// The button of the binding `key`, and whether it is with the chord
/// modifier: clicked and held alike.
fn clicked(key: &str) -> (bool, &str) {
    let (modifier, button, _) = taken_apart(key);
    (modifier.is_some(), button)
}

/// A button, whether it is with the chord modifier, and whether held there.
type Bound = (bool, String, bool);

/// The buttons among `rows` that the shown set's own mods' inputs are on, where the game's own actions do nothing: Classic's Cancel
/// on B. None in Jedi Academy's, which has no such inputs.
fn claimed(vm: &ViewModel, rows: &[KeyRow]) -> Vec<Bound> {
    if !apart(vm) {
        return Vec::new();
    }
    (rows.iter())
        .filter(|row| row.action.starts_with(MOD_PAD) && shows(vm, row))
        .flat_map(super::key_mapping::row_keys)
        .map(bound_of)
        .collect()
}

fn bound_of(key: &str) -> Bound {
    let (modifier, button, held) = taken_apart(key);
    (modifier.is_some(), button.to_string(), held)
}

/// Whether `key` is on one of the buttons `claimed`.
fn on_claimed(claimed: &[Bound], key: &str) -> bool {
    claimed.contains(&bound_of(key))
}

/// The actions that act on any button at a moment when the mode has nothing to
/// do there: leaving a conversation, which takes the pad whole, and following
/// while the player watches.
const APART: [&str; 3] = ["leave_talk", "follow", "follow_previous"];

/// Which bindings do nothing where they are in a set of controls other than
/// Jedi Academy's, read once for a whole list (`acts`).
pub struct Acts {
    claimed: Vec<Bound>,
}

/// What the set shown has the bindings the Bindings tab shows do
/// (`key_mapping::pad_rows`, a preset's that is looked at too): None in Jedi
/// Academy's, where each acts.
pub fn acts(vm: &ViewModel) -> Option<Acts> {
    apart(vm).then(|| Acts {
        claimed: claimed(vm, super::key_mapping::pad_rows(vm)),
    })
}

impl Acts {
    /// Whether the mode has the button of `action`'s binding `key`, so that
    /// it does nothing there.
    pub fn idle(&self, action: &str, key: &str) -> bool {
        !key.is_empty()
            && !action.starts_with(MOD_PAD)
            && action != super::key_mapping::PAD_MODIFIER
            && !APART.contains(&action)
            && (on_claimed(&self.claimed, key))
    }

    /// Whether the mode has every button of `row`'s action, so that the
    /// action does nothing on any.
    pub fn idle_row(&self, row: &KeyRow) -> bool {
        let keys = super::key_mapping::row_keys(row);
        !keys.is_empty() && keys.iter().all(|key| self.idle(&row.action, key))
    }
}

/// The rows `rows` as the set shown has them act, for the Layout tab's
/// drawing and panel: only the actions it shows (`shows`), and none of the
/// game's own on a button of one of the mode's inputs, where it does nothing,
/// as the pad reads it.
pub fn acting(vm: &ViewModel, rows: Vec<KeyRow>) -> Vec<KeyRow> {
    let claimed = claimed(vm, &rows);
    let idle = |row: &KeyRow| {
        !row.action.is_empty()
            && !row.action.starts_with(MOD_PAD)
            && row.action != super::key_mapping::PAD_MODIFIER
            && !row.key.is_empty()
            && !APART.contains(&row.action.as_str())
            && on_claimed(&claimed, &row.key)
    };
    (rows.into_iter())
        .filter(|row| shows(vm, row) && !idle(row))
        .collect()
}

/// The lines of the buttons that step through what a slot has while its own
/// is held (`PadSet::pick_steps`, up and down), where some slot has a button
/// (`PadSet::picks`), as Jedi Academy's have "LB + face button: Next item".
const PICK_LINES: [&str; 2] = [
    "Attack/slot held: Previous choice",
    "Attack/slot held: Next choice",
];

/// The lines the mode of the set shown adds to `button`'s callout, its rows
/// `rows` (`PadSet::notes`), the button's own first and then those with the
/// chord modifier, named `with`.
pub fn notes(vm: &ViewModel, rows: &[KeyRow], button: &str, with: &str) -> [Vec<String>; 2] {
    let mut lines = [Vec::new(), Vec::new()];
    let Some(set) = shown(vm) else {
        return lines;
    };
    for note in &set.notes {
        let here = match note.on.strip_prefix(crate::vm::PAD_NOTE_ACTION) {
            Some(action) => (rows.iter()).any(|row| {
                row.action == action
                    && super::key_mapping::row_keys(row)
                        .iter()
                        .any(|key| clicked(key) == (false, button) && !taken_apart(key).2)
            }),
            None => note.on == button,
        };
        if here && (!note.chorded || has_chords(rows)) {
            lines[usize::from(note.chorded)].push(note.words.replace("{with}", with));
        }
    }
    // A slot's button, clicked, alone or with the chord modifier.
    let slot = |row: &KeyRow| {
        set.picks.contains(&row.action)
            && (super::key_mapping::row_keys(row).iter())
                .any(|key| !key.is_empty() && !taken_apart(key).2)
    };
    if rows.iter().any(slot) {
        for (step, line) in set.pick_steps.iter().zip(PICK_LINES) {
            let here = rows.iter().any(|row| {
                row.action == *step
                    && (super::key_mapping::row_keys(row).iter())
                        .any(|key| clicked(key) == (false, button) && !taken_apart(key).2)
            });
            if here {
                lines[0].push(line.to_string());
            }
        }
    }
    lines
}

/// Whether the set shown has bindings that act otherwise with a gun, so
/// that the switch to the "Guns" bindings (`key_mapping::GunSwitch`) is
/// offered: Jedi Academy's always; another as it says (`PadSet::guns`), else
/// only where an action it shows has a "Guns" binding other than its own. Classic's, which turns off
/// what the "Guns" bindings change (Aim, Ranged feat, Pistol grip) and
/// whose camera has no shoulder, has none.
pub fn guns(vm: &ViewModel) -> bool {
    let Some(set) = shown(vm).filter(|set| set.id != vm.pad_sets[0].id) else {
        return true;
    };
    !set.all_off
        && set.guns.unwrap_or_else(|| {
            (vm.pad_keys.iter())
                .any(|row| !row.also && shows(vm, row) && super::key_mapping::gun_differs(row))
        })
}

/// What the set shown calls the bindings with any weapon and those with a gun
/// (`PadSet::weapons`): "Any weapon" and "Guns" where it does not say.
pub fn weapon_words(vm: &ViewModel) -> [String; 2] {
    use super::key_mapping::{ALL_WEAPONS, WITH_GUNS};
    let own = shown(vm).map(|set| &set.weapons);
    [ALL_WEAPONS, WITH_GUNS].map(|usual| {
        let at = usize::from(usual == WITH_GUNS);
        (own.map(|own| own[at].as_str()))
            .filter(|own| !own.is_empty())
            .unwrap_or(usual)
            .to_string()
    })
}

/// Names with their shorter wordings, longest first (`PadSet::shorter`).
pub type Shorter = [(String, Vec<String>)];

/// What a mode's Default preset and its Custom bindings are named after its set
/// with (`key_mapping::preset_title`): "Starship Default".
pub const NAMED_AFTER: [&str; 2] = [
    super::key_mapping::PAD_PRESETS[0].1,
    super::key_mapping::CUSTOM_SHORT,
];

/// The shorter wordings of the names of the set shown.
pub fn shorter(vm: &ViewModel) -> &Shorter {
    shown(vm).map_or(&[], |set| &set.shorter)
}

/// What may stand before a name in a line, and what after it, so that no part
/// of another name is taken for one.
const BEFORE_NAME: [&str; 6] = ["(", ": ", " is ", " as ", " on ", "under "];
const AFTER_NAME: [&str; 6] = [")", ":", ",", ".", " (", " |"];

/// `line` with every name of `shorter` in it in its shorter wordings, a step at
/// a time, longest first: "LB: Raise shields" as "LB: Shields". None where it
/// has no such name.
pub fn forms(shorter: &Shorter, line: &str) -> Vec<String> {
    let steps = shorter.iter().map(|(_, forms)| forms.len()).max();
    let mut found: Vec<String> = Vec::new();
    for step in 1..=steps.unwrap_or(0) {
        let words = reworded(shorter, line, step);
        if words != line && found.last() != Some(&words) {
            found.push(words);
        }
    }
    found
}

/// `line` with each name in its `step`th shorter wording (from 1), or its
/// shortest.
fn reworded(shorter: &Shorter, line: &str, step: usize) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(letter) = rest.chars().next() {
        let before = &line[..line.len() - rest.len()];
        let starts = before.is_empty() || BEFORE_NAME.iter().any(|end| before.ends_with(end));
        // The longest name there, as it is or in small letters ("same as
        // pilot").
        let named = (shorter.iter())
            .filter(|_| starts)
            .filter_map(|(name, forms)| {
                let form = forms.get(step - 1).or(forms.last())?;
                let small = name.to_lowercase();
                let (name, form) = if rest.starts_with(name.as_str()) {
                    (name.clone(), form.clone())
                } else {
                    (small, form.to_lowercase())
                };
                let after = rest.strip_prefix(name.as_str())?;
                (after.is_empty() || AFTER_NAME.iter().any(|next| after.starts_with(next)))
                    .then_some((after, form))
            })
            .min_by_key(|(after, _)| after.len());
        if let Some((after, form)) = named {
            out.push_str(&form);
            rest = after;
        } else {
            out.push(letter);
            rest = &rest[letter.len_utf8()..];
        }
    }
    out
}

/// `forms` of a line in the game's letters, as the lists have their rows'.
pub fn row_forms(shorter: &Shorter, line: &[u8]) -> Vec<Vec<u8>> {
    if shorter.is_empty() {
        return Vec::new();
    }
    (forms(shorter, &fmt_odyssey::code_page(line)).iter())
        .map(|words| strings::bytes(words))
        .collect()
}

/// Each of `lines` (longest first) followed by its `row_forms`.
pub fn with_forms(shorter: &Shorter, lines: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    (lines.into_iter())
        .flat_map(|line| {
            let forms = row_forms(shorter, &line);
            std::iter::once(line).chain(forms)
        })
        .collect()
}

/// The switch's box, at the right end of the menu's title bar.
pub const BOX: &str = "LST_PAD_SET_BOX";
/// The switch's dropdown of the sets.
pub const DROP: &str = "LST_PAD_SETS";
/// The fill under the dropdown.
pub const FILL: &str = "LBL_PAD_SETS_FILL";
/// The switch's parts, as a dropdown's (`section_filter::Parts`).
pub const PARTS: super::section_filter::Parts = super::section_filter::Parts {
    boxed: BOX,
    drop: DROP,
    fill: FILL,
    foot: super::section_filter::FOOT_ROOM,
};
/// The pad's button for the switch (the right stick's click): it opens and
/// closes its dropdown.
pub const BUTTON: &str = "RightThumb";
/// `BUTTON` as the game sends it pressed (`key_mapping::PAD_RAW`).
pub const DOWN: &str = "Pad:RightThumb";
/// What the switch's box says while its dropdown is open.
pub const LIST_HINT: &str = "Controls for";
/// The hint of the right stick's click, which opens the switch's dropdown.
pub const OPEN_HINT: &str = "Change controls";
/// Before the set's name in the switch's box ("Mode: Jedi Academy").
pub const MODE_LABEL: &str = "Mode: ";
/// Layout pixels the box keeps at each end, round its words, inside its
/// rounded frame.
const BOX_ROOM: i32 = 14;
/// The height of the box's row, as a part of the title bar's: the other
/// dropdowns' boxes' (26) to the bar's (34) at 1280x720.
const BOX_ROW: (i32, i32) = (26, 34);

/// The switch of sets of controls at the right end of the menu's title bar
/// (`BOX`), on the Layout tab and the Bindings tab alike: there only while
/// there are two sets or more. It names the set shown, and a click or the
/// right stick's click (`BUTTON`) opens a dropdown of them all (`DROP`),
/// whose row picks its set. It changes only what the menu shows (`PAD_SET_VIEW`), never the combat
/// mode.
#[derive(Debug, Clone, Default)]
pub struct SetSwitch {
    /// On Mouse and Keyboard (`of_keys`).
    keys: bool,
    /// The dropdown of the sets.
    pub drop: super::section_filter::Dropdown,
    /// The sets' names as last seen (`sync`), for placing the box.
    names: Vec<String>,
    /// Each one's shorter wordings (`PadSet::shorter`).
    forms: Vec<Vec<String>>,
    /// The box's words as last seen ("Mode: Jedi Academy").
    words: String,
    /// The box's words as they fit beside the bar's title (`fit`).
    fitted: String,
    /// The names, words and opening the box was placed for (`fit`).
    placed: (Vec<String>, String, bool),
    /// The other dropdowns' boxes' height, one row (`fit`), whose band
    /// across their middle the box shows (`paint::Look::band_of`).
    row: i32,
}

impl SetSwitch {
    /// The switch on Mouse and Keyboard, whose title is another.
    pub fn of_keys() -> SetSwitch {
        SetSwitch {
            keys: true,
            ..SetSwitch::default()
        }
    }

    /// The sets' names, seen each frame (`Screen::window`).
    pub fn sync(&mut self, vm: &ViewModel) {
        self.words = shown(vm).map_or_else(String::new, |set| format!("{MODE_LABEL}{}", set.name));
        let names: Vec<String> = vm.pad_sets.iter().map(|set| set.name.clone()).collect();
        self.forms = (vm.pad_sets.iter())
            .map(|set| forms(&set.shorter, &set.name))
            .collect();
        if names != self.names {
            self.names = names;
            if self.names.len() < 2 {
                self.drop.close();
            }
        }
    }

    /// Whether the box must be placed again: the sets, the set shown or
    /// the dropdown's opening changed.
    pub fn reshapes(&self) -> bool {
        self.placed != (self.names.clone(), self.words.clone(), self.drop.open)
    }

    /// The switch's controls, made from the list `template` (its rows'
    /// look): the box just over the title bar, whose fill would dim its
    /// button's picture, in the rounded frame `frame` as the other dropdowns'
    /// boxes are; the dropdown last, over it all.
    pub fn add(
        gui: &mut fmt_odyssey::gui::Gui,
        template: &str,
        frame: Option<fmt_odyssey::gui::Border>,
    ) {
        let Some(list) = gui.find(template).cloned() else {
            return;
        };
        let [mut boxed, fill, drop] = super::section_filter::make(&list, PARTS, [0, 0, 100], 1);
        boxed.border = frame;
        let over = (gui.controls.iter())
            .position(|control| control.tag == "LBL_TITLE")
            .map_or(0, |title| title + 1);
        gui.controls.insert(over, boxed);
        gui.controls.extend([fill, drop]);
    }

    /// Places the box at the right end of the title bar (`LBL_TITLE`), as
    /// wide as the longest of the modes' words, so that it keeps its size as the
    /// mode changes, and the dropdown under it, as wide as the longest name, as
    /// deep as the window has room for. While the dropdown is open the box is as
    /// wide as it, so that they read as one piece.
    pub fn fit(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        self.placed = (self.names.clone(), self.words.clone(), self.drop.open);
        let Some(title) = gui.find("LBL_TITLE").map(|title| title.extent) else {
            return;
        };
        let Some(mut proto) = gui.find(BOX).and_then(|boxed| boxed.proto.clone()) else {
            return;
        };
        // By the title bar, not the list it is made from, whose rows are not
        // as tall on both tabs: it stands alike on them.
        let row = title.height * BOX_ROW.0 / BOX_ROW.1;
        proto.extent.height = row;
        self.row = row;
        let mut wide = |words: &str| {
            crate::paint::row_wide(textures, source, &proto, &strings::bytes(words), &[])
                .unwrap_or(0.0)
        };
        let widest = (self.names.iter())
            .map(|name| wide(name))
            .fold(0.0_f32, f32::max);
        // Its words clear of the bar's own in its middle: whole, else
        // without a last part in brackets, else without what names it, else
        // cut. Each mode's by itself, so that a mod's long name shortens no other.
        let title_wide = wide(if self.keys {
            strings::KEYBOARD_AND_MOUSE
        } else {
            super::pad_menu::TITLE
        }) as i32;
        let clear = title.left + (title.width + title_wide) / 2 + BOX_ROOM;
        let right = title.left + title.width;
        let badge = row as f32 * super::section_filter::BADGE_ROOM;
        let room = (right - clear - 2 * BOX_ROOM) as f32 - badge;
        let short = |name: &str| match name.rsplit_once(" (") {
            Some((short, _)) if !short.is_empty() => short.to_string(),
            _ => name.to_string(),
        };
        let named: Vec<(&String, &Vec<String>)> = self.names.iter().zip(&self.forms).collect();
        // A mod's own shorter names after its whole one, each with "Mode: "
        // first, then without.
        let all_forms = |name: &str| {
            let own = (named.iter())
                .find(|(of, _)| *of == name)
                .map_or(&[][..], |(_, forms)| forms.as_slice());
            let plain: Vec<String> = std::iter::once(name.to_string())
                .chain(std::iter::once(short(name)))
                .chain(own.iter().cloned())
                .collect();
            let labelled = plain.iter().map(|words| format!("{MODE_LABEL}{words}"));
            labelled.chain(plain.iter().cloned()).collect::<Vec<_>>()
        };
        let mut fitting = |name: &str| {
            let words = all_forms(name);
            let words = (words.iter().find(|words| wide(words) <= room))
                .or(words.last())
                .cloned()
                .unwrap_or_else(String::new);
            (wide(&words), words)
        };
        let own = (self.names.iter())
            .map(|name| fitting(name).0)
            .fold(0.0_f32, f32::max)
            .min(room)
            .max(0.0);
        let name = (self.words.strip_prefix(MODE_LABEL)).unwrap_or(&self.words);
        self.fitted = fitting(name).1;
        if wide(&self.fitted) > room {
            let mut cut = self.fitted.clone();
            while !cut.is_empty() && wide(&format!("{cut}...")) > room {
                cut.pop();
            }
            self.fitted = format!("{}...", cut.trim_end());
        }
        let heading = wide(LIST_HINT);
        let width = |words: f32| (words + badge).ceil() as i32 + 2 * BOX_ROOM;
        // Its rounded right end on the title bar's own. The dropdown's rows
        // have no arrow nor button.
        let mut drop_left = right - (widest.ceil() as i32 + 2 * BOX_ROOM);
        let box_left = if self.drop.open {
            drop_left = drop_left.min(right - width(heading));
            drop_left
        } else {
            right - width(own)
        };
        let (box_left, drop_left) = (box_left.max(title.left), drop_left.max(title.left));
        // The box as tall as the title bar, over it; its words in its middle.
        let words_top = title.top + (title.height - row) / 2;
        for control in &mut gui.controls {
            if [BOX, DROP, FILL].contains(&control.tag.as_str()) {
                let tall = if control.tag == BOX {
                    title.height
                } else {
                    control.extent.height
                };
                let top = if control.tag == BOX {
                    title.top
                } else {
                    title.top + title.height
                };
                let row_top = if control.tag == BOX { words_top } else { top };
                let left = if control.tag == BOX {
                    box_left
                } else {
                    drop_left
                };
                control.extent.left = left;
                control.extent.top = top;
                control.extent.width = right - left;
                control.extent.height = tall;
                if let Some(proto) = control.proto.as_deref_mut() {
                    if control.tag == BOX {
                        proto.extent.height = row;
                    }
                    // The rows' words in line with the box's.
                    let inset = BOX_ROOM;
                    proto.extent.left = left + inset;
                    proto.extent.top = row_top;
                    proto.extent.width = right - left - 2 * inset;
                }
                if let Some(bar) = control.scrollbar.as_deref_mut() {
                    bar.extent.left = right - bar.extent.width;
                    bar.extent.top = top;
                }
            }
        }
        let bottom = (gui.controls.iter())
            .map(|control| control.extent.top + control.extent.height)
            .max()
            .unwrap_or(title.top + title.height + row);
        super::section_filter::fit_drop(gui, PARTS, self.names.len(), bottom);
        // Drawn last, over the page's own boxes, which a list of three modes
        // reaches down to.
        for tag in [FILL, DROP] {
            if let Some(at) = gui.controls.iter().position(|control| control.tag == tag) {
                let control = gui.controls.remove(at);
                gui.controls.push(control);
            }
        }
    }

    /// `quads`, a page's own, without those the open dropdown covers, which
    /// would show over it.
    pub fn uncovered(
        &self,
        gui: &fmt_odyssey::gui::Gui,
        mut quads: Vec<crate::draw::Quad>,
    ) -> Vec<crate::draw::Quad> {
        if self.drop.open
            && let Some(over) = gui.find(FILL).map(|fill| fill.extent)
        {
            let [l, t, w, h] = [over.left, over.top, over.width, over.height].map(|at| at as f32);
            quads.retain(|quad| {
                let [x, y, wide, tall] = quad.rect;
                x >= l + w || x + wide <= l || y >= t + h || y + tall <= t
            });
        }
        quads
    }

    /// The switch's controls' states; None for any other control. The right
    /// stick's picture shows only where its click works the switch (`works`):
    /// not under the Layout tab's panel.
    pub fn state(&self, tag: &str, vm: &ViewModel, works: bool) -> Option<ControlState> {
        if ![BOX, DROP, FILL].contains(&tag) {
            return None;
        }
        if vm.pad_sets.len() < 2 {
            return Some(ControlState {
                hidden: true,
                ..ControlState::default()
            });
        }
        let shown_id = shown(vm).map_or_else(String::new, |set| set.id.clone());
        let badge = (vm.pad_playing && works).then_some(BUTTON);
        Some(match tag {
            BOX => {
                // As it fits the bar, once placed for these words.
                let whole =
                    shown(vm).map_or_else(String::new, |set| format!("{MODE_LABEL}{}", set.name));
                let words = if self.placed.1 == whole && !self.fitted.is_empty() {
                    &self.fitted
                } else {
                    &whole
                };
                let mut state = super::section_filter::box_state(strings::bytes(words), badge, vm);
                if self.drop.open {
                    super::section_filter::heading_box(&mut state, LIST_HINT);
                } else {
                    // As the other dropdowns' boxes look, one row tall.
                    state.look.band_of = self.row as f32;
                }
                self.drop.backed_box(state)
            }
            FILL => self.drop.fill_state(),
            _ => self.drop.drop_state(
                (vm.pad_sets.iter())
                    .map(|set| crate::paint::Row {
                        text: strings::bytes(&set.name),
                        tint: (set.id != shown_id).then(|| super::key_mapping::dim_tint(vm)),
                        ..crate::paint::Row::default()
                    })
                    .collect(),
            ),
        })
    }

    /// The set `set` shown, as the switch's pick (`PAD_SET_VIEW`), with its
    /// bindings, or those in force where it has none of its own
    /// (`PadSet::binds`).
    fn choose(set: &PadSet, vm: &ViewModel, out: &mut Vec<Intent>) {
        use super::key_mapping::{PAD_SET_LIVE, PAD_SET_VIEW};
        let live = if set.binds { &set.id } else { &vm.pad_set };
        out.push(Intent::Setting(PAD_SET_VIEW.into(), set.id.clone()));
        out.push(Intent::Setting(PAD_SET_LIVE.into(), live.clone()));
    }

    /// The switch worked, by a click on its box or the right stick's click:
    /// its dropdown opens or closes.
    pub fn work(&mut self, vm: &ViewModel) -> bool {
        match vm.pad_sets.len() {
            0 | 1 => false,
            _ => {
                let at = (vm.pad_sets.iter())
                    .position(|set| Some(set.id.as_str()) == shown(vm).map(|set| set.id.as_str()));
                self.drop.toggle(at.or(Some(0)));
                true
            }
        }
    }

    /// A row of the switch's controls picked (`Screen::row`): true when it
    /// was one of them.
    pub fn row(&mut self, list: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        match list {
            BOX => {
                self.work(vm);
                true
            }
            DROP => {
                if let Some(set) = vm.pad_sets.get(index) {
                    Self::choose(set, vm, out);
                }
                self.drop.close();
                true
            }
            _ => false,
        }
    }

    /// A click outside the open dropdown closes it (`Screen::pointer`):
    /// true when it did.
    pub fn pointer(&mut self, pointer: &crate::screen::Pointer<'_>) -> bool {
        pointer.press
            && pointer.under != Some(BOX)
            && self.drop.outside(PARTS, pointer.under)
            && self.drop.close()
    }

    /// The hint of the right stick's click: None with fewer than two
    /// sets, or the dropdown open.
    pub fn hint(&self, vm: &ViewModel) -> Option<String> {
        if self.drop.open {
            return None;
        }
        match vm.pad_sets.len() {
            0 | 1 => None,
            _ => Some(OPEN_HINT.to_string()),
        }
    }

    /// The dropdown's arrow in its box, and its outline while open.
    pub fn quads(
        &self,
        gui: &fmt_odyssey::gui::Gui,
        vm: &ViewModel,
        painter: &crate::paint::Painter,
    ) -> Vec<crate::draw::Quad> {
        if vm.pad_sets.len() < 2 {
            return Vec::new();
        }
        let Some(proto) = gui.find(BOX).and_then(|boxed| boxed.proto.as_deref()) else {
            return Vec::new();
        };
        let colour = super::section_filter::words_colour(proto, painter);
        let mut quads =
            super::section_filter::drop_arrow(proto, self.drop.open, vm.pad_playing, colour);
        if self.drop.open {
            quads.extend(super::section_filter::drop_outline(gui, PARTS, colour));
        }
        quads
    }
}
