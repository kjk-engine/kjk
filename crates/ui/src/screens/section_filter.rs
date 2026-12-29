//! The section filter of a long list of bindings: the controller menu's
//! Bindings tab, and the Layout tab's picker (`pad_presets`).
//!
//! A box over the list names the section of the list's selected row
//! ("Combat"), and follows the selection; the list scrolled by the wheel
//! alone keeps it. A drawn arrow in the box (down, or
//! up while its dropdown is open) says it drops down. While a pad plays
//! the pad's Y stands at the box's right, drawn for the controller type
//! as the hints draw it (`icons::pad_texture`); while the keys play no
//! button is drawn, as the filter has no key of its own. The box is as
//! wide as its longest section's name needs, its right edge kept.
//!
//! Either side of the box stand the triggers' pictures and arrows, as
//! the Layout tab's preset pager has them: "LT ◄ Combat ▼ Y ► RT". The
//! pictures show while a pad plays and are dimmed at their end; the
//! arrows always show, faded at their end, and a click on one jumps a
//! section. A jump lights the heading it lands on in the list's
//! highlight colour, faintly, fading out over `FLASH_SECONDS`.
//!
//! A tap of Y, or a click on the box, opens the dropdown under it: a row
//! for each section, the one shown lit. Up and Down (stick or D-pad)
//! choose and stop at the ends, as the lists do. A, or a click on a row,
//! scrolls the list to that section's heading and closes the dropdown. B,
//! or Y again, closes it alone. LT and RT jump the list to the section
//! before and after, without the dropdown; they stop at the first and
//! last.
//!
//! While a binding waits for its button (`key_mapping::KeyEntry`), the
//! entry is the top screen and takes Y and the triggers itself: they bind,
//! and neither opens the filter nor jumps.

use fmt_odyssey::gui::{Control, Gui};

use crate::paint::{ControlState, ListView, Row};
use crate::strings;
use crate::vm::ViewModel;

/// The filter's box, and its dropdown.
pub const BOX: &str = "LST_SECTION";
/// The filter's box and its arrows, which a pad works by Y and the triggers and
/// its cursor passes by.
pub const STEPPED: [&str; 3] = [BOX, PREV_ARROW, NEXT_ARROW];
pub const DROP: &str = "LST_SECTIONS";
/// The dark fill under the dropdown, which hides the list under it.
pub const FILL: &str = "LBL_SECTIONS_FILL";
/// The fill's colour, and its box's while it is open: the game's own
/// list ground (measured, 0 22 34), so that an open dropdown looks as the
/// game's lists do, its lit row with their dark band.
const FILL_COLOUR: [f32; 3] = [0.0, 22.0 / 255.0, 34.0 / 255.0];
/// The box's words before the section's name.
pub const SECTION: &str = "Section: ";
/// The hints' words for Y and for the triggers.
pub const OPEN_HINT: &str = "Sections";
pub const JUMP_HINT: &str = "Section";
/// The pad's button that opens the filter, as the hints name it.
pub const BUTTON: &str = "North";
/// The triggers' pictures either side of the box, as the Layout tab's
/// preset pager has them ("LT ◄ Default ► RT"), and the arrows between
/// them and the box, which a click steps by. The pictures show while a
/// pad plays; the arrows always.
pub const PREV_PROMPT: &str = "LBL_SECTION_LT";
pub const NEXT_PROMPT: &str = "LBL_SECTION_RT";
pub const PREV_ARROW: &str = "BTN_SECTION_PREV";
pub const NEXT_ARROW: &str = "BTN_SECTION_NEXT";
/// The triggers, as the settings name them.
const PREV_BUTTON: &str = "LeftTrigger2";
const NEXT_BUTTON: &str = "RightTrigger2";
/// The sizes of the pager's parts as shares of the box's height: a
/// trigger's picture's width and height, an arrow's width, and the room
/// between each part.
const PROMPT_WIDE: f32 = 1.36;
const PROMPT_TALL: f32 = 0.9;
const SIDE_ARROW_WIDE: f32 = 0.5;
const SIDE_GAP: f32 = 0.27;
/// How long a heading jumped to stays lit, fading, in seconds.
pub const FLASH_SECONDS: f32 = 0.6;
/// The lit heading's opacity as it starts.
const FLASH_ALPHA: f32 = 0.28;
/// An arrow's opacity at its end.
const DIM_ARROW: f32 = 0.3;

/// How long a pager's side stays lit after a step, in seconds.
pub const PRESS_SECONDS: f32 = 0.24;

/// A pager's side lit as it is pressed: the arrow and the trigger's
/// picture of the side that stepped, in its light (`paint::press_light`) and a little larger, easing back
/// over `PRESS_SECONDS` (`paint::PRESSED`).
/// Only a step that moves lights it; a press again starts it over. A button
/// with a picture of its own beside a box lights so too (`Pressed::note`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pressed<K = bool> {
    /// The side (on, the next), or the button, and how long it has been lit.
    side: Option<(K, f32)>,
}

/// The pad's buttons with a picture beside what they work in the controller
/// menu: the guns' switch, the sections, the presets and the modes.
const PICTURED: [&str; 4] = ["West", BUTTON, "Select", super::control_sets::BUTTON];

impl Pressed<&'static str> {
    /// The raw press `key`: a pictured button's lights it.
    pub fn note(&mut self, key: &str) {
        let button = key.strip_prefix("Pad:");
        if let Some(button) = PICTURED.into_iter().find(|own| Some(*own) == button) {
            self.start(button);
        }
    }

    /// `state` with the picture of the button just pressed lit, where it is a
    /// box's of one row (`Row::badge`).
    pub fn light(&self, state: &mut ControlState, vm: &ViewModel) {
        if let Some((button, _)) = self.side
            && let Some([row]) = state.list.as_mut().map(|list| list.rows.as_mut_slice())
            && row.badge == Some(crate::icons::pad_texture(&vm.pad_kind, button))
        {
            row.badge_lit = self.share(button);
        }
    }
}

