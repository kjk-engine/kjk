//! The controller menu's boxes about bindings that are saved nowhere,
//! edits not saved, and a preset saved and not applied (`pad_menu`).
//!
//! The controller's bindings are unsaved while they match no preset and
//! are not as they were when the menu opened, or were last saved or
//! applied (`ViewModel::pad_unsaved`). Editing the Bindings list makes
//! them so only where they match no preset already (the modified page).
//! Editing a button on the Layout tab, or a binding on the Bindings tab
//! where the bindings match a preset, never does: that edits the preset's
//! own copy, which waits for Save (`pad_presets`, `key_mapping::pad_changes`,
//! `ViewModel::pad_pending`).
//!
//! `SaveAs` is the one box for all of it, "Save your changes?". It has a
//! row for each of the custom presets' slots, an empty one marked so. An
//! empty slot takes the bindings at once, and a saved one once the player
//! agrees (`pad_presets::Confirm`). After the slots comes one more row
//! that goes on without a save, where there is something to go on with
//! (`Then`), and under the list Cancel, which stays. The box opens:
//!
//! - opened as `leave` (`Then::Leave`), which nothing in the menu does
//!   now that the Bindings tab has no OK. Its last row is "Use without
//!   saving as preset", which leaves with the bindings as they are;
//! - when the menu is left with unsaved bindings by Back (on the Bindings
//!   tab once nothing was changed on its list since it opened). After
//!   "Use without saving as preset" comes "Discard changes", which puts
//!   back the bindings the menu opened with, or last saved or applied,
//!   and leaves;
//! - when a preset is applied over bindings that match none. Its last row
//!   is "Discard and apply";
//! - from the Layout tab's modified page, by its Save button, and before
//!   a button of another preset's drawing is edited. It has the slots
//!   alone then;
//! - by Save to a custom preset on a built-in preset's page with edits,
//!   and by that answer of `Ask`. It saves the edits
//!   (`PAD_PENDING_SAVE`), and after the question leaves or steps.
//!
//! The cursor starts on the first empty slot, where a save replaces
//! nothing. With every slot taken it starts on the row that saves
//! nothing, so that a quick press never replaces a preset.
//!
//! The pad and the keys go round the box: Down on Cancel goes to the first
//! slot, and Up on the first slot to Cancel (`list_entry`). A question
//! with two answers (Yes and No) stops at its ends instead, so that the
//! lit answer is never in doubt.
//!
//! `Ask` is the question asked on leaving the menu by any way, and on a
//! step to another preset with edits not saved:
//!
//! - "You have unsaved changes to Custom #2. Save them?" (`PENDING`),
//!   with Save and apply, Save and Discard changes for a custom preset not
//!   in use, Save and Discard changes for one in use, Save to a custom
//!   preset (`SaveAs`) and Discard changes for a built-in one;
//! - "You changed Custom #2 but didn't apply it. Apply it now?"
//!   (`UNAPPLIED`), when no edit waits and a custom preset was saved and
//!   is not in use, with Apply and leave and Leave without applying.
//!
//! Each has Cancel, where the focus starts, and does not wrap round. The
//! box about unsaved bindings goes first: where it shows, neither is
//! asked, so that two boxes never follow each other (`leaving`).
//!
//! Switching between the menu's tabs asks nothing, and neither does a
//! step to another preset's page on the Layout tab without edits, which
//! only shows it.

use fmt_odyssey::gui::{Control, Gui};

use super::key_mapping::{
    PAD_CUSTOM_MAX, PAD_PENDING_DISCARD, PAD_PENDING_SAVE, PAD_PRESET, PAD_PRESET_SAVE,
    custom_free, custom_name, custom_saved, slot_title,
};
use crate::intent::Intent;
use crate::paint::{ControlState, ListView, Row};
use crate::screen::{ListMode, Screen, ScreenId};
use crate::strings;
use crate::vm::ViewModel;

/// The box's name (`screens::open`).
pub const SAVE_AS: &str = "pad_save_as";

