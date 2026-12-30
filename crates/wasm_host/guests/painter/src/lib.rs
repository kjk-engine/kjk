//! A drawing module that uses every function of `kjk.view_tables@1`, for the checks of the screens
//! (`session::screen_probes`).
//!
//! It opens its screen when none is open, fills a table of it, and closes it when the player chose
//! the row with the key [`LAST`]. It writes what it reads to keys, and also how many of its wrong
//! calls the host refused.

#![no_std]

// The guests' panic handler.
use kit as _;

use mod_abi::screens::{Cell, MOST_VIEW_TABLE_ROWS, TableState, view_screens as screens};
use mod_abi::view::host;

mod_abi::export_view_mod!();

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_init() {}

const TABLE: &str = "goods";
/// The key of the row that ends the screen.
const LAST: i64 = -7;

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_frame() {
    let mut room = [0; 32];
    let open = screens::open_one(&mut room);
    host::set_bus_str("open", open.unwrap_or(Some("?")).unwrap_or("none"));
    if open == Ok(None) {
        let _ = screens::open("market");
        return;
    }
    let state = screens::table(TABLE);
    let known = state.unwrap_or(None).unwrap_or(TableState::default());
    let numbers = [
        ("rows", known.rows as f32),
        ("first", known.first as f32),
        ("shown", known.shown as f32),
        ("chosen", known.chosen as f32),
        ("chosen_key", known.chosen_key as f32),
        ("is_known", f32::from(u8::from(matches!(state, Ok(Some(_)))))),
    ];
    for (key, number) in numbers {
        host::set_bus_f32(key, number);
    }
    if known.chosen_key == LAST {
        let _ = screens::close();
        return;
    }
    let right = [
        screens::set_len(TABLE, 2),
        screens::set_key(TABLE, 1, LAST),
        screens::set_cell(TABLE, (0, 0), Cell::Text("Spice")),
        screens::set_cell(TABLE, (0, 1), Cell::Icon("ip_spice")),
        screens::set_cell(TABLE, (0, 2), Cell::Number(-4)),
        screens::set_cell(TABLE, (1, 2), Cell::Decimal(2.5)),
        screens::set_cell(TABLE, (1, 0), Cell::Empty),
    ];
    let wrong = [
        screens::open("other-mod:market"),
        screens::open("Not a name"),
        screens::set_len("Not a name", 2),
        screens::set_len(TABLE, MOST_VIEW_TABLE_ROWS + 1),
        screens::set_key(TABLE, MOST_VIEW_TABLE_ROWS, 1),
        screens::set_cell(TABLE, (MOST_VIEW_TABLE_ROWS, 0), Cell::Text("too far down")),
        screens::set_cell(TABLE, (0, 99), Cell::Text("too far to the right")),
        screens::set_cell(TABLE, (0, 0), Cell::Icon("no/icon")),
        screens::set_cell(TABLE, (0, 0), Cell::Decimal(f32::NAN)),
        screens::set_cell(TABLE, (0, 0), Cell::Line(1)),
    ];
    let count = |all: &[Result<(), i32>], is_done: bool| {
        let same = all.iter().filter(|done| done.is_ok() == is_done).count();
        same as f32
    };
    host::set_bus_f32("done", count(&right, true));
    host::set_bus_f32("refused", count(&wrong, false));
}