impl<K: Copy + PartialEq> Pressed<K> {
    /// A step that moved, to the next (`on`) or back.
    pub fn start(&mut self, on: K) {
        self.side = Some((on, 0.0));
    }

    /// Time passes (`Screen::animate`).
    pub fn tick(&mut self, dt: f32) {
        if let Some((on, lit)) = self.side {
            let lit = lit + dt.max(0.0);
            self.side = (lit < PRESS_SECONDS).then_some((on, lit));
        }
    }

    /// Whether no side is lit.
    pub fn still(&self) -> bool {
        self.side.is_none()
    }

    /// How lit the side is now: 1 as it is pressed and for a quarter of its
    /// time, then easing to 0.
    pub fn share(&self, on: K) -> f32 {
        match self.side {
            Some((side, lit)) if side == on => {
                let left = ((1.0 - lit / PRESS_SECONDS) * 4.0 / 3.0).clamp(0.0, 1.0);
                left * left * (3.0 - 2.0 * left)
            }
            _ => 0.0,
        }
    }
}

impl Pressed {
    /// A control's values for the side `on` (`ControlState::values`).
    pub fn values(&self, on: bool) -> Vec<(&'static str, f32)> {
        let share = self.share(on);
        if share > 0.0 {
            vec![(crate::paint::PRESSED, share)]
        } else {
            Vec::new()
        }
    }
}

/// A section of the list: its name, its heading's row, and the first row
/// under it the cursor may take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub heading: usize,
    pub first: usize,
}

/// The filter's state on a screen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    /// The dropdown: whether it is open, and its cursor as it opens.
    pub drop: Dropdown,
    /// The row at the list's top, as last told (`Screen::list_scrolled`).
    top: usize,
    /// A jump waiting for the stack: the row to show at the top, and the
    /// cursor's.
    jump: Option<(usize, usize)>,
    /// The list's tag, which is focused again as the dropdown closes.
    pub back_to: Option<&'static str>,
    /// The list's cursor's row, as last told.
    row: usize,
    /// The section of the last jump, until the list has made it.
    jumped: Option<usize>,
    /// The heading jumped to, and how long it has been lit.
    flash: Option<(usize, f32)>,
    /// The pager's side last stepped, lit for a moment.
    pub pressed: Pressed,
}

impl Filter {
    /// The list was scrolled: `first` is the row at its top, and `row`
    /// its cursor's.
    pub fn listed(&mut self, first: usize, row: usize) {
        // A jump not yet made has its rows already.
        if self.jump.is_none() {
            self.jumped = None;
            self.top = first;
            self.row = row;
        }
    }

    /// Time passes for the lit heading (`Screen::animate`).
    pub fn tick(&mut self, dt: f32) {
        self.pressed.tick(dt);
        if let Some((heading, lit)) = self.flash {
            let lit = lit + dt.max(0.0);
            self.flash = (lit < FLASH_SECONDS).then_some((heading, lit));
        }
    }

    /// Whether nothing is lit, and no jump waits.
    pub fn still(&self) -> bool {
        self.pressed.still() && self.flash.is_none() && self.jump.is_none()
    }

    /// The heading lit after a jump, and its opacity now: full as the
    /// jump lands, fading to none over `FLASH_SECONDS`.
    pub fn flash(&self) -> Option<(usize, f32)> {
        let (heading, lit) = self.flash?;
        let left = 1.0 - (lit / FLASH_SECONDS).clamp(0.0, 1.0);
        Some((heading, FLASH_ALPHA * left * left))
    }

    /// Whether the section shown is the first, and whether it is the
    /// last: the triggers' ends.
    pub fn ends(&self, sections: &[Section]) -> (bool, bool) {
        let at = self.current(sections);
        (at == 0, at + 1 >= sections.len())
    }

    /// The section of the list's cursor's row (the selected row): the
    /// last whose heading is at or above it, so a heading's own section.
    /// Above the first heading (the picker's None), the first. The list
    /// scrolled without its cursor (the wheel) keeps it.
    pub fn current(&self, sections: &[Section]) -> usize {
        if let Some(at) = self.jumped {
            return at;
        }
        sections
            .iter()
            .rposition(|section| section.heading <= self.row)
            .unwrap_or(0)
    }

    /// Jumps the list to section `at`: its heading at the top, and the
    /// cursor on its first row.
    pub fn jump(&mut self, at: usize, sections: &[Section]) {
        if let Some(section) = sections.get(at) {
            self.jump = Some((section.heading, section.first));
            self.top = section.heading;
            self.row = section.first;
            self.jumped = Some(at);
            self.flash = Some((section.heading, 0.0));
        }
    }

    /// The triggers: to the section after the selected row's (`on`), or
    /// before it. False at the end that way, where nothing moves.
    pub fn step(&mut self, on: bool, sections: &[Section]) -> bool {
        let at = self.current(sections);
        let to = if on {
            at + 1
        } else if at == 0 {
            return false;
        } else {
            at - 1
        };
        if to >= sections.len() {
            return false;
        }
        self.jump(to, sections);
        self.pressed.start(on);
        true
    }

    /// Opens the dropdown, its cursor on the section shown, or closes it.
    pub fn toggle(&mut self, sections: &[Section]) {
        let start = (!sections.is_empty()).then(|| self.current(sections));
        self.drop.toggle(start);
    }

    /// A row of the dropdown chosen: the list jumps there, and the
    /// dropdown closes.
    pub fn chose(&mut self, at: usize, sections: &[Section]) {
        self.jump(at, sections);
        self.drop.close();
    }

    /// Closes the dropdown; false where it was not open.
    pub fn close(&mut self) -> bool {
        self.drop.close()
    }