/// The settings that note the controller's bindings as the ones Discard
/// goes back to, and that put those back. Their values are not read. The
/// game notes them too whenever a preset is saved or applied.
pub const PAD_SNAPSHOT: &str = "pad.preset_snapshot";
pub const PAD_RESTORE: &str = "pad.preset_restore";

pub const TITLE: &str = "Save your changes?";
/// Its heading while every slot holds a preset: a save goes over one.
pub const FULL_TITLE: &str = "All custom slots are full. Save over a preset?";
pub const USE: &str = "Use without saving as preset";
pub const DISCARD_APPLY: &str = "Discard and apply";
pub const DISCARD: &str = "Discard changes";

/// The intent that notes the bindings the controller menu opens with.
pub fn snapshot() -> Intent {
    Intent::Setting(PAD_SNAPSHOT.into(), String::new())
}

/// Asks about the unsaved bindings before the controller menu is left by
/// Back, which may also discard them.
pub fn back(out: &mut Vec<Intent>) {
    out.push(Intent::OpenFor(SAVE_AS, Then::Back.word()));
}

/// What goes on once the box has closed, after a save or by its row that
/// saves nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Then {
    /// Nothing. The box has no row that saves nothing.
    Nothing,
    /// The controller menu closes.
    Leave,
    /// The controller menu closes, left by Back: the box can also discard
    /// the changes.
    Back,
    /// The preset of this settings name is applied.
    Apply(String),
    /// The box saves the Layout tab's edits not yet saved, not the
    /// bindings in use (`key_mapping::PAD_PENDING_SAVE`), and nothing more.
    Pending,
    /// As `Pending`, and the controller menu closes.
    PendingLeave,
}

const LEAVE_WORD: &str = "leave";
const BACK_WORD: &str = "back";
const APPLY_WORD: &str = "apply:";
const PENDING_WORD: &str = "pending";
const PENDING_LEAVE_WORD: &str = "pending_leave";

impl Then {
    /// As the box is opened for it.
    pub fn word(&self) -> String {
        match self {
            Then::Nothing => String::new(),
            Then::Leave => LEAVE_WORD.into(),
            Then::Back => BACK_WORD.into(),
            Then::Apply(preset) => format!("{APPLY_WORD}{preset}"),
            Then::Pending => PENDING_WORD.into(),
            Then::PendingLeave => PENDING_LEAVE_WORD.into(),
        }
    }

    pub fn read(word: &str) -> Then {
        match word {
            LEAVE_WORD => Then::Leave,
            BACK_WORD => Then::Back,
            PENDING_WORD => Then::Pending,
            PENDING_LEAVE_WORD => Then::PendingLeave,
            _ => match word.strip_prefix(APPLY_WORD) {
                Some(preset) => Then::Apply(preset.to_string()),
                None => Then::Nothing,
            },
        }
    }

    /// What it does once the box has closed.
    fn go(&self, out: &mut Vec<Intent>) {
        match self {
            Then::Nothing | Then::Pending => {}
            Then::Leave | Then::Back | Then::PendingLeave => out.push(Intent::Close),
            Then::Apply(preset) => out.push(Intent::Setting(PAD_PRESET.into(), preset.clone())),
        }
    }

    /// The words of the box's rows after the slots, which save nothing.
    fn unsaved(&self) -> &'static [&'static str] {
        match self {
            Then::Nothing | Then::Pending | Then::PendingLeave => &[],
            Then::Leave => &[USE],
            Then::Back => &[USE, DISCARD],
            Then::Apply(_) => &[DISCARD_APPLY],
        }
    }
}

/// What follows a save into the preset `preset` from `SaveAs`, which is
/// the top screen once the question about a saved preset has closed: the
/// save (of the bindings in use, or of the edits not yet saved), the box
/// closed, and what was going on (`then`).
pub fn saved(preset: &str, then: &Then, out: &mut Vec<Intent>) {
    let save = if matches!(then, Then::Pending | Then::PendingLeave) {
        PAD_PENDING_SAVE
    } else {
        PAD_PRESET_SAVE
    };
    out.push(Intent::Setting(save.into(), preset.to_string()));
    // Edits saved into a slot are applied: both tabs show that preset.
    if save == PAD_PENDING_SAVE {
        out.push(Intent::Setting(PAD_PRESET.into(), preset.to_string()));
    }
    out.push(Intent::Close);
    then.go(out);
}

