//! A drawing module that reads everything of `kjk.view_vehicle@1`, for the checks of the vehicles
//! (`vehicle_probes::display`).
//!
//! It writes each row that it reads as a line of numbers and names to a key. The checks compare
//! the lines with what the game has. It also calls functions with wrong numbers, and it puts the
//! camera behind the vehicle.

#![no_std]

use core::fmt::{self, Write};

// The guests' panic handler.
use kit as _;

use mod_abi::NO_ID;
use mod_abi::vehicle::PartFacts;
use mod_abi::view::host;
use mod_abi::view_vehicle::{
    CraftCamera, MOST_VIEW_NAME, ViewCraft, ViewLane, ViewPlace, camera_axes, view_vehicle,
};

mod_abi::export_view_mod!();

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_init() {}

/// A number that no vehicle and no record has.
const NOBODY: u32 = 0x3fff_ffff;

struct Text {
    bytes: [u8; 200],
    len: usize,
}

impl Text {
    fn of(parts: fmt::Arguments<'_>) -> Text {
        let mut text = Text {
            bytes: [0; 200],
            len: 0,
        };
        let _ = text.write_fmt(parts);
        text
    }

    fn get(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("?")
    }
}

impl Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let place = self.bytes.get_mut(self.len..self.len + text.len());
        place.ok_or(fmt::Error)?.copy_from_slice(text.as_bytes());
        self.len += text.len();
        Ok(())
    }
}

fn say(key: &str, text: fmt::Arguments<'_>) {
    host::set_bus_str(key, Text::of(text).get());
}

/// A row of a list. The first eight have a key each.
fn row(list: &str, nth: usize, text: fmt::Arguments<'_>) {
    if nth < 8 {
        say(Text::of(format_args!("{list}_{nth}")).get(), text);
    }
}

/// The name of a record, or `-`.
struct Name {
    number: u64,
    text: [u8; MOST_VIEW_NAME],
}

impl Name {
    fn of(number: u64) -> Name {
        Name {
            number,
            text: [0; MOST_VIEW_NAME],
        }
    }

    fn get(&mut self) -> &str {
        view_vehicle::name(self.number, &mut self.text).unwrap_or("-")
    }
}

fn thousandths(share: f32) -> i32 {
    (share * 1_000.0) as i32
}

fn whole(numbers: [f32; 3]) -> [i32; 3] {
    numbers.map(|number| number as i32)
}

fn vehicles() {
    match view_vehicle::seat() {
        Some(seat) => say(
            "seat",
            format_args!(
                "{} {} {} {} {} {} {} {} {:?} {}",
                seat.craft,
                seat.nth,
                seat.state,
                seat.target,
                thousandths(seat.lock),
                seat.sensors_m as i32,
                seat.speed as i32,
                seat.top_speed as i32,
                seat.pips,
                Name::of(seat.vehicle).get(),
            ),
        ),
        None => say("seat", format_args!("none")),
    }
    let mut crafts = [ViewCraft::default(); 8];
    let crafts = view_vehicle::crafts(0, &mut crafts);
    say("crafts", format_args!("{}", crafts.len()));
    for (nth, craft) in crafts.iter().enumerate() {
        // Each row is the same when it is read alone.
        let is_same = view_vehicle::craft(craft.craft).as_ref() == Some(craft);
        row(
            "craft",
            nth,
            format_args!(
                "{} {} {} {} {} {:?} {:?} {} {:?} {:?} {}{}",
                craft.craft,
                craft.level,
                craft.state,
                craft.sides,
                thousandths(craft.hull),
                craft.shield.map(thousandths),
                whole(craft.at),
                craft.reach_m as i32,
                craft.turn.map(thousandths),
                whole(craft.vel),
                Name::of(craft.vehicle).get(),
                if is_same { "" } else { " differs" },
            ),
        );
    }
    // The second page begins where the first one ends.
    let mut parts = [PartFacts::default(); 3];
    let mut first = 0;
    loop {
        let page = view_vehicle::parts(first, &mut parts);
        for (nth, part) in page.iter().enumerate() {
            row(
                "part",
                first as usize + nth,
                format_args!(
                    "{} {} {} {} {}",
                    part.instance,
                    part.integrity,
                    part.heat,
                    part.state,
                    Name::of(part.part).get(),
                ),
            );
        }
        first += page.len() as u32;
        if page.len() < 3 {
            break;
        }
    }
    say("parts", format_args!("{first}"));
}

