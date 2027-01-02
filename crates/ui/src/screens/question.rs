//! The one box every question of the controller menu (`pad_menu`) asks in
//! (`Question`), on KOTOR's `confirm`:
//!
//! - two buttons under the question's words: Yes and No
//!   (`pad_presets::confirm`), or Swap and Replace, with a line under them
//!   that says what the one focused does (`bind_more::ask`);
//! - or a list of choices and Cancel (`bind_more::choose`, and
//!   `replace_yours`, before an edit replaces Custom bindings kept aside).
//!
//! Every edit on the menu's tabs changes the bindings in use at once, and
//! nothing waits for a save: leaving the menu asks nothing, and nor does
//! applying another preset, which keeps the Custom bindings aside on their
//! page.
//!
//! The answers stop at their ends rather than wrap round, so that the lit
//! one is never in doubt. What each makes is made ready as the box opens, as
//! nothing changes the bindings under it.

use fmt_odyssey::gui::{Control, Gui, Rect, align};

use super::key_mapping::{
    PAD_PRESET, PAD_YOURS_DROP, PAD_YOURS_SAVE, button_words, custom_free, custom_name, pad_token,
};
use super::message::{Message, Pictured, taller, widen_first, wider};
use super::pad_presets::{hidden, words_state};
use crate::draw::Textures;
use crate::input::Key;
use crate::intent::Intent;
use crate::paint::{ControlState, ListView, Look, Row};
use crate::screen::{ListMode, Pointer, Screen, ScreenId};
use crate::skin::Source;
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

/// The box's words, or its rows, and its two buttons: the first answer, and
/// the other one (Cancel under a list).
const LIST: &str = "LB_MESSAGE";
const FIRST: &str = "BTN_OK";
const OTHER: &str = "BTN_CANCEL";
/// The line under the buttons that says what an answer does, a copy of the
/// question's list (`Screen::shape`).
pub const RESULT: &str = "LB_RESULT";

/// The most a box widens, of the screen's width, before its words take more
/// than `MOST_LINES` lines.
pub(super) const WIDEST: f32 = 0.8;
pub(super) const MOST_LINES: usize = 2;
/// How far a list's box widens at a time, and grows for each choice (layout
/// pixels).
const WIDEN_STEP: i32 = 8;
const ROW_GROW: i32 = 18;
/// How much smaller the result line's words may be made, a step at a
/// time, where they take more than `MOST_LINES` in the widest box.
const RESULT_STEP: f32 = 0.05;
const RESULT_SMALLEST: f32 = 0.75;
/// How long an answer had by a hold is held (seconds): half the controller
/// menu's hold of Y (`pad_menu::HOLD_SECONDS`, 2 s), as this one undoes less.
pub const CONFIRM_HOLD_SECONDS: f32 = 1.0;
/// How long the result line flashes after a tap on such an answer (seconds).
const NUDGE_SECONDS: f32 = 0.3;
/// A's hint on it.
pub const HOLD_REPLACE: &str = "Hold: Replace";

/// How an answer may be had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Had {
    /// Chosen as any button is.
    Chosen,
    /// Greyed: not at all.
    Greyed,
    /// Dimmed: a tap does nothing but flash the result line, and held for
    /// `CONFIRM_HOLD_SECONDS` it is had, as the ring on A's hint fills.
    Held,
}

/// An answer: its words, how it is had, and what it makes once the box has
/// closed.
pub(super) struct Answer {
    words: String,
    had: Had,
    makes: Vec<Intent>,
    /// What the result line says of it, a button it names in braces
    /// ("{LB+South}", `key_mapping::pad_token`), and with its picture
    /// (`Question::explained`).
    says: String,
    pictured: Pictured,
    /// A button of the controller it names, by its setting: its words are
    /// then its picture.
    button: Option<String>,
}

impl Answer {
    pub(super) fn new(words: &str, makes: Vec<Intent>) -> Answer {
        Answer {
            words: words.to_string(),
            had: Had::Chosen,
            makes,
            says: String::new(),
            pictured: Pictured::default(),
            button: None,
        }
    }