fn words(words: &str) -> ControlState {
    ControlState {
        text: Some(strings::bytes(words)),
        ..ControlState::default()
    }
}

/// Where the box's rows are.
const LIST: &str = "LB_MESSAGE";
/// The box's Cancel, under its rows.
const CANCEL: &str = "BTN_CANCEL";
/// Layout pixels the box grows by for each row after the first.
const ROW_GROW: i32 = 18;

/// "Save your changes?": a row for each custom preset's slot, the row
/// that saves nothing where there is one, and Cancel.
pub struct SaveAs {
    then: Then,
    /// Its heading (`TITLE`, or `FULL_TITLE` with every slot full).
    title: &'static str,
    /// The slots' rows as they read when the box opened, which it is made
    /// tall enough for (`fit_drawn`): a name the player gave a preset may
    /// be longer than a slot's own.
    titles: Vec<String>,
    /// Whether the cursor has been put on the first choice.
    placed: bool,
}

impl SaveAs {
    pub fn new(word: &str, vm: &ViewModel) -> SaveAs {
        SaveAs {
            then: Then::read(word),
            title: if super::key_mapping::custom_free(vm).is_none() {
                FULL_TITLE
            } else {
                TITLE
            },
            titles: (1..=PAD_CUSTOM_MAX)
                .map(|number| slot_title(vm, number))
                .collect(),
            placed: false,
        }
    }

    /// The list's rows after its heading: the slots, and the row that
    /// saves nothing.
    fn rows(&self) -> usize {
        PAD_CUSTOM_MAX + self.then.unsaved().len()
    }
}

