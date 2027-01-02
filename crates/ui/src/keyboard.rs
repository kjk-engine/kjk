//! The pad's keyboard: keys that a screen with an edit box puts under the
//! box while a pad plays, so that a player with a pad types with the D-pad
//! and A. The save's rename box, the save's name box and character
//! creation's name box show it.
//!
//! - The keys are copies of a button of the screen's own layout, so they
//!   have the game's frames, rounded corners, font and colours, and the
//!   stack gives them its usual sounds: the move sound as the focus comes to
//!   a key, and the click as a key is pressed.
//! - Four rows of ten keys hold the digits, the letters and the marks
//!   `'`, `,`, `.` and `-`. A row of four keys under them holds Caps, Space,
//!   Delete and Done. Caps switches the letters between small and capital
//!   ones. Delete takes away the last letter. Done does what the box's OK
//!   does.
//! - On the pad, X takes away the last letter and Y types a space, wherever
//!   the focus is (`key`).
//! - The keys stand in the area the screen gives (`shape`), as wide as it,
//!   and as tall as fits in it.

use std::sync::atomic::{AtomicU8, Ordering};

use fmt_odyssey::CodePage;
use fmt_odyssey::gui::{Control, Gui, Rect};

use crate::edit::EditBox;
use crate::input::Key;
use crate::paint::ControlState;
use crate::strings;

/// The rows of letter keys, left to right, top to bottom.
const ROWS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl'", "zxcvbnm,.-"];
/// The keys in a row.
const COLUMNS: usize = 10;
/// The bottom row's keys.
pub const CAPS: &str = "BTN_KEYCAPS";
pub const SPACE: &str = "BTN_KEYSPACE";
pub const ERASE: &str = "BTN_KEYERASE";
pub const DONE: &str = "BTN_KEYDONE";
/// The gap between two keys, in layout pixels.
const GAP: i32 = 4;
/// The tallest a key gets, and the least a key's side may be, in layout
/// pixels.
const MOST_TALL: i32 = 40;
const LEAST: i32 = 12;

/// The tag of the letter key at `at` (`ROWS`, read left to right and top to
/// bottom).
pub fn key_tag(at: usize) -> String {
    format!("BTN_KEY{at}")
}

/// The letter key's place for `tag`, if it is one.
fn key_at(tag: &str) -> Option<usize> {
    let at: usize = tag.strip_prefix("BTN_KEY")?.parse().ok()?;
    (at < ROWS.len() * COLUMNS).then_some(at)
}

/// The letter the key at `at` types, a capital one with Caps on.
fn letter(at: usize, caps: bool) -> Option<char> {
    let letter = ROWS.get(at / COLUMNS)?.chars().nth(at % COLUMNS)?;
    Some(if caps {
        letter.to_ascii_uppercase()
    } else {
        letter
    })
}

/// What a press on the keyboard did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    /// A letter or a space was typed, or Caps switched, or a letter taken
    /// away.
    Typed,
    /// Done: the screen does what its OK does.
    Done,
}

/// A screen's keyboard: whether Caps is on.
#[derive(Debug, Default, Clone, Copy)]
pub struct Keyboard {
    pub caps: bool,
}

impl Keyboard {
    /// The keyboard's control `tag`'s state, if it is one of its keys.
    /// `can_done` controls whether the Done key is enabled.
    pub fn state(&self, tag: &str, can_done: bool) -> Option<ControlState> {
        let words = |text: &str| ControlState {
            text: Some(strings::bytes(text)),
            ..ControlState::default()
        };
        if let Some(at) = key_at(tag) {
            let letter = letter(at, self.caps)?;
            return Some(words(&letter.to_string()));
        }
        Some(match tag {
            CAPS => ControlState {
                selected: self.caps,
                ..words(strings::CAPS)
            },
            SPACE => words(strings::SPACE),
            ERASE => words(strings::DELETE),
            DONE => ControlState {
                disabled: !can_done,
                ..words(strings::DONE)
            },
            _ => return None,
        })
    }

    /// A press on the keyboard's control `tag`, typing into `edit`. None
    /// when `tag` is none of its keys.
    pub fn press(&mut self, tag: &str, edit: &mut EditBox) -> Option<Pressed> {
        if let Some(at) = key_at(tag) {
            if let Some(letter) = letter(at, self.caps) {
                edit.type_text(&letter.to_string(), CodePage::Western);
            }
            return Some(Pressed::Typed);
        }
        match tag {
            CAPS => self.caps = !self.caps,
            SPACE => edit.type_text(" ", CodePage::Western),
            ERASE => edit.backspace(),
            DONE => return Some(Pressed::Done),
            _ => return None,
        }
        Some(Pressed::Typed)
    }