    /// The jump waiting for the stack, for the list `list`
    /// (`Screen::jump_to`).
    pub fn jump_to(&mut self, list: &'static str) -> Option<(&'static str, usize, usize)> {
        let (first, row) = self.jump.take()?;
        Some((list, first, row))
    }

    /// The dropdown's cursor as it opens (`Screen::cursor_to`), asked
    /// for until the dropdown's cursor is there (`drop_scrolled`).
    pub fn cursor_to(&mut self) -> Option<(&'static str, usize)> {
        self.drop.cursor_to(DROP)
    }

    /// The dropdown's cursor is on `row`.
    pub fn drop_scrolled(&mut self, row: usize) {
        self.drop.drop_scrolled(row);
    }

    /// The box's state: the selected row's section, in its words from
    /// `labels` where they were measured, and Y's picture while a pad
    /// plays.
    pub fn box_state(
        &self,
        sections: &[Section],
        labels: &[Vec<u8>],
        vm: &ViewModel,
    ) -> ControlState {
        let at = self.current(sections);
        let name = sections.get(at).map_or("", |section| section.name.as_str());
        let words = labels
            .get(at)
            .filter(|_| labels.len() == sections.len())
            .cloned()
            .unwrap_or_else(|| strings::bytes(&format!("{SECTION}{name}")));
        let mut state = ControlState {
            hidden: sections.is_empty(),
            ..box_state(words, vm.pad_playing.then_some(BUTTON), vm)
        };
        if self.drop.open {
            heading_box(&mut state, SECTION_HEADING);
        }
        self.drop.backed_box(state)
    }

    /// The fill under the dropdown, while it is open.
    pub fn fill_state(&self) -> ControlState {
        self.drop.fill_state()
    }

    /// The dropdown's state: a row a section, the one shown lit. Hidden
    /// while closed.
    pub fn drop_state(&self, sections: &[Section], labels: &[Vec<u8>]) -> ControlState {
        let at = self.current(sections);
        self.drop.drop_state(
            (sections.iter().enumerate())
                .map(|(index, section)| Row {
                    // Cut to its row where the dropdown cannot be
                    // made wide enough (`drop_labels`).
                    text: labels
                        .get(index)
                        .filter(|_| labels.len() == sections.len())
                        .cloned()
                        .unwrap_or_else(|| strings::bytes(&section.name)),
                    tint: (index == at).then(crate::paint::accent),
                    ..Row::default()
                })
                .collect(),
        )
    }
}

/// The sections of a list whose rows are given in order as their headings'
/// words (`Some`) or as rows the cursor may take (`None`).
pub fn sections<'a>(rows: impl IntoIterator<Item = Option<&'a str>>) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    for (index, row) in rows.into_iter().enumerate() {
        match row {
            Some(name) => sections.push(Section {
                name: name.to_string(),
                heading: index,
                first: index + 1,
            }),
            None => {
                if let Some(last) = sections.last_mut()
                    && last.first > index
                {
                    last.first = index;
                }
            }
        }
    }
    sections
}

/// Adds the filter's box and its dropdown to `gui`, made from the list
/// `from` (`list`'s rows and look): the box `[left, top, width]` one row
/// tall, the dropdown under it, `rows` rows tall at most. The dropdown is
/// drawn last, over the rest.
pub fn add(gui: &mut Gui, from: &str, [left, top, width]: [i32; 3], rows: usize) {
    let Some(list) = gui.find(from).cloned() else {
        return;
    };
    let row = list
        .proto
        .as_deref()
        .map_or(22, |proto| proto.extent.height);
    let [filter, fill, drop] = make(&list, PARTS, [left, top, width], rows);
    // The triggers' pictures and the arrows, made from a tab of the
    // controller menu as the Layout tab's pager's pictures are
    // (`pad_presets.toml`'s `LBL_PROMPT_PREV`), placed by `fit_box`.
    let template = gui
        .find("BTN_Filter_Game")
        .cloned()
        .unwrap_or_else(|| list.clone());
    let side = |tag: &str, prompt: Option<&str>| {
        let mut control = template.clone();
        control.tag = tag.to_string();
        control.extent = fmt_odyssey::gui::Rect {
            left,
            top,
            width: row,
            height: row,
        };
        control.moveto = None;
        control.children.clear();
        if let Some(text) = control.text.as_mut() {
            text.text.clear();
            text.strref = None;
        }
        match prompt {
            Some(prompt) => {
                control.kind = fmt_odyssey::gui::Kind::Label;
                control.own.prompt = Some(prompt.to_string());
            }
            None => {
                // Drawn as a triangle (`arrow`), the button its place for a
                // click.
                control.border = None;
                control.hilight = None;
                control.selected = None;
                control.hilight_selected = None;
                control.own.prompt = None;
            }
        }
        control
    };
    gui.controls.push(filter);
    gui.controls.push(side(PREV_PROMPT, Some(PREV_BUTTON)));
    gui.controls.push(side(PREV_ARROW, None));
    gui.controls.push(side(NEXT_ARROW, None));
    gui.controls.push(side(NEXT_PROMPT, Some(NEXT_BUTTON)));
    gui.controls.push(fill);
    gui.controls.push(drop);
}

/// A dropdown under a box: its box's, its rows' and its fill's tags. The
/// section filter is one (`PARTS`), and so is the Layout tab's preset
/// name (`pad_presets`); the box, the rows, the fill, the arrow
/// (`drop_arrow`), the opening and closing and the placing are the same
/// code for both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parts {
    pub boxed: &'static str,
    pub drop: &'static str,
    pub fill: &'static str,
    /// Layout pixels the fill reaches under the last row (`fit_drop`), so
    /// that the room under the last row's words is the room over the
    /// box's words, clear of the rounded foot (`ROUND`).
    pub foot: i32,
}