    pub(super) fn had(self, had: Had) -> Answer {
        Answer { had, ..self }
    }

    pub(super) fn saying(self, says: &str) -> Answer {
        Answer {
            says: says.to_string(),
            ..self
        }
    }

    /// The controller's button `key` as a choice.
    pub(super) fn of_button(key: &str, makes: Vec<Intent>) -> Answer {
        Answer {
            button: Some(key.to_string()),
            ..Answer::new("", makes)
        }
    }

    /// Its words: a button by its picture, as the other questions name it
    /// ("{LB+South} (hold)", `key_mapping::pad_token`).
    fn words(&self) -> String {
        (self.button.as_deref()).map_or_else(|| self.words.clone(), pad_token)
    }

    /// The box closed, and what the answer makes.
    fn make(&self, out: &mut Vec<Intent>) {
        out.push(Intent::Close);
        out.extend(self.makes.iter().cloned());
    }
}

/// What stands in the box.
enum Form {
    /// The question's words over its answers' buttons, and the result line
    /// under them where the answers have one.
    Buttons(Message, Option<ResultLine>),
    /// The question as a heading over its answers, a row each, and Cancel.
    Rows {
        heading: String,
        /// The same with the names of its buttons, for where it would pass the
        /// widest box: a line with pictures does not wrap.
        named: Option<String>,
        /// The rows' words as the box opened, which it is fitted to.
        shown: Vec<String>,
    },
}

/// The line under two answers' buttons that says what the one focused, or
/// the one the mouse moved onto last, does.
#[derive(Default)]
struct ResultLine {
    /// Each answer's line wrapped to the box, once it is fitted.
    wrapped: Option<[Vec<Pictured>; 2]>,
    /// The answers' buttons where they are drawn, for the mouse.
    buttons: Vec<(&'static str, Rect)>,
    /// The answer the mouse last moved onto, greyed or not, until the focus
    /// moves.
    hover: Option<&'static str>,
    focus: Option<String>,
    /// Seconds the dimmed answer has been held, while it is.
    held: Option<f32>,
    /// The mouse's button went down on the dimmed answer.
    pressed: bool,
    /// The line flashes for this much longer.
    nudge: f32,
}

/// Where the focus starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum First {
    /// The first answer.
    Answer,
    /// The other button, No or Cancel, so that a stray press changes nothing.
    Other,
}

/// A question of the controller menu (`Form`). Back, and a list's Cancel,
/// close it and change nothing. The pad's X does nothing: the hint bar names
/// A alone, and a stray X must not save, replace or discard anything.
pub struct Question {
    id: &'static str,
    form: Form,
    /// Two buttons' answers, the first missing where it is not offered, or
    /// the rows'.
    answers: Vec<Option<Answer>>,
    first: First,
    /// The cursor was put on the first row (`cursor_to`).
    placed: bool,
}

impl Question {
    /// `words` over Yes, which makes `makes`, and No, which has the focus
    /// first.
    pub(super) fn yes_no(id: &'static str, words: &str, makes: Vec<Intent>) -> Question {
        Question {
            id,
            form: Form::Buttons(Message::question(plain(words)), None),
            answers: vec![
                Some(Answer::new(strings::YES, makes)),
                Some(Answer::new(strings::NO, Vec::new())),
            ],
            first: First::Other,
            placed: false,
        }
    }

    /// `words` over two answers with a result line, the first focused first;
    /// or where there is no first, the other alone in its place.
    pub(super) fn explained(
        id: &'static str,
        words: &str,
        (first, other): (Option<Answer>, Answer),
        vm: &ViewModel,
    ) -> Question {
        let pictured = |answer: Answer| Answer {
            pictured: Pictured::of(&answer.says, vm),
            ..answer
        };
        let question = Message::question(Pictured::of(words, vm));
        Question {
            id,
            form: Form::Buttons(question, Some(ResultLine::default())),
            answers: vec![first.map(pictured), Some(pictured(other))],
            first: First::Answer,
            placed: false,
        }
    }