    /// The pad's X and Y: a letter taken away from `edit`, or a space typed
    /// into it. True when the key was one of these.
    pub fn key(&mut self, key: Key, edit: &mut EditBox) -> bool {
        match key {
            Key::Primary => edit.backspace(),
            Key::Second => edit.type_text(" ", CodePage::Western),
            _ => return false,
        }
        true
    }

    /// The pad's hints for X and Y (`Screen::pad_hints`).
    pub fn hints() -> Vec<(&'static [&'static str], Vec<u8>)> {
        vec![
            (&["West"][..], strings::bytes(strings::DELETE)),
            (&["North"][..], strings::bytes(strings::SPACE)),
        ]
    }
}

/// How tall the keyboard stands with keys `tall` layout pixels high, from
/// the top of its first row to the foot of its last. The keys are never
/// shorter than 12 pixels or taller than 40.
pub fn rows_height(tall: i32) -> i32 {
    let rows = ROWS.len() as i32 + 1;
    rows * tall.clamp(LEAST, MOST_TALL) + (rows - 1) * GAP
}

/// The keyboard's keys added to `gui` in `area` (layout pixels, as its
/// controls' extents), as copies of its button `template`. Where `gui` has
/// several buttons of that name, the copies are of the last one. That is
/// the layout's own button where another layout stands under it (the
/// stack's `beneath`). Five rows of keys fill the area's height, and each
/// key is at most half again as wide as it is tall, so the keys stand
/// centred across a wide area. The keys move their focus by where they
/// stand. Nothing is added when `gui` has no such button, or when the keys
/// would not fit.
pub fn shape(gui: &mut Gui, template: &str, area: Rect) {
    let Some(template) = gui
        .walk()
        .filter(|control| control.tag == template)
        .last()
        .cloned()
    else {
        return;
    };
    let columns = COLUMNS as i32;
    let tall = ((area.height - 4 * GAP) / 5).min(MOST_TALL);
    let wide = ((area.width - (columns - 1) * GAP) / columns).min(tall * 3 / 2);
    let tall = tall.min(wide);
    if wide < LEAST || tall < LEAST {
        return;
    }
    let left = area.left + (area.width - (columns * wide + (columns - 1) * GAP)) / 2;
    let first_id = gui.walk().map(|control| control.id).max().unwrap_or(0) + 1;
    let key = |tag: String, id: i32, [x, y, width]: [i32; 3]| Control {
        tag,
        id,
        moveto: None,
        extent: Rect {
            left: x,
            top: y,
            width,
            height: tall,
        },
        ..template.clone()
    };
    for at in 0..ROWS.len() * COLUMNS {
        let (row, column) = ((at / COLUMNS) as i32, (at % COLUMNS) as i32);
        let place = [
            left + column * (wide + GAP),
            area.top + row * (tall + GAP),
            wide,
        ];
        gui.controls
            .push(key(key_tag(at), first_id + at as i32, place));
    }
    // The bottom row: Caps, Space, Delete and Done. Space and Delete take
    // the room of three letter keys, the others two each, so that Delete's
    // word fits in the smallest window too.
    let top = area.top + ROWS.len() as i32 * (tall + GAP);
    let span = |keys: i32| keys * wide + (keys - 1) * GAP;
    let mut x = left;
    for (at, (tag, keys)) in [(CAPS, 2), (SPACE, 3), (ERASE, 3), (DONE, 2)]
        .into_iter()
        .enumerate()
    {
        let id = first_id + (ROWS.len() * COLUMNS + at) as i32;
        gui.controls
            .push(key(tag.to_string(), id, [x, top, span(keys)]));
        x += span(keys) + GAP;
    }
}

/// Whom a layout was last shaped for: nobody yet, the mouse and the keys,
/// or a pad. A screen whose layout differs while a pad plays keeps one, and
/// asks it whether to shape its layout again (`Screen::reshapes`).
#[derive(Debug, Default)]
pub struct ShapedFor(AtomicU8);

impl ShapedFor {
    const MOUSE: u8 = 1;
    const PAD: u8 = 2;

    fn of(pad: bool) -> u8 {
        if pad {
            ShapedFor::PAD
        } else {
            ShapedFor::MOUSE
        }
    }

    /// The layout was just shaped, for a pad or not (`Screen::shape`).
    pub fn set(&self, pad: bool) {
        self.0.store(ShapedFor::of(pad), Ordering::Relaxed);
    }

    /// The layout was shaped for the other way of playing.
    pub fn stale(&self, pad: bool) -> bool {
        let shaped = self.0.load(Ordering::Relaxed);
        shaped != 0 && shaped != ShapedFor::of(pad)
    }
}

/// The first letter key, where a screen puts the focus as it opens with the
/// keyboard.
pub fn first_key() -> &'static str {
    "BTN_KEY10"
}