/// The section filter's parts.
pub const PARTS: Parts = Parts {
    boxed: BOX,
    drop: DROP,
    fill: FILL,
    foot: FOOT_ROOM,
};

/// A dropdown's state: whether it is open, and the row its cursor goes to
/// as it opens, asked for until the cursor is there (`drop_scrolled`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dropdown {
    pub open: bool,
    start: Option<usize>,
}

impl Dropdown {
    /// Closes the dropdown where it is open; else opens it, its cursor on
    /// `start`, where there is a row to start on.
    pub fn toggle(&mut self, start: Option<usize>) {
        if !self.close() && start.is_some() {
            self.open = true;
            self.start = start;
        }
    }

    /// Closes the dropdown; false where it was not open.
    pub fn close(&mut self) -> bool {
        self.start = None;
        std::mem::replace(&mut self.open, false)
    }

    /// The dropdown `drop`'s cursor as it opens (`Screen::cursor_to`).
    pub fn cursor_to(&self, drop: &'static str) -> Option<(&'static str, usize)> {
        Some((drop, self.start?))
    }

    /// The dropdown's cursor is on `row`.
    pub fn drop_scrolled(&mut self, row: usize) {
        if self.start == Some(row) {
            self.start = None;
        }
    }

    /// Whether the pointer, over `under`, is outside the open dropdown
    /// `parts` (its rows and its fill): a press there closes it.
    pub fn outside(&self, parts: Parts, under: Option<&str>) -> bool {
        self.open && under != Some(parts.drop) && under != Some(parts.fill)
    }

    /// The fill under the dropdown, while it is open: its box's colour,
    /// its foot rounded as the box's top (`backed_box`).
    pub fn fill_state(&self) -> ControlState {
        let mut state = ControlState {
            hidden: !self.open,
            ..ControlState::default()
        };
        state.look.backed = Some(crate::paint::Backed {
            colour: FILL_COLOUR,
            round: ROUND,
            top: false,
            bottom: true,
        });
        state
    }

    /// The box over the dropdown, `state`, while the dropdown is open: no
    /// frame of its own, but a plain shape in the fill's colour, its top
    /// corners rounded, so that box and dropdown read as one piece, which
    /// `drop_outline` frames.
    pub fn backed_box(&self, mut state: ControlState) -> ControlState {
        if self.open {
            state.look.backed = Some(crate::paint::Backed {
                colour: FILL_COLOUR,
                round: ROUND,
                top: true,
                bottom: false,
            });
        }
        state
    }

    /// The dropdown's rows, `rows`, while it is open: every row where
    /// there is room, with no bar; a bar only where the window is too
    /// short for them all. Hidden while closed.
    pub fn drop_state(&self, rows: Vec<Row>) -> ControlState {
        if !self.open {
            return ControlState {
                hidden: true,
                ..ControlState::default()
            };
        }
        ControlState {
            list: Some(ListView {
                rows,
                bar_while_scrolls: true,
                ..ListView::default()
            }),
            ..ControlState::default()
        }
    }
}

/// What the sections' box says while its list is open (`heading_box`).
pub const SECTION_HEADING: &str = "Section";
/// What a presets' box says while its list is open (`heading_box`).
pub const PRESET_HEADING: &str = "Preset";

/// A dropdown's box while its list is open: it names what the list is
/// (`word`), underlined and dim as the list's own headings are.
pub fn heading_box(state: &mut ControlState, word: &str) {
    if let Some(row) = state.list.as_mut().and_then(|list| list.rows.first_mut()) {
        row.text = strings::bytes(word);
        row.shorter = Vec::new();
        row.section = true;
        row.underline = true;
        row.tint = None;
    }
}

/// A dropdown's box's state: its one row's words, and the picture of the
/// pad's button `badge` at its right, where a pad plays (the button that
/// opens it: Y the sections', View the presets').
pub fn box_state(words: Vec<u8>, badge: Option<&str>, vm: &ViewModel) -> ControlState {
    ControlState {
        list: Some(ListView {
            rows: vec![Row {
                text: words,
                badge: badge.map(|button| crate::icons::pad_texture(&vm.pad_kind, button)),
                ..Row::default()
            }],
            boxed: true,
            ..ListView::default()
        }),
        ..ControlState::default()
    }
}

/// A dropdown's box, fill and rows, in that order, made from the list
/// `list` (its rows' look): the box `[left, top, width]` one row tall, the
/// rows under it, `rows` rows tall at most, and the fill, which draws
/// their frame, behind them.
pub fn make(
    list: &Control,
    parts: Parts,
    [left, top, width]: [i32; 3],
    rows: usize,
) -> [Control; 3] {
    let row = list
        .proto
        .as_deref()
        .map_or(22, |proto| proto.extent.height);
    let make = |tag: &str, top: i32, height: i32, bordered: bool| {
        let mut control: Control = list.clone();
        control.tag = tag.to_string();
        control.extent.left = left;
        control.extent.top = top;
        control.extent.width = width;
        control.extent.height = height;
        control.padding = 0;
        if !bordered {
            control.scrollbar = None;
        }
        if let Some(proto) = control.proto.as_deref_mut() {
            proto.extent.left = left + 4;
            proto.extent.top = top;
            proto.extent.width = width - 8;
            proto.extent.height = row;
        }
        if let Some(bar) = control.scrollbar.as_deref_mut() {
            bar.extent.left = left + width - bar.extent.width;
            bar.extent.top = top;
            bar.extent.height = height;
        }
        control
    };
    let boxed = make(parts.boxed, top, row, false);
    let mut drop = make(parts.drop, top + row, row * rows as i32, true);
    // The fill draws the dropdown's frame, and the rows fill the frame's
    // inside, a whole number of them.
    let mut fill = drop.clone();
    drop.border = None;
    fill.tag = parts.fill.to_string();
    fill.kind = fmt_odyssey::gui::Kind::Label;
    fill.proto = None;
    fill.scrollbar = None;
    fill.hilight = None;
    fill.component = Some(Box::new(fmt_odyssey::gui::Component {
        name: "swatch".into(),
        options: Vec::new(),
    }));
    [boxed, fill, drop]
}