    /// `heading` over `rows` to choose from, and Cancel. A heading that names
    /// a button by its picture has another with its name (`Form::Rows::named`).
    pub(super) fn list(
        id: &'static str,
        heading: (&str, Option<String>),
        rows: Vec<Answer>,
        first: First,
    ) -> Question {
        Question {
            id,
            form: Form::Rows {
                heading: heading.0.to_string(),
                named: heading.1,
                shown: rows.iter().map(|row| row.words()).collect(),
            },
            answers: rows.into_iter().map(Some).collect(),
            first,
            placed: false,
        }
    }

    fn rows(&self) -> bool {
        matches!(self.form, Form::Rows { .. })
    }

    /// The answer of the button `tag`; a list has none.
    fn answer(&self, tag: &str) -> Option<&Answer> {
        let at = match tag {
            _ if self.rows() => return None,
            FIRST => 0,
            OTHER => 1,
            _ => return None,
        };
        self.answers.get(at)?.as_ref()
    }

    fn result(&self) -> Option<&ResultLine> {
        match &self.form {
            Form::Buttons(_, result) => result.as_ref(),
            Form::Rows { .. } => None,
        }
    }

    fn result_mut(&mut self) -> Option<&mut ResultLine> {
        match &mut self.form {
            Form::Buttons(_, result) => result.as_mut(),
            Form::Rows { .. } => None,
        }
    }

    fn other(&self) -> Option<Had> {
        self.answer(OTHER).map(|answer| answer.had)
    }

    /// Whether the first of two answers (Swap) is offered.
    pub fn swaps(&self) -> bool {
        self.answer(FIRST).is_some()
    }

    /// Whether the other of two answers (Replace) may be chosen with a press.
    pub fn adds(&self) -> bool {
        self.other() == Some(Had::Chosen)
    }

    /// Whether it is dimmed and had by a hold.
    pub fn holds(&self) -> bool {
        self.other() == Some(Had::Held)
    }

    /// Whether the result line is flashing after a tap.
    pub fn nudged(&self) -> bool {
        self.result().is_some_and(|result| result.nudge > 0.0)
    }

    /// How many choices a list has, for the probes.
    pub fn choices(&self) -> usize {
        self.answers.len()
    }

    /// The button whose answer the result line tells of: the one the mouse
    /// moved onto last, else the focused one, else the first offered.
    fn told(&self) -> &str {
        let first = if self.swaps() { FIRST } else { OTHER };
        self.result()
            .and_then(|result| result.hover.or(result.focus.as_deref()))
            .filter(|tag| self.answer(tag).is_some())
            .unwrap_or(first)
    }

    /// What the result line says now, for the probes.
    pub fn says(&self) -> &str {
        self.answer(self.told())
            .map_or("", |answer| answer.says.as_str())
    }

    /// The other answer's hold starts, where it is had by one.
    fn start_hold(&mut self) {
        if self.holds()
            && let Some(result) = self.result_mut()
        {
            result.held = Some(0.0);
        }
    }
}

impl Screen for Question {
    fn still(&self) -> bool {
        !self.nudged()
    }

