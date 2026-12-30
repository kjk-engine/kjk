//! The scanner display of the mod.
//!
//! `kjk_view_frame` runs once for each picture of the game. While the player sits in a ship with
//! sensors, it lists the nearest ships that the sensors have found: what they are, how far away
//! they are and whether they have cargo. It also marks ships with cargo on the screen. When the
//! customs patrol deals with the player's ship, it shows what the patrol wants.
//!
//! The module writes words, colours and places to keys such as `mod:customs:name_1`. The layout in
//! `ui/vehicle_hud.toml` says which control shows which key. A module like this changes nothing in
//! the game.

#![no_std]

use core::fmt::{self, Write};

use mod_abi::vehicle::contact_level;
use mod_abi::view::host;
use mod_abi::view_vehicle::{MOST_VIEW_NAME, ViewCraft, view_craft, view_seat, view_vehicle};
use mod_abi::{read_u32_le, read_u64_le};

mod_abi::export_view_mod!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The host calls it once when it loads the module. This module has nothing to prepare.
#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_init() {}

/// The place of `customs:notice` in the list `components` of `[view_wasm]`.
const NOTICE: u32 = 0;

/// The keys of a line of the list.
struct Line {
    is_shown: &'static str,
    name: &'static str,
    away: &'static str,
    color: &'static str,
}

const LINES: [Line; 5] = [
    Line {
        is_shown: "shown_1",
        name: "name_1",
        away: "away_1",
        color: "color_1",
    },
    Line {
        is_shown: "shown_2",
        name: "name_2",
        away: "away_2",
        color: "color_2",
    },
    Line {
        is_shown: "shown_3",
        name: "name_3",
        away: "away_3",
        color: "color_3",
    },
    Line {
        is_shown: "shown_4",
        name: "name_4",
        away: "away_4",
        color: "color_4",
    },
    Line {
        is_shown: "shown_5",
        name: "name_5",
        away: "away_5",
        color: "color_5",
    },
];
/// The keys of the marks on ships with cargo.
const MARKS: [&str; 3] = ["cargo_1", "cargo_2", "cargo_3"];

const ENEMY: [f32; 3] = [1.0, 0.32, 0.25];
const FRIEND: [f32; 3] = [0.35, 0.9, 0.5];
const OTHER: [f32; 3] = [0.75, 0.85, 0.95];
/// A ship that the sensors have found but not identified.
const UNKNOWN: [f32; 3] = [0.55, 0.6, 0.65];
const WARNING: [f32; 3] = [1.0, 0.75, 0.2];

/// Words that are put together here. What has no room is left out.
struct Words {
    bytes: [u8; 96],
    len: usize,
}

impl Words {
    fn of(parts: fmt::Arguments<'_>) -> Words {
        let mut words = Words {
            bytes: [0; 96],
            len: 0,
        };
        let _ = words.write_fmt(parts);
        words
    }

    fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl Write for Words {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for letter in text.chars() {
            let end = self.len + letter.len_utf8();
            let place = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
            letter.encode_utf8(place);
            self.len = end;
        }
        Ok(())
    }
}

/// The square root of a number that is not negative.
fn root(of: f32) -> f32 {
    if of <= 0.0 {
        return 0.0;
    }
    // Half of the exponent is a good first guess. Three steps of Newton make it exact enough.
    let mut guess = f32::from_bits((of.to_bits() >> 1) + 0x1fc0_0000);
    for _ in 0..3 {
        guess = 0.5 * (guess + of / guess);
    }
    guess
}

/// How far it is from `from` to `to`, in metres.
fn far(from: [f32; 3], to: [f32; 3]) -> f32 {
    root(
        (0..3)
            .map(|axis| (to[axis] - from[axis]) * (to[axis] - from[axis]))
            .sum(),
    )
}

/// A distance as the player reads it.
fn distance(metres: f32) -> Words {
    let metres = metres as u32;
    if metres < 1_000 {
        Words::of(format_args!("{metres} m"))
    } else {
        Words::of(format_args!(
            "{}.{} km",
            metres / 1_000,
            metres % 1_000 / 100
        ))
    }
}