/// The tags of everything `add` adds.
pub const TAGS: [&str; 7] = [
    BOX,
    PREV_PROMPT,
    PREV_ARROW,
    NEXT_ARROW,
    NEXT_PROMPT,
    FILL,
    DROP,
];

/// A trigger's picture's state: dimmed at its end, as nothing moves
/// that way (the stack hides it while the keys play: `Own::prompt`).
pub fn prompt_state(filter: &Filter, sections: &[Section], next: bool) -> ControlState {
    let (first, last) = filter.ends(sections);
    let mut state = ControlState {
        hidden: sections.is_empty(),
        values: filter.pressed.values(next),
        ..ControlState::default()
    };
    state.look.dimmed = if next { last } else { first };
    state
}

/// An arrow's state: there for a click, drawn by `arrow`.
pub fn arrow_state(sections: &[Section]) -> ControlState {
    ControlState {
        hidden: sections.is_empty(),
        ..ControlState::default()
    }
}

/// The box's words for each of `sections`, as the box in `gui` holds
/// them beside the arrow and the pad's button: the name ("Section:
/// Combat" where `PREFIXED` and every name fits so), in a mod's `shorter`
/// wording where it does not fit, and cut where even that does not ("Power
/// wheel and act.").
pub fn labels(
    gui: &Gui,
    textures: &mut dyn crate::draw::Textures,
    source: crate::skin::Source,
    sections: &[String],
    shorter: &super::control_sets::Shorter,
) -> Vec<Vec<u8>> {
    let full: Vec<Vec<u8>> = (sections.iter())
        .map(|name| strings::bytes(&format!("{SECTION}{name}")))
        .collect();
    let Some(proto) = gui.find(BOX).and_then(|filter| filter.proto.as_deref()) else {
        return full;
    };
    let room =
        crate::paint::row_room(textures, proto, false) - proto.extent.height as f32 * BADGE_ROOM;
    let mut fits = |words: &[u8]| {
        crate::paint::row_wide(textures, source, proto, words, &[]).is_none_or(|wide| wide <= room)
    };
    if PREFIXED && full.iter().all(|words| fits(words)) {
        return full;
    }
    sections
        .iter()
        .map(|name| {
            let mut kept = strings::bytes(name);
            if fits(&kept) {
                return kept;
            }
            for words in super::control_sets::row_forms(shorter, &kept) {
                if fits(&words) {
                    return words;
                }
                kept = words;
            }
            while kept.len() > 1 && !fits(&[kept.as_slice(), b"."].concat()) {
                kept.pop();
            }
            // No space left before the mark ("Only in the ." as "Only in
            // the."): the space counts for nothing once cut.
            while kept.len() > 1 && kept.last() == Some(&b' ') {
                kept.pop();
            }
            kept.push(b'.');
            kept
        })
        .collect()
}

/// Makes the dropdown `parts` (its rows, fill and bar) as tall as all
/// `count` of its rows need, by its own rows' height (the fill has no rows
/// of its own), so that it shows every one with no bar where there is
/// room. It stops at `bottom` (its list's foot, or the row of buttons)
/// where there is not, a whole number of rows, and only then scrolls.
pub fn fit_drop(gui: &mut Gui, parts: Parts, count: usize, bottom: i32) {
    let Some(drop) = gui.find(parts.drop) else {
        return;
    };
    let Some(row) = drop.proto.as_deref().map(|proto| proto.extent.height) else {
        return;
    };
    let top = drop.extent.top;
    let room = ((bottom - top - parts.foot) / row.max(1)).max(1) as usize;
    let height = row * count.clamp(1, room) as i32;
    for control in &mut gui.controls {
        if control.tag == parts.drop || control.tag == parts.fill {
            // The fill reaches a little under the last row, so that its
            // rounded foot (`ROUND`) clears the row's words.
            control.extent.height = height
                + if control.tag == parts.fill {
                    parts.foot
                } else {
                    0
                };
            if let Some(bar) = control.scrollbar.as_deref_mut() {
                bar.extent.top = top;
                bar.extent.height = height;
            }
        }
    }
}

/// The dropdown of `parts` (and its fill) under its box, whose left edge
/// and width are `under`: from the box's left edge, at least as wide as
/// the box, and wider where its widest row of `rows` needs it, so that it
/// grows when a longer name comes (a preset the player named, a mod's
/// section) and shrinks back to the box's width when it goes; the whole
/// of it within `[leftmost, rightmost]` (moved left where it would run
/// past `rightmost`).
pub fn fit_width(
    gui: &mut Gui,
    (textures, source): (&mut dyn crate::draw::Textures, crate::skin::Source),
    parts: Parts,
    rows: &[Vec<u8>],
    [under_left, under_width]: [i32; 2],
    [leftmost, rightmost]: [i32; 2],
) {
    let Some(drop) = gui.find(parts.drop) else {
        return;
    };
    let Some(proto) = drop.proto.clone() else {
        return;
    };
    let extent = drop.extent;
    // The room between the rows' frame and their words, either side.
    let inset_left = proto.extent.left - extent.left;
    let inset_right = extent.left + extent.width - proto.extent.left - proto.extent.width;
    let padding = proto.extent.width as f32 - crate::paint::row_room(textures, &proto, false);
    let widest = (rows.iter())
        .map(|words| crate::paint::row_wide(textures, source, &proto, words, &[]).unwrap_or(0.0))
        .fold(0.0, f32::max);
    let most = (rightmost - leftmost).max(1);
    let width = ((widest + DROP_END + padding).ceil() as i32 + inset_left + inset_right)
        .max(under_width)
        .min(most);
    let left = under_left.clamp(leftmost, rightmost - width);
    for control in &mut gui.controls {
        if control.tag == parts.drop || control.tag == parts.fill {
            control.extent.left = left;
            control.extent.width = width;
            if let Some(proto) = control.proto.as_deref_mut() {
                proto.extent.left = left + inset_left;
                proto.extent.width = width - inset_left - inset_right;
            }
            if let Some(bar) = control.scrollbar.as_deref_mut() {
                bar.extent.left = left + width - bar.extent.width;
            }
        }
    }
}