fn stars() {
    let Some(space) = view_vehicle::space() else {
        say("space", format_args!("none"));
        return;
    };
    say(
        "space",
        format_args!(
            "{} {} {} {} {} {:?} {} / {} / {}",
            space.ship.craft as i32,
            space.ship.journey,
            space.ship.left_ms,
            space.ship.near_km as i32,
            space.has_place,
            space.at_km.map(|km| km as i64),
            space.galaxy_ms,
            Name::of(space.ship.system).get(),
            Name::of(space.ship.near).get(),
        ),
    );
    for (list, system) in [("system", 0), ("place", space.ship.system)] {
        let mut places = [ViewPlace::default(); 32];
        let places = view_vehicle::places(system, 0, &mut places);
        say(
            if system == 0 { "systems" } else { "places" },
            format_args!("{}", places.len()),
        );
        for (nth, place) in places.iter().enumerate() {
            row(
                list,
                nth,
                format_args!(
                    "{} {} {:?} {} {} / {}",
                    place.kind,
                    place.state,
                    place.at_km.map(|km| km as i64),
                    place.radius_km as i64,
                    Name::of(place.place).get(),
                    Name::of(place.parent).get(),
                ),
            );
        }
    }
    let mut lanes = [ViewLane::default(); 32];
    let count = view_vehicle::lanes(0, 0, &mut lanes).len();
    let lanes = view_vehicle::lanes(space.ship.system, 0, &mut lanes);
    say("lanes", format_args!("{count} {}", lanes.len()));
    for (nth, lane) in lanes.iter().enumerate() {
        row(
            "lane",
            nth,
            format_args!(
                "{} {} {} / {}",
                lane.danger,
                lane.is_one_way,
                Name::of(lane.from).get(),
                Name::of(lane.to).get(),
            ),
        );
    }
}

/// Everything here is wrong in some way, and the host answers that there is nothing.
fn wrong() -> [bool; 9] {
    let camera = CraftCamera {
        at: [-20.0, 0.0, 8.0],
        blend: 1.0,
        ..CraftCamera::default()
    };
    let mut crafts = [ViewCraft::default(); 2];
    let mut places = [ViewPlace::default(); 2];
    [
        view_vehicle::craft(NOBODY).is_some(),
        view_vehicle::craft(NO_ID).is_some(),
        !view_vehicle::crafts(1_000, &mut crafts).is_empty(),
        !view_vehicle::places(u64::from(NOBODY), 0, &mut places).is_empty(),
        Name::of(u64::from(NOBODY)).get() != "-",
        view_vehicle::camera(&CraftCamera {
            at: [f32::NAN, 0.0, 0.0],
            ..camera
        }),
        view_vehicle::camera(&CraftCamera {
            look: camera.at,
            ..camera
        }),
        view_vehicle::camera(&CraftCamera { fov: 5.0, ..camera }),
        view_vehicle::camera(&CraftCamera {
            axes: camera_axes::MAX + 1,
            ..camera
        }),
    ]
}

#[unsafe(no_mangle)]
pub extern "C" fn kjk_view_frame() {
    vehicles();
    stars();
    let wrong = wrong().iter().filter(|is_answered| **is_answered).count();
    say("wrong", format_args!("{wrong}"));
    let is_set = view_vehicle::camera(&CraftCamera {
        at: [-20.0, 0.0, 8.0],
        fov: 70.0,
        blend: 0.5,
        axes: camera_axes::LEVEL,
        ..CraftCamera::default()
    });
    host::set_bus_bool("camera", is_set);
}