/// Writes one ship into a line of the list.
fn show(line: &Line, craft: &ViewCraft, away_m: f32) {
    let mut name = [0; MOST_VIEW_NAME];
    let is_known = craft.level >= contact_level::IDENTIFIED;
    let name = if is_known {
        view_vehicle::name(craft.vehicle, &mut name)
    } else {
        None
    };
    let has = |bit| craft.state & bit != 0;
    let what = if has(view_craft::OUT) {
        " (disabled)"
    } else if has(view_craft::CARGO) {
        " (cargo)"
    } else {
        ""
    };
    let words = Words::of(format_args!("{}{what}", name.unwrap_or("Unknown ship")));
    host::set_bus_str(line.name, words.text());
    host::set_bus_str(line.away, distance(away_m).text());
    let color = if !is_known {
        UNKNOWN
    } else if has(view_craft::ENEMY) {
        ENEMY
    } else if has(view_craft::PARTY) {
        FRIEND
    } else {
        OTHER
    };
    host::set_bus_color(line.color, color);
}

/// The list of ships, and the marks on those with cargo.
fn list() {
    let mut crafts = [ViewCraft::default(); 16];
    let crafts = view_vehicle::crafts(0, &mut crafts);
    // The player's own ship is the first one.
    let (own, others) = crafts.split_at(crafts.len().min(1));
    let from = own.first().map_or([0.0; 3], |own| own.at);
    let mut others = others.iter();
    let mut marks = MARKS.iter();
    for line in &LINES {
        let craft = others.next();
        host::set_bus_bool(line.is_shown, craft.is_some());
        let Some(craft) = craft else {
            continue;
        };
        show(line, craft, far(from, craft.at));
        if craft.state & view_craft::CARGO != 0
            && let Some(point) = host::project_to_screen(craft.at).filter(|at| at.in_front())
            && let Some(mark) = marks.next()
        {
            host::bus_pos(mark, point.x, point.y, true);
        }
    }
    hide(marks);
}

fn hide<'a>(marks: impl Iterator<Item = &'a &'static str>) {
    for mark in marks {
        host::bus_pos(mark, 0.0, 0.0, false);
    }
}

/// What the patrol wants from the player's ship. It is false when it wants nothing.
fn warn(ship: u32, now_ms: u64) -> bool {
    let mut is_told = false;
    let mut rows = [0; 512];
    host::for_each_component(NOTICE, &mut rows, |craft, row| {
        let facts = (
            read_u64_le(row, 0),
            read_u32_le(row, 8),
            read_u32_le(row, 12),
        );
        let (Some(until_ms), Some(fine), Some(stage)) = facts else {
            return;
        };
        if craft != ship || until_ms <= now_ms {
            return;
        }
        is_told = true;
        let seconds = (until_ms - now_ms).div_ceil(1_000);
        let (title, words) = if stage == 0 {
            (
                "Customs patrol: stop your ship",
                Words::of(format_args!(
                    "The fine is {fine} credits. You have {seconds} seconds."
                )),
            )
        } else {
            (
                "The customs patrol attacks your ship",
                Words::of(format_args!(
                    "Stop your ship and pay {fine} credits to end the attack."
                )),
            )
        };
        host::set_bus_str("warning", title);
        host::set_bus_str("warning_more", words.text());
        host::set_bus_color("warning_color", if stage == 0 { WARNING } else { ENEMY });
    });
    is_told
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_frame() {
    let Some(frame) = host::read_frame_info_checked() else {
        return;
    };
    let seat = view_vehicle::seat();
    let scanner = seat.filter(|seat| seat.state & view_seat::SENSORS != 0);
    host::set_bus_bool("is_on", scanner.is_some());
    if let Some(seat) = scanner {
        let range = distance(seat.sensors_m);
        let title = Words::of(format_args!("Scanner, range {}", range.text()));
        host::set_bus_str("title", title.text());
        list();
    } else {
        for line in &LINES {
            host::set_bus_bool(line.is_shown, false);
        }
        hide(MARKS.iter());
    }
    let is_told = seat.is_some_and(|seat| warn(seat.craft, frame.view_ms));
    host::set_bus_bool("is_warned", is_told);
}
