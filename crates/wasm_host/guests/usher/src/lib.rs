//! A guest that uses every function of `kjk.view_tables@1`, for the checks of the session layer
//! (`session::screen_probes`).
//!
//! The first actor of the event `test.open` is a player. The guest opens its screen `market` for
//! that player. It answers when the screen asks for rows, and it closes the screen when the
//! player uses the button `close`. Under the name of each event it keeps how many players had the
//! screen open then.

#![no_std]

// The guests' panic handler.
use kit as _;

use mod_abi::interop::{Event, SCOPE_HOST, Value, fact, store};
use mod_abi::screens::sim_screens as screens;
use mod_abi::screens::{Cell, PageWriter, Viewer};
use mod_abi::wasm::SIM_ERR_INVALID_CMD;

mod_abi::export_io_buffer!();

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// How many rows the table `goods` has.
const GOODS: u32 = 30;

fn whole(payload: &[u8], name: &str) -> u32 {
    let number = fact(payload, name).and_then(|text| text.parse().ok());
    number.unwrap_or(0)
}

/// Sends the rows that the screen asks for.
fn send(who: u32, first: u32, rows: u32) -> Result<(), i32> {
    let mut room = [0; 2_048];
    let mut page = PageWriter::new(&mut room, "goods", first, GOODS).ok_or(SIM_ERR_INVALID_CMD)?;
    for row in first..(first + rows).min(GOODS) {
        let cells = [
            Cell::Text("Spice"),
            Cell::Number(i64::from(row) * 10),
            Cell::Decimal(0.5),
            Cell::Icon("ip_spice"),
            Cell::Line(row),
            Cell::Empty,
        ];
        if !page.row(i64::from(row) - 5, &cells) {
            return Err(SIM_ERR_INVALID_CMD);
        }
    }
    screens::send_page(who, page.finish())
}

fn heard(event: &Event<'_>) -> Result<(), i32> {
    let [who, about] = event.actors();
    let who = who.unwrap_or(0);
    match event.topic {
        "test.open" => {
            screens::open(who, "market", about)?;
            screens::set_value(who, "credits", Value::Int(250))?;
            screens::set_value(who, "title", Value::Text("Market"))?;
            return send(who, 0, 3);
        }
        "screen.page.asked" => {
            let [first, rows] = ["first", "rows"].map(|name| whole(event.payload, name));
            send(who, first, rows)?;
        }
        "screen.pressed" if fact(event.payload, "control") == Some("close") => {
            screens::close(who)?;
        }
        _ => {}
    }
    let mut all = [Viewer::default(); 4];
    let viewers = screens::viewers("market", &mut all)?;
    let is_right = |viewer: &&Viewer| viewer.who == who && Some(viewer.about) == about;
    let count = viewers.iter().filter(is_right).count();
    store::set(SCOPE_HOST, event.topic, Value::Int(count as i64))
}

/// # Safety
/// The host calls it with the event at `input`, which has `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_event(input: *const u8, input_len: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: the host wrote `input_len` bytes at `input`.
    let input = unsafe { core::slice::from_raw_parts(input, input_len as usize) };
    match Event::read(input).map(|event| heard(&event)) {
        Some(Ok(())) => 0,
        Some(Err(error)) => error,
        None => -100,
    }
}