impl Screen for SaveAs {
    fn id(&self) -> ScreenId {
        ScreenId(SAVE_AS)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn list_mode(&self, _: &str) -> ListMode {
        ListMode::Instant
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            LIST => {
                let heading = Row {
                    text: strings::bytes(self.title),
                    section: true,
                    underline: true,
                    ..Row::default()
                };
                // The menus' colour, which a skin recolours, until the
                // row has the focus.
                let row = |words: &str| Row {
                    text: strings::bytes(words),
                    tint: Some(crate::paint::Palette::tsl().base),
                    ..Row::default()
                };
                let slots = (1..=PAD_CUSTOM_MAX).map(|number| row(&slot_title(vm, number)));
                ControlState {
                    list: Some(ListView {
                        rows: std::iter::once(heading)
                            .chain(slots)
                            .chain(self.then.unsaved().iter().map(|words| row(words)))
                            .collect(),
                        fit: true,
                        pick: true,
                        bar_while_scrolls: true,
                        ..ListView::default()
                    }),
                    ..ControlState::default()
                }
            }
            "BTN_OK" => ControlState {
                hidden: true,
                ..ControlState::default()
            },
            CANCEL => words(strings::CANCEL),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        if tag == CANCEL {
            out.push(Intent::Close);
        }
    }

    /// An empty slot takes the bindings at once. A saved preset is asked
    /// about first. The rows after the slots save nothing and go on, and
    /// "Discard changes" first puts back the bindings Discard goes back to
    /// (`PAD_RESTORE`).
    fn row(&mut self, _: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        let number = index;
        if let Some(words) = number
            .checked_sub(PAD_CUSTOM_MAX + 1)
            .and_then(|after| self.then.unsaved().get(after))
        {
            if *words == DISCARD {
                out.push(Intent::Setting(PAD_RESTORE.into(), String::new()));
            }
            out.push(Intent::Close);
            self.then.go(out);
            return;
        }
        if !(1..=PAD_CUSTOM_MAX).contains(&number) {
            return;
        }
        if !custom_saved(vm, number) {
            saved(&custom_name(number), &self.then, out);
        } else {
            out.push(Intent::OpenFor(
                super::pad_presets::CONFIRM,
                super::pad_presets::overwrite_word(number, &self.then),
            ));
        }
    }

    /// The cursor starts on the first empty slot. With none empty it
    /// starts on the row that saves nothing, or on the first slot where
    /// the box has no such row.
    fn cursor_to(&mut self, vm: &ViewModel) -> Option<(&'static str, usize)> {
        if std::mem::replace(&mut self.placed, true) {
            return None;
        }
        // Never on the preset whose edits are saved, with every slot full.
        let edited = (vm.pad_pending.as_ref())
            .and_then(|(preset, _)| super::key_mapping::custom_number(preset));
        let row = custom_free(vm).unwrap_or(if !self.then.unsaved().is_empty() {
            PAD_CUSTOM_MAX + 1
        } else {
            (1..=PAD_CUSTOM_MAX)
                .find(|number| Some(*number) != edited)
                .unwrap_or(1)
        });
        Some((LIST, row))
    }

    /// As tall as its rows where they are drawn: in a small window the
    /// words are larger for the box, and its last row would scroll out of
    /// sight. A slot's row is at least as tall as an empty slot's.
    fn fit_drawn(
        &mut self,
        gui: &mut Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        let rows: Vec<(&str, bool)> = (self.titles.iter())
            .map(|title| (title.as_str(), true))
            .chain(self.then.unsaved().iter().map(|words| (*words, false)))
            .collect();
        fit_box(gui, textures, source, self.title, &rows);
    }

    /// The pad's X does nothing here. The hint bar names A alone, and a
    /// stray X must not save, replace or discard anything.
    fn key(&mut self, key: crate::input::Key, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        key == crate::input::Key::Primary
    }

    fn first_focus(&self) -> Option<&str> {
        Some(LIST)
    }

    /// The focus goes round: Down on the last row to Cancel and on Cancel
    /// to the first slot, Up on the first slot to Cancel and on Cancel to
    /// the last row.
    fn list_entry(&self, from: &str, key: crate::input::Key) -> Option<(&'static str, bool)> {
        use crate::input::Key;
        match (from, key) {
            (LIST, Key::Up | Key::Down) => Some((CANCEL, false)),
            (CANCEL, Key::Down) => Some((LIST, false)),
            (CANCEL, Key::Up) => Some((LIST, true)),
            _ => None,
        }
    }

    fn shape(&self, gui: &mut Gui) {
        shape_box(gui, self.rows());
    }
}

/// A box of choices, made as tall as its heading and its rows where they
/// are drawn (`heading`, `rows`): in a small window the words are larger
/// for the box, and its last row would scroll out of sight. A row marked
/// is at least as tall as an empty slot's.
pub(super) fn fit_box(
    gui: &mut Gui,
    textures: &mut dyn crate::draw::Textures,
    source: crate::skin::Source,
    heading: &str,
    rows: &[(&str, bool)],
) {
    fit_box_lines(gui, textures, source, heading, rows, MOST_LINES);
}

/// `fit_box`, widened before its heading or a row takes more than `most`
/// lines (one, for rows with pictures in their words, which stand on one
/// line).
pub(super) fn fit_box_lines(
    gui: &mut Gui,
    textures: &mut dyn crate::draw::Textures,
    source: crate::skin::Source,
    heading: &str,
    rows: &[(&str, bool)],
    most: usize,
) {
    widen_box(gui, textures, source, heading, rows, most);
    let Some(list) = gui.find(LIST) else {
        return;
    };
    let Some(proto) = list.proto.as_deref() else {
        return;
    };
    // The heading as tall as it is drawn, with the room about its rule.
    let heading_row = Row {
        text: strings::bytes(heading),
        section: true,
        underline: true,
        ..Row::default()
    };
    let mut height = crate::paint::row_tall(textures, source, proto, &heading_row);
    let mut tall =
        |text: &str| crate::paint::row_height(textures, source, proto, true, &strings::bytes(text));
    let empty = tall(&slot_title(&ViewModel::default(), PAD_CUSTOM_MAX));
    for (words, slot) in rows {
        let own = tall(words);
        height += if *slot { own.max(empty) } else { own };
    }
    let count = 1 + rows.len() as i32;
    let down = (proto.extent.top - list.extent.top).max(0);
    let between = list.padding * (count - 1).max(0);
    let short = 2 * down + height + between - list.extent.height;
    if short > 0 {
        super::message::taller(gui, short);
    }
}

/// The most a box of choices widens, of the screen's width, and how far it
/// widens at a time (layout pixels), and the most lines its heading or a
/// row should take.
pub(super) const WIDEST: f32 = 0.8;
const WIDEN_STEP: i32 = 8;
pub(super) const MOST_LINES: usize = 2;

/// A box of choices widened about its middle, before its words wrap
/// to more lines than they need (a long preset's name in a small window):
/// while its heading or a row takes more than `MOST_LINES` lines, up to
/// `WIDEST` of the screen's width. The box is centred on the screen, so
/// the screen is as wide as twice its middle.
fn widen_box(
    gui: &mut Gui,
    textures: &mut dyn crate::draw::Textures,
    source: crate::skin::Source,
    heading: &str,
    rows: &[(&str, bool)],
    most: usize,
) {
    let Some(at) = gui.controls.iter().position(|control| control.tag == LIST) else {
        return;
    };
    let Some(proto) = gui.controls[at].proto.as_deref() else {
        return;
    };
    let Some(font) = proto.text.as_ref().map(|text| text.font.clone()) else {
        return;
    };
    let size = proto.own.text_size.unwrap_or(1.0);
    let Some((_, font)) = crate::paint::font_at(textures, source, &font, size) else {
        return;
    };
    let screen = 2 * gui.extent.left + gui.extent.width;
    let widest = (screen as f32 * WIDEST) as i32;
    let words: Vec<Vec<u8>> = std::iter::once(heading)
        .chain(rows.iter().map(|(words, _)| *words))
        .map(strings::bytes)
        .collect();
    let too_many = |gui: &Gui| {
        let room = (gui.controls[at].proto.as_deref()).map_or(0, |proto| proto.extent.width);
        (words.iter()).any(|words| crate::paint::wrap(&font, words, room as f32).len() > most)
    };
    while too_many(gui) && gui.extent.width + WIDEN_STEP <= widest {
        super::message::wider(gui, at, WIDEN_STEP);
    }
}

/// A box of choices with room for its heading and `rows` rows, with
/// Cancel where the box's first button stands.
pub(super) fn shape_box(gui: &mut Gui, rows: usize) {
    super::message::taller(gui, ROW_GROW * rows as i32);
    // The choice with the focus is lit steadily, as a button is.
    if let Some(proto) = gui
        .controls
        .iter_mut()
        .find(|control| control.tag == LIST)
        .and_then(|list| list.proto.as_deref_mut())
    {
        proto.own.pulse = Some(false);
        if let Some(text) = proto.text.as_mut() {
            text.pulsing = false;
        }
    }
    let first = gui.find("BTN_OK").map(|button| button.extent.top);
    let last = gui.find("BTN_CANCEL").map(|button| button.extent.top);
    if let (Some(first), Some(last)) = (first, last) {
        let step = last - first;
        gui.extent.height -= step;
        gui.extent.top += step / 2;
        for control in &mut gui.controls {
            if control.tag == "BTN_CANCEL" {
                control.extent.top = first;
            }
        }
    }
}

/// The boxes about the Layout tab's edits (`Ask`): the edits not yet
/// saved, and a custom preset saved but not applied.
pub const PENDING: &str = "pad_pending";
pub const UNAPPLIED: &str = "pad_unapplied";

/// The questions, where `{preset}` is the preset's name
/// (`asked_name`).
pub const ASK_PENDING: &str = "You have unsaved changes to {preset}. Save them?";
pub const ASK_UNAPPLIED: &str = "You changed {preset} but didn't apply it. Apply it now?";
/// The answers.
pub const SAVE_APPLY: &str = "Save and apply";
pub const SAVE: &str = "Save";
pub const SAVE_SLOT: &str = "Save to a custom preset";
pub const APPLY_LEAVE: &str = "Apply and leave";
pub const LEAVE_UNAPPLIED: &str = "Leave without applying";

/// What `PENDING` is opened for: the menu is left once it is answered, or
/// the presets screen steps to another page (`pad_presets`).
const LEAVING_WORD: &str = "leave";
const STAYING_WORD: &str = "stay";

/// Asks about the edits not yet saved, before the menu is left
/// (`leaving`) or the Layout tab steps to another page.
pub fn ask_pending(leaving: bool) -> Intent {
    Intent::OpenFor(
        PENDING,
        (if leaving { LEAVING_WORD } else { STAYING_WORD }).into(),
    )
}

/// The name a question gives the preset `preset`: a built-in one's own
/// ("Default"), a custom one's slot's ("Custom #1"), and one the player
/// named by its slot's number and its name, as the delete question names
/// it (`custom preset #1, "Duel"`).
pub fn asked_name(vm: &ViewModel, preset: &str) -> String {
    let Some(number) = super::key_mapping::custom_number(preset) else {
        return super::key_mapping::preset_title(vm, preset).unwrap_or_else(|| preset.into());
    };
    let title = super::key_mapping::custom_title(vm, number);
    if title == super::key_mapping::slot_name(number) {
        title
    } else {
        format!("custom preset #{number}, \"{title}\"")
    }
}

/// What leaving the controller menu asks, once the bindings saved nowhere
/// have been asked about (`SaveAs`, which comes first and alone): the
/// Layout tab's edits not yet saved (`ViewModel::pad_pending`), else a
/// custom preset they were saved into that is not in use
/// (`ViewModel::pad_unapplied`). Of several such presets it asks about
/// the one whose page shows (`shown`), else the one saved last, which it
/// names too. None where there is nothing to ask.
pub fn leaving(vm: &ViewModel, shown: Option<&str>) -> Option<(Intent, Option<String>)> {
    if vm.pad_pending.is_some() {
        return Some((ask_pending(true), None));
    }
    let waiting: Vec<&String> = (vm.pad_unapplied.iter())
        .filter(|preset| {
            super::key_mapping::custom_number(preset).is_some_and(|number| custom_saved(vm, number))
                && !vm.pad_matched.contains(preset)
                && **preset != vm.pad_preset
        })
        .collect();
    let preset = (shown.and_then(|shown| waiting.iter().find(|preset| **preset == shown)))
        .or(waiting.last())?;
    Some((
        Intent::OpenFor(UNAPPLIED, (*preset).clone()),
        Some((*preset).clone()),
    ))
}

/// An answer of `Ask`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// The edits saved into their custom preset, which is applied.
    SaveApply,
    /// The edits saved into their custom preset.
    Save,
    /// The edits saved into a slot the player picks (`SaveAs`), as a
    /// built-in preset is never changed.
    SaveSlot,
    /// A built-in preset's edits saved into the first empty slot, by its
    /// number, which is applied ("Save as Custom #1").
    NewSlot(usize),
    /// A custom preset's edits saved as a new preset ("Save as new"): into
    /// the first empty slot, applied, or with every slot full into one the
    /// player picks (`SaveAs`).
    SaveNew(Option<usize>),
    /// The edits dropped.
    Discard,
    /// The custom preset saved but not applied applied, and the menu left.
    ApplyLeave,
    /// The menu left with the bindings in use as they are.
    LeaveUnapplied,
}