    fn id(&self) -> ScreenId {
        ScreenId(self.id)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn list_mode(&self, _: &str) -> ListMode {
        if self.rows() {
            ListMode::Instant
        } else {
            ListMode::Select
        }
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let (message, result) = match &self.form {
            Form::Buttons(message, result) => (message, result),
            Form::Rows { heading, .. } => {
                return match control.tag.as_str() {
                    LIST => rows_state(heading, &self.answers, vm),
                    FIRST => hidden(),
                    OTHER => words_state(strings::CANCEL),
                    _ => ControlState::default(),
                };
            }
        };
        match control.tag.as_str() {
            tag @ (FIRST | OTHER) => self.answer(tag).map_or_else(hidden, |answer| {
                let dim = answer.had != Had::Chosen;
                ControlState {
                    disabled: answer.had == Had::Greyed && self.swaps(),
                    look: Look {
                        greyed: dim,
                        faded: dim,
                        ..Look::default()
                    },
                    ..words_state(&answer.words)
                }
            }),
            RESULT => {
                let wrapped = (result.as_ref()).and_then(|result| result.wrapped.as_ref());
                let mut state = match wrapped {
                    Some([first, other]) => ControlState {
                        list: Some(ListView {
                            rows: (if self.told() == FIRST { first } else { other }.iter())
                                .map(Pictured::row)
                                .collect(),
                            fit: true,
                            ..ListView::default()
                        }),
                        ..ControlState::default()
                    },
                    None => super::pages::description(
                        &self
                            .answer(self.told())
                            .map_or_else(Vec::new, |answer| answer.pictured.words.clone()),
                    ),
                };
                // A tap on the dimmed answer flashes its line.
                if self.nudged() {
                    state.tint = Some(crate::paint::accent());
                }
                state
            }
            _ => message.state(control, vm),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        if self.rows() {
            if tag == OTHER {
                out.push(Intent::Close);
            }
            return;
        }
        match self.answer(tag) {
            Some(answer) if answer.had == Had::Chosen => answer.make(out),
            // A tap on the dimmed answer does nothing but flash its line.
            Some(answer) if answer.had == Had::Held => {
                if let Some(result) = self.result_mut() {
                    result.nudge = NUDGE_SECONDS;
                }
            }
            _ => {}
        }
    }

    fn row(&mut self, _: &str, index: usize, _: &ViewModel, out: &mut Vec<Intent>) {
        let answer = (index.checked_sub(1)).and_then(|at| self.answers.get(at)?.as_ref());
        if let Some(answer) = answer.filter(|answer| answer.had == Had::Chosen) {
            answer.make(out);
        }
    }

    /// The result line follows the focus once it moves. A hold of the dimmed
    /// answer ends as the focus leaves it.
    fn focused(&mut self, tag: &str, _: &ViewModel) {
        if let Some(result) = self.result_mut() {
            if tag != OTHER {
                result.held = None;
                result.pressed = false;
            }
            result.focus = Some(tag.to_string());
            result.hover = None;
        }
    }

    /// A (or Enter) down on the dimmed answer starts its hold, and let go
    /// ends it.
    fn raw(&mut self, key: &str, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        let on = (self.result()).is_some_and(|result| result.focus.as_deref() == Some(OTHER));
        match key {
            "Pad:South" | "Enter" | "NumpadEnter" if on => self.start_hold(),
            "Released:Pad:South" | "Released:Enter" | "Released:NumpadEnter" => {
                if let Some(result) = self.result_mut() {
                    result.held = None;
                }
            }
            _ => {}
        }
        false
    }

    /// The mouse's button held on the dimmed answer holds it too. The
    /// mouse moved onto an answer shows its result line, the greyed one's
    /// too (which takes no focus).
    fn pointer(&mut self, pointer: Pointer<'_>, _: &ViewModel, _: &mut Vec<Intent>) {
        let on_other = pointer.under == Some(OTHER);
        if pointer.press && on_other {
            self.start_hold();
        }
        let Some(result) = self.result_mut() else {
            return;
        };
        if pointer.moved
            && let Some([x, y]) = pointer.at
        {
            let on = |rect: &Rect| {
                x >= rect.left as f32
                    && y >= rect.top as f32
                    && x < (rect.left + rect.width) as f32
                    && y < (rect.top + rect.height) as f32
            };
            if let Some((tag, _)) = result.buttons.iter().find(|(_, rect)| on(rect)) {
                result.hover = Some(tag);
            }
        }
        result.pressed |= pointer.press && on_other;
        if result.pressed && (!pointer.held || !on_other) {
            result.pressed = false;
            result.held = None;
        }
    }

    /// The hold's time, and its end: the answer had.
    fn advance(&mut self, dt: f32, out: &mut Vec<Intent>) {
        let dt = dt.max(0.0);
        let Some(result) = self.result_mut() else {
            return;
        };
        result.nudge = (result.nudge - dt).max(0.0);
        let Some(held) = result.held.as_mut() else {
            return;
        };
        *held += dt;
        if *held < CONFIRM_HOLD_SECONDS {
            return;
        }
        result.held = None;
        if let Some(answer) = self.answer(OTHER) {
            answer.make(out);
        }
    }

    fn held(&self) -> Option<f32> {
        (self.result()?.held).map(|held| (held / CONFIRM_HOLD_SECONDS).clamp(0.0, 1.0))
    }

    fn held_button(&self) -> &'static str {
        "South"
    }

    /// On the answer had only by a hold, A's hint says so, as the result line
    /// does ("Hold A to replace anyway").
    fn select_hint(&self, focus: &str, _: &ViewModel) -> Option<String> {
        (focus == OTHER && self.holds()).then(|| HOLD_REPLACE.to_string())
    }

    /// Greyed, the other answer takes no focus beside the first; alone it
    /// does, and its line says why it cannot be had.
    fn takes_focus(&self, tag: &str, _: &ViewModel) -> bool {
        match tag {
            _ if self.rows() => true,
            FIRST => self.swaps(),
            OTHER => self.other() != Some(Had::Greyed) || !self.swaps(),
            tag => tag != RESULT,
        }
    }

    fn key(&mut self, key: Key, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        key == Key::Primary
    }

    fn first_focus(&self) -> Option<&str> {
        Some(match self.first {
            First::Other => OTHER,
            First::Answer if self.rows() => LIST,
            First::Answer if self.swaps() => FIRST,
            First::Answer => OTHER,
        })
    }

    /// The cursor starts on the first row, where the focus starts there.
    fn cursor_to(&mut self, _: &ViewModel) -> Option<(&'static str, usize)> {
        let places = self.rows() && self.first == First::Answer;
        (places && !std::mem::replace(&mut self.placed, true)).then_some((LIST, 1))
    }

    /// A list and its Cancel lead to each other, and stop at the ends.
    fn list_entry(&self, from: &str, key: Key) -> Option<(&'static str, bool)> {
        match (from, key) {
            _ if !self.rows() => None,
            (LIST, Key::Down) => Some((OTHER, false)),
            (OTHER, Key::Up) => Some((LIST, true)),
            _ => None,
        }
    }

    fn shape(&self, gui: &mut Gui) {
        centre_words(gui);
        if self.rows() {
            shape_rows(gui, self.answers.len());
        } else if self.result().is_some()
            && let Some(list) = gui.find(LIST).cloned()
        {
            gui.controls.push(Control {
                tag: RESULT.to_string(),
                scrollbar: None,
                ..list
            });
        }
    }

    /// The box widens before its words wrap to more lines than `MOST_LINES`
    /// (a long preset's name in a small window; one line for rows with
    /// pictures in them), then grows as tall as they are.
    fn fit_drawn(&mut self, gui: &mut Gui, textures: &mut dyn Textures, source: Source) {
        let swaps = self.swaps();
        let says = [FIRST, OTHER].map(|tag| {
            let answer = self.answer(tag);
            answer.map_or_else(Pictured::default, |answer| answer.pictured.clone())
        });
        let pictures = (self.answers.iter().flatten()).any(|answer| answer.button.is_some());
        match &mut self.form {
            Form::Rows {
                heading,
                named,
                shown,
            } => {
                let most = if pictures { 1 } else { MOST_LINES };
                let over = fit_rows(gui, (&mut *textures, source), heading, shown, most);
                if over && let Some(named) = named.take() {
                    *heading = named;
                    fit_rows(gui, (textures, source), heading, shown, MOST_LINES);
                }
            }
            Form::Buttons(message, result) => {
                message.widen_first(gui, textures, source, MOST_LINES, WIDEST);
                match result {
                    None => message.fit_drawn(gui, textures, source),
                    Some(result) => result.fit(gui, (textures, source), message, (says, swaps)),
                }
            }
        }
    }
}

/// The list's rows with as much room on their right as on their left, so that
/// the words stand in the middle of the box, over its buttons. `confirm` keeps
/// room there for a scroll bar, which a question never needs, as its box grows
/// to its words.
pub(super) fn centre_words(gui: &mut Gui) {
    if let Some(list) = (gui.controls.iter_mut()).find(|control| control.tag == LIST)
        && let Some(proto) = list.proto.as_deref_mut()
    {
        let aside = (proto.extent.left - list.extent.left).max(0);
        proto.extent.width = (list.extent.width - 2 * aside).max(proto.extent.width);
    }
}

/// A list's heading and its rows.
fn rows_state(heading: &str, answers: &[Option<Answer>], vm: &ViewModel) -> ControlState {
    let rows = answers.iter().flatten().map(|answer| {
        let (text, buttons) = button_words(&answer.words(), vm);
        Row {
            text,
            buttons,
            tint: Some(crate::paint::Palette::tsl().base),
            look: Look {
                greyed: answer.had == Had::Greyed,
                ..Look::default()
            },
            ..Row::default()
        }
    });
    ControlState {
        list: Some(ListView {
            rows: std::iter::once(heading_row(heading, vm))
                .chain(rows)
                .collect(),
            fit: true,
            pick: true,
            bar_while_scrolls: true,
            ..ListView::default()
        }),
        ..ControlState::default()
    }
}

fn heading_row(heading: &str, vm: &ViewModel) -> Row {
    let (text, buttons) = button_words(heading, vm);
    Row {
        text,
        buttons,
        section: true,
        underline: true,
        ..Row::default()
    }
}

/// A list's box with room for its heading and `rows` rows, with Cancel where
/// the box's first button stands.
fn shape_rows(gui: &mut Gui, rows: usize) {
    taller(gui, ROW_GROW * rows as i32);
    // The choice with the focus is lit steadily, as a button is.
    if let Some(proto) = (gui.controls.iter_mut())
        .find(|control| control.tag == LIST)
        .and_then(|list| list.proto.as_deref_mut())
    {
        proto.own.pulse = Some(false);
        if let Some(text) = proto.text.as_mut() {
            text.pulsing = false;
            // In the middle of its row, as its pictures are.
            text.alignment = (text.alignment & align::ACROSS) | align::MIDDLE;
        }
    }
    let first = gui.find(FIRST).map(|button| button.extent.top);
    let last = gui.find(OTHER).map(|button| button.extent.top);
    if let (Some(first), Some(last)) = (first, last) {
        let step = last - first;
        gui.extent.height -= step;
        gui.extent.top += step / 2;
        for control in &mut gui.controls {
            if control.tag == OTHER {
                control.extent.top = first;
            }
        }
    }
}

/// A list's box widened about its middle while its heading or a row takes
/// more than `most` lines, up to `WIDEST` of the screen's width (the box is
/// centred, so the screen is as wide as twice its middle), then made as tall
/// as they are where they are drawn: in a small window the words are larger
/// for the box, and its last row would scroll out of sight. Whether they take
/// more lines still.
fn fit_rows(
    gui: &mut Gui,
    (textures, source): (&mut dyn Textures, Source),
    heading: &str,
    rows: &[String],
    most: usize,
) -> bool {
    let Some(at) = gui.controls.iter().position(|control| control.tag == LIST) else {
        return false;
    };
    let Some(proto) = gui.controls[at].proto.as_deref() else {
        return false;
    };
    let size = proto.own.text_size.unwrap_or(1.0);
    let font = proto.text.as_ref().map(|text| text.font.clone());
    let mut over = false;
    if let Some((_, font)) =
        font.and_then(|font| crate::paint::font_at(textures, source, &font, size))
    {
        let screen = 2 * gui.extent.left + gui.extent.width;
        let widest = (screen as f32 * WIDEST) as i32;
        let words: Vec<Vec<u8>> = std::iter::once(heading)
            .chain(rows.iter().map(String::as_str))
            .map(strings::bytes)
            .collect();
        let too_many = |gui: &Gui| {
            let room = (gui.controls[at].proto.as_deref()).map_or(0, |proto| proto.extent.width);
            (words.iter()).any(|words| crate::paint::wrap(&font, words, room as f32).len() > most)
        };
        while too_many(gui) && gui.extent.width + WIDEN_STEP <= widest {
            wider(gui, at, WIDEN_STEP);
        }
        over = too_many(gui);
    }
    let list = &gui.controls[at];
    let Some(proto) = list.proto.as_deref() else {
        return false;
    };
    // The heading as tall as it is drawn, with the room about its rule.
    let mut height = crate::paint::row_tall(
        textures,
        source,
        proto,
        &heading_row(heading, &ViewModel::default()),
    );
    for words in rows {
        height += crate::paint::row_height(textures, source, proto, true, &strings::bytes(words));
    }
    let down = (proto.extent.top - list.extent.top).max(0);
    let between = list.padding * rows.len() as i32;
    let short = 2 * down + height + between - list.extent.height;
    if short > 0 {
        taller(gui, short);
    }
    over
}

impl ResultLine {
    /// The box widens first while a result line of `says` would wrap to more
    /// than `MOST_LINES` lines, grows to the question (`message`), and then
    /// grows taller by the longer result line, which stands under the
    /// answers, about a line's height from them and from the box's edge.
    fn fit(
        &mut self,
        gui: &mut Gui,
        (textures, source): (&mut dyn Textures, Source),
        message: &mut Message,
        (says, swaps): ([Pictured; 2], bool),
    ) {
        let Some(at) = gui.controls.iter().position(|control| control.tag == LIST) else {
            return;
        };
        let Some(font) = widen_first(gui, (textures, source), &says, MOST_LINES, WIDEST) else {
            return;
        };
        message.fit_drawn(gui, textures, source);
        // With one answer it stands in the first's place, and the box is as
        // much shorter: no empty row over it.
        if !swaps && let (Some(first), Some(other)) = (gui.find(FIRST), gui.find(OTHER)) {
            let (top, gone) = (first.extent.top, other.extent.top - first.extent.top);
            if gone > 0 {
                for control in &mut gui.controls {
                    if control.tag == OTHER {
                        control.extent.top = top;
                    } else if control.tag != FIRST && control.extent.top > top {
                        control.extent.top -= gone;
                    }
                }
                gui.extent.height -= gone;
                gui.extent.top += gone / 2;
            }
        }
        // Still too long at the widest box: smaller words, a step at a
        // time, down to `RESULT_SMALLEST`.
        let width =
            (gui.controls[at].proto.as_deref()).map_or(0, |proto| proto.extent.width) as f32;
        let Some(rows) = gui.controls[at].proto.as_deref().cloned() else {
            return;
        };
        let mut lines = |scale: f32| {
            (says.each_ref())
                .map(|words| words.evenly((&mut *textures, source), &rows, (&font, scale), width))
        };
        let mut scale = 1.0;
        let mut wrapped = lines(scale);
        while wrapped.iter().any(|lines| lines.len() > MOST_LINES)
            && scale - RESULT_STEP >= RESULT_SMALLEST - f32::EPSILON
        {
            scale -= RESULT_STEP;
            wrapped = lines(scale);
        }
        let Some(mut list) = gui.controls.get(at).cloned() else {
            return;
        };
        if let Some(proto) = list.proto.as_deref_mut()
            && scale < 1.0
        {
            proto.own.text_size = Some(proto.own.text_size.unwrap_or(1.0) * scale);
        }
        let Some(proto) = list.proto.as_deref() else {
            return;
        };
        let tall = (wrapped.iter())
            .map(|lines| {
                (lines.iter())
                    .map(|line| {
                        crate::paint::row_height(textures, source, proto, true, &line.words)
                    })
                    .sum::<i32>()
                    + list.padding * (lines.len() as i32 - 1).max(0)
            })
            .max()
            .unwrap_or(0);
        let bottom = [FIRST, OTHER]
            .iter()
            .filter_map(|tag| gui.find(tag))
            .map(|button| button.extent.top + button.extent.height)
            .max()
            .unwrap_or(gui.extent.height);
        // Most of a line's height between the answers and the line, and a
        // line's height under it.
        let pitch = font.line_height().ceil().max(1.0) as i32;
        let room = pitch.max(gui.extent.height - bottom);
        let down = proto.extent.top - list.extent.top;
        let top = bottom + room * 3 / 4;
        let grown = top + tall + room - gui.extent.height;
        gui.extent.height += grown;
        gui.extent.top -= grown / 2;
        if let Some(line) = (gui.controls.iter_mut()).find(|control| control.tag == RESULT) {
            line.extent = Rect {
                top: top - down,
                height: tall + 2 * down,
                ..list.extent
            };
            line.proto = Some(Box::new(Control {
                extent: Rect {
                    top,
                    ..proto.extent
                },
                ..proto.clone()
            }));
        }
        self.buttons = [FIRST, OTHER]
            .into_iter()
            .filter(|tag| *tag == OTHER || swaps)
            .filter_map(|tag| Some((tag, gui.find(tag)?.extent)))
            .collect();
        self.wrapped = Some(wrapped);
    }
}

/// The question before an edit makes new Custom bindings while others
/// are kept aside (`replace_yours`).
pub const REPLACE_YOURS: &str = "pad_replace_yours";
pub const REPLACE_TITLE: &str = "This replaces your Custom bindings. Save them as a preset first?";
pub const REPLACE_SAVE: &str = "Save as new preset";
pub const REPLACE: &str = "Replace";
/// What sets the page apart from the edit's changes in the box's word,
/// and each change from the next and its setting from its value.
const PAGE_END: char = '\u{1e}';
const CHANGE_END: char = '\u{1f}';
const VALUE_START: char = '\u{1d}';

/// What `replace_yours` is opened for: the page of another preset the edit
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

/// There is only ever one set of Custom bindings, so an edit that makes new
/// ones would lose those kept aside (`key_mapping::pad_changes_on`). "Save as
/// new preset" keeps them as a preset in the first empty slot (greyed with
/// none), Replace lets them go, and either then makes the edit, on its page's
/// preset applied first. That also keeps aside the Custom bindings in use, so
/// that the answer saves them or lets them go. Cancel makes none, and has the
/// focus first, so that a quick press loses nothing.
pub(super) fn replace_yours(word: &str, vm: &ViewModel) -> Question {
    let (page, changes) = word.split_once(PAGE_END).unwrap_or(("", word));
    let page = (!page.is_empty()).then_some((PAD_PRESET, page));
    let changes = (changes.split(CHANGE_END)).filter_map(|change| change.split_once(VALUE_START));
    let set = |(key, value): (&str, &str)| Intent::Setting(key.into(), value.into());
    let edit: Vec<Intent> = changes.map(set).collect();
    let then_edit = |key: &str, value: String| {
        let mut makes: Vec<Intent> = page.into_iter().map(set).collect();
        makes.push(Intent::Setting(key.into(), value));
        makes.extend(edit.iter().cloned());
        makes
    };
    let save = match custom_free(vm) {
        Some(number) => Answer::new(REPLACE_SAVE, then_edit(PAD_YOURS_SAVE, custom_name(number))),
        None => Answer::new(REPLACE_SAVE, Vec::new()).had(Had::Greyed),
    };
    let replace = Answer::new(REPLACE, then_edit(PAD_YOURS_DROP, String::new()));
    let rows = vec![save, replace];
    Question::list(REPLACE_YOURS, (REPLACE_TITLE, None), rows, First::Other)
}

/// Words that name no button.
pub(super) fn plain(words: &str) -> Pictured {
    Pictured {
        words: strings::bytes(words),
        buttons: Vec::new(),
    }
}