/// The room the pad's button and the arrow take at the box's right, as
/// parts of its height.
pub const BADGE_ROOM: f32 = 1.0 + ARROW_WIDE + 2.0 * ARROW_GAP;
/// Layout pixels a dropdown's row keeps at its end.
const DROP_END: f32 = 8.0;

/// The arrow's width and height, and the room between it and the pad's
/// button or the box's end, as parts of the box's height.
const ARROW_WIDE: f32 = 0.5;
const ARROW_TALL: f32 = 0.3;
const ARROW_GAP: f32 = 0.4;

/// What the filter draws over its controls, from `Screen::quads`:
/// - The arrow in the box, just left of the pad's button (at the box's
///   end while the keys play): down while the dropdown is shut, up while
///   it is open, in the box's words' colour. It is drawn, not a letter of
///   the font, so every font shows it, and it shows while the keys play
///   too, as a click opens the box.
/// - The arrows either side of the box, pointing out, in the same colour,
///   faded at their end.
/// - The heading of `list` a jump landed on, lit in the list's highlight
///   colour and fading (`Filter::flash`).
pub fn quads(
    gui: &Gui,
    filter: &Filter,
    sections: &[Section],
    list: &str,
    pad: bool,
    painter: &crate::paint::Painter,
) -> Vec<crate::draw::Quad> {
    let Some(proto) = gui.find(BOX).and_then(|filter| filter.proto.as_deref()) else {
        return Vec::new();
    };
    if sections.is_empty() {
        return Vec::new();
    }
    let [r, g, b] = words_colour(proto, painter);
    let light = crate::paint::press_light(painter.palette.base);
    let mut out = drop_arrow(proto, filter.drop.open, pad, [r, g, b]);
    if filter.drop.open {
        out.extend(drop_outline(gui, PARTS, [r, g, b]));
    }
    let (first, last) = filter.ends(sections);
    for (tag, at_end, point, on) in [
        (PREV_ARROW, first, Point::Left, false),
        (NEXT_ARROW, last, Point::Right, true),
    ] {
        let Some(arrow) = gui.find(tag) else {
            continue;
        };
        let e = arrow.extent;
        let [w, h] = [e.width as f32, e.height as f32 * 0.8];
        // At its end an arrow is faded, as the trigger's picture is
        // dimmed. Just stepped that way, it is lit and a little larger,
        // easing back (`Pressed`).
        let pressed = filter.pressed.share(on);
        let colour = if at_end {
            [r, g, b, DIM_ARROW]
        } else {
            let [lr, lg, lb] = crate::paint::mix([r, g, b], light, pressed);
            [lr, lg, lb, 1.0]
        };
        out.extend(triangle(
            crate::paint::popped(
                [
                    e.left as f32,
                    e.top as f32 + (e.height as f32 - h) / 2.0,
                    w,
                    h,
                ],
                pressed,
            ),
            point,
            colour,
        ));
    }
    if let Some((heading, alpha)) = filter.flash()
        && let Some(list) = gui.find(list)
        && let Some(row) = list.proto.as_deref()
        && heading >= filter.top
    {
        let e = row.extent;
        let y = e.top + (heading - filter.top) as i32 * e.height;
        if y + e.height <= list.extent.top + list.extent.height {
            let [hr, hg, hb] = light;
            out.push(crate::draw::Quad::solid(
                [e.left as f32, y as f32, e.width as f32, e.height as f32],
                [hr, hg, hb, alpha],
            ));
        }
    }
    out
}

/// Where a triangle points.
#[derive(Clone, Copy)]
enum Point {
    Up,
    Down,
    Left,
    Right,
}

/// A solid triangle filling `[left, top, width, height]`, pointing
/// `point`, as thin strips.
fn triangle(
    [left, top, width, height]: [f32; 4],
    point: Point,
    colour: [f32; 4],
) -> Vec<crate::draw::Quad> {
    let across = matches!(point, Point::Left | Point::Right);
    let length = if across { width } else { height };
    let strips = (length.ceil() as usize).max(3);
    let step = length / strips as f32;
    (0..strips)
        .map(|strip| {
            // The strip's share of the base: whole at the base, none at
            // the tip.
            let from_tip = match point {
                Point::Up | Point::Left => strip as f32 + 1.0,
                Point::Down | Point::Right => (strips - strip) as f32,
            } / strips as f32;
            let at = strip as f32 * step;
            if across {
                let tall = height * from_tip;
                crate::draw::Quad::solid(
                    [
                        left + at,
                        top + (height - tall) / 2.0,
                        step + 0.25,
                        tall.max(1.0),
                    ],
                    colour,
                )
            } else {
                let wide = width * from_tip;
                crate::draw::Quad::solid(
                    [
                        left + (width - wide) / 2.0,
                        top + at,
                        wide.max(1.0),
                        step + 0.25,
                    ],
                    colour,
                )
            }
        })
        .collect()
}

/// Whether the box's words start "Section: ". They do not: the arrow and
/// the box's place say what it is, and the box is shorter so.
pub const PREFIXED: bool = false;

/// Sizes the box to its longest words, the arrow and the pad's button,
/// keeping its right edge, never past `leftmost`; the dropdown and its
/// fill start as wide, and `widen` widens them where a name needs more.
/// Returns the box's left edge.
pub fn fit_box(
    gui: &mut Gui,
    textures: &mut dyn crate::draw::Textures,
    source: crate::skin::Source,
    sections: &[String],
    leftmost: i32,
) -> Option<i32> {
    fit_box_from(gui, (textures, source), sections, leftmost, None, true)
}

