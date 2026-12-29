//! The controller menu's boxes of choices (`pad_menu`).
//!
//! Every edit on the menu's tabs changes the bindings in use at once, and
//! nothing waits for a save: leaving the menu asks nothing, and nor does
//! applying another preset, which keeps the Custom bindings aside on
//! their page (`pad_presets`).
//!
//! `ReplaceYours` asks before an edit would replace Custom bindings kept
//! aside. The box's fitting (`fit_box`, `widen_box`, `shape_box`) is
//! shared with the other boxes of choices (`bind_more`,
//! `pad_presets::Confirm`).
//!
//! The pad and the keys go round a box: Down on Cancel goes to the first
//! row, and Up on the first row to Cancel (`list_entry`). A question
//! with two answers (Yes and No) stops at its ends instead, so that the
//! lit answer is never in doubt.

use fmt_odyssey::gui::{Control, Gui};

use super::key_mapping::{
    PAD_CUSTOM_MAX, PAD_PRESET, PAD_YOURS_DROP, PAD_YOURS_SAVE, custom_free, custom_name,
    slot_title,
};
use crate::intent::Intent;
use crate::paint::{ControlState, ListView, Row};
use crate::screen::{ListMode, Screen, ScreenId};
use crate::strings;
use crate::vm::ViewModel;

/// The setting that notes the controller's bindings as the menu opens
/// with them, so that it knows whether they changed since
/// (`ViewModel::pad_unsaved`). Its value is not read. The game notes them
/// too whenever a preset is saved or applied.
pub const PAD_SNAPSHOT: &str = "pad.preset_snapshot";

/// The intent that notes the bindings the controller menu opens with.
pub fn snapshot() -> Intent {
    Intent::Setting(PAD_SNAPSHOT.into(), String::new())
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

/// The box's name for the question before an edit makes new Custom
/// bindings while others are kept aside (`ReplaceYours`).
pub const REPLACE_YOURS: &str = "pad_replace_yours";
pub const REPLACE_TITLE: &str = "This replaces your Custom bindings. Save them as a preset first?";
pub const REPLACE_SAVE: &str = "Save as new preset";
pub const REPLACE: &str = "Replace";
/// What sets the page apart from the edit's changes in the box's word,
/// and each change from the next and its setting from its value.
const PAGE_END: char = '\u{1e}';
const CHANGE_END: char = '\u{1f}';
const VALUE_START: char = '\u{1d}';

/// What `ReplaceYours` is opened for: the page of another preset the edit
/// is made on (`page`, applied first), and the edit's changes.
pub fn replace_word(page: Option<&str>, changes: &[(String, String)]) -> String {
    let changes: Vec<String> = (changes.iter())
        .map(|(key, value)| format!("{key}{VALUE_START}{value}"))
        .collect();
    format!(
        "{}{PAGE_END}{}",
        page.unwrap_or(""),
        changes.join(&CHANGE_END.to_string())
    )
}

/// The question before an edit makes new Custom bindings while others
/// are kept aside: there is only ever one set, so the kept ones would be
/// lost (`key_mapping::pad_changes_on`). "Save as new preset" keeps them
/// as a preset in the first empty slot, Replace lets them go, and either
/// then makes the edit. Cancel makes none. The cursor starts on Cancel, so
/// that a quick press loses nothing.
pub struct ReplaceYours {
    page: Option<String>,
    changes: Vec<(String, String)>,
}

impl ReplaceYours {
    pub fn new(word: &str) -> ReplaceYours {
        let (page, changes) = word.split_once(PAGE_END).unwrap_or(("", word));
        ReplaceYours {
            page: (!page.is_empty()).then(|| page.to_string()),
            changes: (changes.split(CHANGE_END))
                .filter_map(|change| change.split_once(VALUE_START))
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        }
    }

    /// The edit made, on its page's preset applied first.
    fn make_edit(&self, out: &mut Vec<Intent>) {
        if let Some(page) = &self.page {
            out.push(Intent::Setting(PAD_PRESET.into(), page.clone()));
        }
        out.extend(
            (self.changes.iter()).map(|(key, value)| Intent::Setting(key.clone(), value.clone())),
        );
    }
}

impl Screen for ReplaceYours {
    fn still(&self) -> bool {
        true
    }

    fn id(&self) -> ScreenId {
        ScreenId(REPLACE_YOURS)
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
                    text: strings::bytes(REPLACE_TITLE),
                    section: true,
                    underline: true,
                    ..Row::default()
                };
                let row = |words: &str, greyed: bool| Row {
                    text: strings::bytes(words),
                    tint: Some(crate::paint::Palette::tsl().base),
                    look: crate::paint::Look {
                        greyed,
                        ..crate::paint::Look::default()
                    },
                    ..Row::default()
                };
                ControlState {
                    list: Some(ListView {
                        rows: vec![
                            heading,
                            row(REPLACE_SAVE, custom_free(vm).is_none()),
                            row(REPLACE, false),
                        ],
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

    fn row(&mut self, _: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        match index {
            1 => {
                let Some(number) = custom_free(vm) else {
                    return;
                };
                out.push(Intent::Close);
                out.push(Intent::Setting(PAD_YOURS_SAVE.into(), custom_name(number)));
                self.make_edit(out);
            }
            2 => {
                out.push(Intent::Close);
                out.push(Intent::Setting(PAD_YOURS_DROP.into(), String::new()));
                self.make_edit(out);
            }
            _ => {}
        }
    }

    fn fit_drawn(
        &mut self,
        gui: &mut Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        fit_box(
            gui,
            textures,
            source,
            REPLACE_TITLE,
            &[(REPLACE_SAVE, false), (REPLACE, false)],
        );
    }

    fn key(&mut self, key: crate::input::Key, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        key == crate::input::Key::Primary
    }

    fn first_focus(&self) -> Option<&str> {
        Some(CANCEL)
    }

    /// Two choices and Cancel: the focus stops at the ends, as a question's
    /// answers do.
    fn list_entry(&self, from: &str, key: crate::input::Key) -> Option<(&'static str, bool)> {
        use crate::input::Key;
        match (from, key) {
            (LIST, Key::Down) => Some((CANCEL, false)),
            (CANCEL, Key::Up) => Some((LIST, true)),
            _ => None,
        }
    }

    fn shape(&self, gui: &mut Gui) {
        shape_box(gui, 2);
    }
}