impl Answer {
    fn words(self) -> String {
        match self {
            Answer::NewSlot(_) | Answer::SaveNew(_) => super::pad_presets::SAVE_NEW.to_string(),
            other => other.fixed().to_string(),
        }
    }

    fn fixed(self) -> &'static str {
        match self {
            Answer::NewSlot(_) | Answer::SaveNew(_) => "",
            Answer::SaveApply => SAVE_APPLY,
            Answer::Save => SAVE,
            // A built-in preset's edits with every slot full: "Save as new"
            // opens the save box.
            Answer::SaveSlot => super::pad_presets::SAVE_NEW,
            Answer::Discard => DISCARD,
            Answer::ApplyLeave => APPLY_LEAVE,
            Answer::LeaveUnapplied => LEAVE_UNAPPLIED,
        }
    }
}

/// The boxes about the Layout tab's edits, in the save box's look: the
/// question as the heading, a row for each answer and Cancel under them,
/// which stays where the box was opened. The focus starts on Cancel, so
/// that a quick press changes nothing, and the box does not go round, so
/// that the lit answer is never in doubt.
///
/// - `PENDING`, "You have unsaved changes to Custom #1. Save them?", before
///   the menu is left or the Layout tab steps to another page with the
///   edits not yet saved. A custom preset's edits have Save and apply
///   (where the preset is not in use, so that a save and a leave never
///   ask a second question), Save, and Discard changes. A built-in
///   preset's have Save to a custom preset, which opens the save box
///   (`SaveAs`), and Discard changes. Once answered the menu is left, or
///   the page steps (`pad_presets`).
/// - `UNAPPLIED`, "You changed Custom #1 but didn't apply it. Apply it
///   now?", before the menu is left with a custom preset the edits were
///   saved into that is not in use (`leaving`). Apply and leave applies it
///   and leaves; Leave without applying leaves the bindings in use as they
///   are, the preset saved.
pub struct Ask {
    id: &'static str,
    preset: String,
    question: String,
    answers: Vec<Answer>,
    /// The menu is left once the box is answered.
    leave: bool,
}