/// As `fit_box`, the box and its arrow and trigger's picture starting at
/// `from` where its names leave it the room: wider than they need, so that
/// what stands left of it can stand in the line's middle. Without a pad
/// (`pad` false) the triggers' pictures are not drawn, and the box and its
/// arrows take their room.
pub fn fit_box_from(
    gui: &mut Gui,
    (textures, source): (&mut dyn crate::draw::Textures, crate::skin::Source),
    sections: &[String],
    leftmost: i32,
    from: Option<i32>,
    pad: bool,
) -> Option<i32> {
    // The pager's parts at the right: the trigger's picture at the edge,
    // the arrow, and the box left of them; the same at the left of the
    // box.
    let tall = gui.find(BOX)?.extent.height as f32;
    let [prompt_wide, prompt_tall, arrow_wide, gap] =
        [PROMPT_WIDE, PROMPT_TALL, SIDE_ARROW_WIDE, SIDE_GAP]
            .map(|part| (part * tall).round() as i32);
    let side = if pad {
        prompt_wide + arrow_wide + 2 * gap
    } else {
        arrow_wide + gap
    };
    let outer = gui
        .find(BOX)
        .map(|filter| filter.extent.left + filter.extent.width)?;
    for control in &mut gui.controls {
        if [BOX, DROP, FILL].contains(&control.tag.as_str()) {
            control.extent.width -= side;
            if let Some(proto) = control.proto.as_deref_mut() {
                proto.extent.width -= side;
            }
            if let Some(bar) = control.scrollbar.as_deref_mut() {
                bar.extent.left -= side;
            }
        }
    }
    let leftmost = leftmost + side;
    let filter = gui.find(BOX)?;
    let proto = filter.proto.as_deref()?;
    let extra = proto.extent.width as f32 - crate::paint::row_room(textures, proto, false);
    let widest = (sections.iter())
        .map(|name| {
            let words = if PREFIXED {
                strings::bytes(&format!("{SECTION}{name}"))
            } else {
                strings::bytes(name)
            };
            crate::paint::row_wide(textures, source, proto, &words, &[]).unwrap_or(0.0)
        })
        .fold(0.0, f32::max);
    let inner = (widest + extra + proto.extent.height as f32 * BADGE_ROOM).ceil() as i32;
    let right = filter.extent.left + filter.extent.width;
    let [top, height] = [filter.extent.top, filter.extent.height];
    let left = (right - inner - 8).max(leftmost);
    let left = from.map_or(left, |from| left.min(from + side).max(leftmost));
    for control in &mut gui.controls {
        if [BOX, DROP, FILL].contains(&control.tag.as_str()) {
            let by = left - control.extent.left;
            control.extent.left = left;
            control.extent.width -= by;
            if let Some(proto) = control.proto.as_deref_mut() {
                proto.extent.left += by;
                proto.extent.width -= by;
            }
        }
    }
    let right = outer - side;
    for control in &mut gui.controls {
        let (at, wide, prompt) = match control.tag.as_str() {
            PREV_PROMPT => (left - side, prompt_wide, true),
            PREV_ARROW => (left - gap - arrow_wide, arrow_wide, false),
            NEXT_ARROW => (right + gap, arrow_wide, false),
            NEXT_PROMPT => (outer - prompt_wide, prompt_wide, true),
            _ => continue,
        };
        control.extent.left = at;
        control.extent.width = wide;
        if prompt {
            control.extent.top = top + (height - prompt_tall) / 2;
            control.extent.height = prompt_tall;
        } else {
            control.extent.top = top;
            control.extent.height = height;
        }
    }
    Some(left - side)
}

/// The dropdown's words for each of `sections`, as its rows have room for
/// them once it is as wide as it may be (`widen`): a name that still does
/// not fit is cut, ending in a full stop ("Power wheel and act."), rather
/// than cut off unmarked at the row's end.
pub fn drop_labels(
    gui: &Gui,
    textures: &mut dyn crate::draw::Textures,
    source: crate::skin::Source,
    sections: &[String],
) -> Vec<Vec<u8>> {
    let full = || sections.iter().map(|name| strings::bytes(name)).collect();
    let Some(proto) = gui.find(DROP).and_then(|drop| drop.proto.clone()) else {
        return full();
    };
    let room = crate::paint::row_room(textures, &proto, false) - DROP_END;
    let mut fits = |words: &[u8]| {
        crate::paint::row_wide(textures, source, &proto, words, &[]).is_none_or(|wide| wide <= room)
    };
    sections
        .iter()
        .map(|name| {
            let mut kept = strings::bytes(name);
            if fits(&kept) {
                return kept;
            }
            while kept.len() > 1 && !fits(&[kept.as_slice(), b"."].concat()) {
                kept.pop();
            }
            // No space before the stop.
            while kept.last() == Some(&b' ') {
                kept.pop();
            }
            kept.push(b'.');
            kept
        })
        .collect()
}

/// A dropdown box's words' colour: its prototype's, else the palette's.
pub fn words_colour(proto: &Control, painter: &crate::paint::Painter) -> [f32; 3] {
    match proto.text.as_ref().and_then(|text| text.color) {
        Some(color) => painter.color(Some(color)),
        None => painter.palette.base,
    }
}

