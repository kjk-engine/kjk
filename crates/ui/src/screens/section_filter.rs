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
pub const DROP: &str = "LST_SECTIONS";
/// The dark fill under the dropdown, which hides the list under it.
pub const FILL: &str = "LBL_SECTIONS_FILL";
/// The fill's colour.
const FILL_COLOUR: [f32; 3] = [0.0, 0.02, 0.04];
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
pub const PRESS_SECONDS: f32 = 0.18;

/// A pager's side lit as it is pressed: the arrow and the trigger's
/// picture of the side that stepped, in the highlight colour and a
/// little larger, easing back over `PRESS_SECONDS` (`paint::PRESSED`).
/// Only a step that moves lights it; a press again starts it over.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pressed {
    /// The side (on, the next), and how long it has been lit.
    side: Option<(bool, f32)>,
}

impl Pressed {
    /// A step that moved, to the next (`on`) or back.
    pub fn start(&mut self, on: bool) {
        self.side = Some((on, 0.0));
    }

    /// Time passes (`Screen::animate`).
    pub fn tick(&mut self, dt: f32) {
        if let Some((on, lit)) = self.side {
            let lit = lit + dt.max(0.0);
            self.side = (lit < PRESS_SECONDS).then_some((on, lit));
        }
    }

    /// How lit the side is now: 1 as it is pressed, easing to 0.
    pub fn share(&self, on: bool) -> f32 {
        match self.side {
            Some((side, lit)) if side == on => {
                let left = 1.0 - (lit / PRESS_SECONDS).clamp(0.0, 1.0);
                left * left * (3.0 - 2.0 * left)
            }
            _ => 0.0,
        }
    }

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
    /// The dropdown is open.
    pub open: bool,
    /// The row at the list's top, as last told (`Screen::list_scrolled`).
    top: usize,
    /// A jump waiting for the stack: the row to show at the top, and the
    /// cursor's.
    jump: Option<(usize, usize)>,
    /// The dropdown's row to put the cursor on as it opens.
    start: Option<usize>,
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
        self.open = !self.open && !sections.is_empty();
        self.start = self.open.then(|| self.current(sections));
    }

    /// A row of the dropdown chosen: the list jumps there, and the
    /// dropdown closes.
    pub fn chose(&mut self, at: usize, sections: &[Section]) {
        self.jump(at, sections);
        self.open = false;
        self.start = None;
    }

    /// Closes the dropdown; false where it was not open.
    pub fn close(&mut self) -> bool {
        self.start = None;
        std::mem::replace(&mut self.open, false)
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
        Some((DROP, self.start?))
    }

    /// The dropdown's cursor is on `row`.
    pub fn drop_scrolled(&mut self, row: usize) {
        if self.start == Some(row) {
            self.start = None;
        }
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
        ControlState {
            hidden: sections.is_empty(),
            list: Some(ListView {
                rows: vec![Row {
                    text: words,
                    badge: vm
                        .pad_playing
                        .then(|| crate::icons::pad_texture(&vm.pad_kind, BUTTON)),
                    ..Row::default()
                }],
                ..ListView::default()
            }),
            ..ControlState::default()
        }
    }

    /// The fill under the dropdown, while it is open.
    pub fn fill_state(&self) -> ControlState {
        ControlState {
            hidden: !self.open,
            shown_colour: Some(FILL_COLOUR),
            ..ControlState::default()
        }
    }

    /// The dropdown's state: a row a section, the one shown lit. Hidden
    /// while closed.
    pub fn drop_state(&self, sections: &[Section], labels: &[Vec<u8>]) -> ControlState {
        if !self.open {
            return ControlState {
                hidden: true,
                ..ControlState::default()
            };
        }
        let at = self.current(sections);
        ControlState {
            list: Some(ListView {
                rows: (sections.iter().enumerate())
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
                // Every section shows where there is room, with no bar;
                // a bar only where the window is too short for them all.
                bar_while_scrolls: true,
                ..ListView::default()
            }),
            ..ControlState::default()
        }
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
    let filter = make(BOX, top, row, false);
    let mut drop = make(DROP, top + row, row * rows as i32, true);
    // The fill draws the dropdown's frame, and the rows fill the frame's
    // inside, a whole number of them.
    let mut fill = drop.clone();
    drop.border = None;
    fill.tag = FILL.to_string();
    fill.kind = fmt_odyssey::gui::Kind::Label;
    fill.proto = None;
    fill.scrollbar = None;
    fill.hilight = None;
    fill.component = Some(Box::new(fmt_odyssey::gui::Component {
        name: "swatch".into(),
        options: Vec::new(),
    }));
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
/// Combat" where `PREFIXED` and every name fits so), cut where even that
/// does not fit ("Power wheel and act.").
pub fn labels(
    gui: &Gui,
    textures: &mut dyn crate::draw::Textures,
    source: crate::skin::Source,
    sections: &[String],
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

/// Makes the dropdown (and its fill and bar) as tall as all `count` of
/// its sections need, by its own rows' height, so that it shows every one
/// with no bar where there is room. It stops at `bottom` (its list's foot)
/// where there is not, a whole number of rows, and only then scrolls.
pub fn fit_drop(gui: &mut Gui, count: usize, bottom: i32) {
    let Some(drop) = gui.find(DROP) else {
        return;
    };
    let Some(row) = drop.proto.as_deref().map(|proto| proto.extent.height) else {
        return;
    };
    let top = drop.extent.top;
    let room = ((bottom - top) / row.max(1)).max(1) as usize;
    let height = row * count.clamp(1, room) as i32;
    for control in &mut gui.controls {
        if control.tag == DROP || control.tag == FILL {
            control.extent.height = height;
            if let Some(bar) = control.scrollbar.as_deref_mut() {
                bar.extent.top = top;
                bar.extent.height = height;
            }
        }
    }
}

/// Widens the dropdown (and its fill) leftward, keeping its right edge,
/// so that every one of `sections` fits its row beside the scroll bar, up
/// to `leftmost`.
pub fn widen(
    gui: &mut Gui,
    textures: &mut dyn crate::draw::Textures,
    source: crate::skin::Source,
    sections: &[String],
    leftmost: i32,
) {
    let Some(proto) = gui.find(DROP).and_then(|drop| drop.proto.clone()) else {
        return;
    };
    let room = crate::paint::row_room(textures, &proto, false);
    let widest = (sections.iter())
        .map(|name| {
            crate::paint::row_wide(textures, source, &proto, name.as_bytes(), &[]).unwrap_or(0.0)
        })
        .fold(0.0, f32::max);
    let more = (widest + DROP_END - room).ceil() as i32;
    if more <= 0 {
        return;
    }
    for control in &mut gui.controls {
        if control.tag == DROP || control.tag == FILL {
            let left = (control.extent.left - more).max(leftmost);
            let by = control.extent.left - left;
            control.extent.left = left;
            control.extent.width += by;
            if let Some(proto) = control.proto.as_deref_mut() {
                proto.extent.left -= by;
                proto.extent.width += by;
            }
        }
    }
}

/// The room the pad's button and the arrow take at the box's right, as
/// parts of its height.
const BADGE_ROOM: f32 = 1.0 + ARROW_WIDE + 2.0 * ARROW_GAP;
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
    let [left, top, width, tall] = [
        proto.extent.left as f32,
        proto.extent.top as f32,
        proto.extent.width as f32,
        proto.extent.height as f32,
    ];
    let badge = if pad { tall } else { 0.0 };
    let [wide_most, high, gap] = [ARROW_WIDE, ARROW_TALL, ARROW_GAP].map(|part| part * tall);
    let right = left + width - badge - gap;
    let [r, g, b] = match proto.text.as_ref().and_then(|text| text.color) {
        Some(color) => painter.color(Some(color)),
        None => painter.palette.base,
    };
    let middle = top + tall / 2.0;
    let mut out = triangle(
        [right - wide_most, middle - high / 2.0, wide_most, high],
        if filter.open { Point::Up } else { Point::Down },
        [r, g, b, 1.0],
    );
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
            let [lr, lg, lb] = crate::paint::mix([r, g, b], painter.palette.hilight, pressed);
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
            let [hr, hg, hb] = painter.palette.hilight;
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
    // The pager's parts at the right: the trigger's picture at the edge,
    // the arrow, and the box left of them; the same at the left of the
    // box.
    let tall = gui.find(BOX)?.extent.height as f32;
    let [prompt_wide, prompt_tall, arrow_wide, gap] =
        [PROMPT_WIDE, PROMPT_TALL, SIDE_ARROW_WIDE, SIDE_GAP]
            .map(|part| (part * tall).round() as i32);
    let side = prompt_wide + arrow_wide + 2 * gap;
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

/// Stretches the dropdown's fill (its frame and dark ground) rightward to
/// `right`, the right end of the list's rows under it, so that none of
/// the rows' badges shows in halves beside it. The dropdown's rows, their
/// words and the row lit keep where they are, clear of the list's bar.
pub fn fill_to(gui: &mut Gui, right: i32) {
    for control in &mut gui.controls {
        if control.tag == FILL {
            let now = control.extent.left + control.extent.width;
            control.extent.width += (right - now).max(0);
        }
    }
}

/// The right end of the rows of the list `list` (its prototype's), where
/// the dropdown's fill reaches (`fill_to`).
pub fn rows_right(gui: &Gui, list: &str) -> Option<i32> {
    let proto = gui.find(list)?.proto.as_deref()?;
    Some(proto.extent.left + proto.extent.width)
}