impl Ask {
    /// `PENDING` opened for `leave` or `stay`, about the edits not yet
    /// saved; none while there are none.
    pub fn pending(word: &str, vm: &ViewModel) -> Option<Ask> {
        let (preset, _) = vm.pad_pending.as_ref()?;
        let in_use = vm.pad_matched.contains(preset) || vm.pad_preset == *preset;
        // As the tabs' buttons save (`pad_presets::pending_saving`,
        // `save_new`): at most four answers.
        let free = custom_free(vm);
        let answers = match super::key_mapping::custom_number(preset) {
            None => match free {
                Some(number) => vec![Answer::NewSlot(number), Answer::Discard],
                None => vec![Answer::SaveSlot, Answer::Discard],
            },
            Some(_) if in_use => vec![Answer::Save, Answer::SaveNew(free), Answer::Discard],
            Some(_) => vec![
                Answer::SaveApply,
                Answer::Save,
                Answer::SaveNew(free),
                Answer::Discard,
            ],
        };
        Some(Ask {
            id: PENDING,
            preset: preset.clone(),
            question: ASK_PENDING.replace("{preset}", &asked_name(vm, preset)),
            answers,
            leave: word != STAYING_WORD,
        })
    }

    /// Mouse and Keyboard's question as it is left with edits not yet
    /// saved (`key_mapping::DISCARD`): "You have unsaved changes. Save
    /// them?", with Save, which keeps them, and Discard changes, which puts
    /// back `words` (`key_mapping::read_words`), the settings the page had
    /// when it opened or was last saved. Either leaves; Cancel stays.
    pub fn keys(words: &str) -> Ask {
        Ask {
            id: super::key_mapping::DISCARD,
            preset: words.to_string(),
            question: super::key_mapping::KBM_ASK_UNSAVED.to_string(),
            answers: vec![Answer::Save, Answer::Discard],
            leave: true,
        }
    }