/// The arrow in a dropdown's box (`proto`, its one row): just left of the
/// pad's button while a pad plays (`pad`), else at the box's end; down
/// while the dropdown is shut, up while it is `open`. The filter's box
/// has it, and the Layout tab's preset name (`pad_presets`).
pub fn drop_arrow(
    proto: &Control,
    open: bool,
    pad: bool,
    [r, g, b]: [f32; 3],
) -> Vec<crate::draw::Quad> {
    let [left, top, width, tall] = [
        proto.extent.left as f32,
        proto.extent.top as f32,
        proto.extent.width as f32,
        proto.extent.height as f32,
    ];
    let badge = if pad { tall } else { 0.0 };
    let [wide_most, high, gap] = [ARROW_WIDE, ARROW_TALL, ARROW_GAP].map(|part| part * tall);
    let right = left + width - badge - gap;
    let middle = top + tall / 2.0;
    triangle(
        [right - wide_most, middle - high / 2.0, wide_most, high],
        if open { Point::Up } else { Point::Down },
        [r, g, b, 1.0],
    )
}

/// How thick a dropdown's outline is (layout pixels), and how bright
/// beside its box's words' colour: as bright as the box's frame, which
/// the game's edge texture draws in that colour darker (measured, 0.71).
const OUTLINE_WIDTH: f32 = 2.0;
const OUTLINE_SHADE: f32 = 0.71;

/// A thin outline round an open dropdown's fill, in its box's frame's
/// colour, so that it stands apart from the list under it. The fill keeps
/// no frame of its own: the list's frame is far thicker than a row
/// (`make`). Nothing where the fill has a frame.
///
/// The box and the dropdown under it are one piece: while the dropdown is
/// open the box has no frame of its own but a plain shape in the fill's
/// colour (`Dropdown::backed_box`), and one outline runs round both, its
/// top corners and its bottom ones rounded alike (`ROUND`).
pub fn drop_outline(gui: &Gui, parts: Parts, [r, g, b]: [f32; 3]) -> Vec<crate::draw::Quad> {
    let Some(fill) = gui.find(parts.fill).filter(|fill| fill.border.is_none()) else {
        return Vec::new();
    };
    let e = fill.extent;
    let [l, t, w, h] = [e.left as f32, e.top as f32, e.width as f32, e.height as f32];
    let line = OUTLINE_WIDTH;
    let colour = [r * OUTLINE_SHADE, g * OUTLINE_SHADE, b * OUTLINE_SHADE, 1.0];
    let quad = |rect: [f32; 4]| crate::draw::Quad::solid(rect, colour);
    // The box over the dropdown, touching it.
    let over = gui
        .find(parts.boxed)
        .map(|boxed| boxed.extent)
        .filter(|boxed| {
            (boxed.top + boxed.height - e.top).abs() <= 2
                && boxed.left < e.left + e.width
                && boxed.left + boxed.width > e.left
        });
    let Some(boxed) = over else {
        return [
            [l, t, w, line],
            [l, t + h - line, w, line],
            [l, t, line, h],
            [l + w - line, t, line, h],
        ]
        .map(quad)
        .to_vec();
    };
    let [bl, bt, bw] = [boxed.left as f32, boxed.top as f32, boxed.width as f32];
    let br = bl + bw;
    let [dl, dr, foot] = [l, l + w, t + h];
    let round = ROUND;
    let half = line / 2.0;
    let mut out = vec![
        // Across the box's top, and across the dropdown's foot.
        quad([bl + round, bt, bw - 2.0 * round, line]),
        quad([dl + round, foot - line, w - 2.0 * round, line]),
    ];
    for (centre, start) in [
        ([bl + round, bt + round], 270.0_f32),
        ([br - round, bt + round], 0.0),
        ([dr - round, foot - round], 90.0),
        ([dl + round, foot - round], 180.0),
    ] {
        // A faint wider arc under it, which softens its stepped edge as
        // the frame's texture is soft.
        let soft = [colour[0], colour[1], colour[2], 0.35];
        out.extend(corner(centre, round - half, start, line + 1.0, soft));
        out.extend(corner(centre, round - half, start, line, colour));
    }
    // Each side: down the box, a step across where the dropdown is wider
    // or narrower, and down the dropdown.
    for (boxed, drop, outward) in [(bl, dl, -1.0_f32), (br - line, dr - line, 1.0)] {
        if (boxed - drop).abs() < 0.5 {
            out.push(quad([boxed, bt + round, line, foot - round - bt - round]));
            continue;
        }
        let wider = (drop - boxed) * outward > 0.0;
        // Where the step is: the dropdown's top where it is wider (its
        // own top line), else the box's foot.
        let step = if wider { t } else { t - line };
        out.push(quad([boxed, bt + round, line, step + line - bt - round]));
        out.push(quad([
            boxed.min(drop),
            step,
            (boxed - drop).abs() + line,
            line,
        ]));
        out.push(quad([drop, step, line, foot - round - step]));
    }
    out
}

/// A quarter of a circle of `radius` round `centre`, `line` thick: from
/// `start` degrees (clockwise from straight up) a quarter turn on, as
/// short pieces each turned along it (as `paint::ring` draws its own).
fn corner(
    [x, y]: [f32; 2],
    radius: f32,
    start: f32,
    line: f32,
    colour: [f32; 4],
) -> Vec<crate::draw::Quad> {
    const PIECES: usize = 12;
    let step = std::f32::consts::FRAC_PI_2 / PIECES as f32;
    let long = radius * step + 0.75;
    (0..PIECES)
        .map(|piece| {
            let angle = start.to_radians() + (piece as f32 + 0.5) * step;
            let [px, py] = [x + radius * angle.sin(), y - radius * angle.cos()];
            crate::draw::Quad {
                spin: angle,
                ..crate::draw::Quad::solid([px - long / 2.0, py - line / 2.0, long, line], colour)
            }
        })
        .collect()
}

/// Layout pixels the dropdown's fill reaches under its last row
/// (`fit_drop`): room for its rounded foot clear of the row's words.
pub const FOOT_ROOM: i32 = 6;

/// How round a dropdown and its box are at their corners, top and foot
/// alike (layout pixels): as round as the game's frame of a box.
const ROUND: f32 = 13.0;