    /// `UNAPPLIED`, about the custom preset `preset` (`custom_1`).
    pub fn unapplied(preset: &str, vm: &ViewModel) -> Option<Ask> {
        let number = super::key_mapping::custom_number(preset)?;
        custom_saved(vm, number).then(|| Ask {
            id: UNAPPLIED,
            preset: preset.to_string(),
            question: ASK_UNAPPLIED.replace("{preset}", &asked_name(vm, preset)),
            answers: vec![Answer::ApplyLeave, Answer::LeaveUnapplied],
            leave: true,
        })
    }

    /// The menu closed after the box, where it is left.
    fn then_leave(&self, out: &mut Vec<Intent>) {
        if self.leave {
            out.push(Intent::Close);
        }
    }
}

impl Screen for Ask {
    fn id(&self) -> ScreenId {
        ScreenId(self.id)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn list_mode(&self, _: &str) -> ListMode {
        ListMode::Instant
    }

    fn state(&self, control: &Control, _: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            LIST => {
                let heading = Row {
                    text: strings::bytes(&self.question),
                    section: true,
                    underline: true,
                    ..Row::default()
                };
                let row = |words: &str| Row {
                    text: strings::bytes(words),
                    tint: Some(crate::paint::Palette::tsl().base),
                    ..Row::default()
                };
                ControlState {
                    list: Some(ListView {
                        rows: std::iter::once(heading)
                            .chain(self.answers.iter().map(|answer| row(&answer.words())))
                            .collect(),
                        fit: true,
                        pick: true,
                        bar_while_scrolls: true,
                        ..ListView::default()
                    }),
                    ..ControlState::default()
                }
            }
            "BTN_OK" => ControlState {
                hidden: true,
                ..ControlState::default()
            },
            CANCEL => words(strings::CANCEL),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        if tag == CANCEL {
            out.push(Intent::Close);
        }
    }

    fn row(&mut self, _: &str, index: usize, _: &ViewModel, out: &mut Vec<Intent>) {
        let Some(answer) = index.checked_sub(1).and_then(|at| self.answers.get(at)) else {
            return;
        };
        // Mouse and Keyboard's: its edits kept, or put back.
        if self.id == super::key_mapping::DISCARD {
            match answer {
                Answer::Save => {
                    out.push(Intent::Setting(
                        super::key_mapping::KEYS_SAVED.into(),
                        String::new(),
                    ));
                }
                Answer::Discard => out.extend(super::key_mapping::restored(
                    &super::key_mapping::read_words(&self.preset),
                )),
                _ => {}
            }
            out.push(Intent::Close);
            self.then_leave(out);
            return;
        }
        let preset = self.preset.clone();
        match answer {
            Answer::SaveApply => {
                out.push(Intent::Setting(PAD_PENDING_SAVE.into(), preset.clone()));
                out.push(Intent::Setting(PAD_PRESET.into(), preset));
            }
            Answer::Save => out.push(Intent::Setting(PAD_PENDING_SAVE.into(), preset)),
            Answer::NewSlot(number) | Answer::SaveNew(Some(number)) => {
                super::pad_presets::save_new_slot(*number, out);
            }
            Answer::SaveSlot | Answer::SaveNew(None) => {
                let then = if self.leave {
                    Then::PendingLeave
                } else {
                    Then::Pending
                };
                out.push(Intent::Close);
                out.push(Intent::OpenFor(SAVE_AS, then.word()));
                return;
            }
            Answer::Discard => {
                out.push(Intent::Setting(PAD_PENDING_DISCARD.into(), String::new()));
            }
            Answer::ApplyLeave => out.push(Intent::Setting(PAD_PRESET.into(), preset)),
            Answer::LeaveUnapplied => {}
        }
        out.push(Intent::Close);
        self.then_leave(out);
    }

    fn fit_drawn(
        &mut self,
        gui: &mut Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        let words: Vec<String> = self.answers.iter().map(|answer| answer.words()).collect();
        let rows: Vec<(&str, bool)> = words.iter().map(|words| (words.as_str(), false)).collect();
        fit_box(gui, textures, source, &self.question, &rows);
    }

    /// The pad's X does nothing here, as on the save box.
    fn key(&mut self, key: crate::input::Key, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        key == crate::input::Key::Primary
    }

    /// Cancel first, which changes nothing.
    fn first_focus(&self) -> Option<&str> {
        Some(CANCEL)
    }

    /// Down on the last answer goes to Cancel and Up on Cancel to the last
    /// answer. The ends stay where they are: Up on the first answer, Down
    /// on Cancel.
    fn list_entry(&self, from: &str, key: crate::input::Key) -> Option<(&'static str, bool)> {
        use crate::input::Key;
        match (from, key) {
            (LIST, Key::Down) => Some((CANCEL, false)),
            (LIST, Key::Up) => Some((LIST, false)),
            (CANCEL, Key::Up) => Some((LIST, true)),
            (CANCEL, Key::Down) => Some((CANCEL, false)),
            _ => None,
        }
    }

    fn shape(&self, gui: &mut Gui) {
        shape_box(gui, self.answers.len());
    }
}
