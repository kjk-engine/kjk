//! Checks of seats that take time to get into and out of.

use collision::{BoxWorld, Solid};
use record::parse_record_toml;
use sim::Command;
use sim::action::Action;
use sim::buttons;
use sim::probe::{Checks, check};
use sim_core::universe::CellFrame;
use sim_core::{InternId, Medium};
use sim_world::craft::SeatState;
use vehicle_api::VehicleCatalog;

use crate::{
    BIKE, CELL, COURIER, Drive, TICK_MS, ahead, checked, goes_on_from_here, ground, length,
    level_on, orders, soles, vehicles,
};

impl Drive {
    /// The seat `nth` of the vehicle.
    fn state_of(&mut self, nth: usize) -> Result<SeatState, String> {
        let seats = self.state()?.seats.ok_or("the vehicle has no seats")?;
        seats
            .0
            .get(nth)
            .copied()
            .ok_or("there is no such seat".into())
    }

    /// Lets the time go by that somebody still needs to get in or out. It is over after three
    /// seconds at most.
    pub fn finishes(&mut self) {
        for _ in 0..3_000 / TICK_MS {
            let seats = self.state().ok().and_then(|state| state.seats);
            if !seats.is_some_and(|seats| seats.0.iter().any(SeatState::is_busy)) {
                break;
            }
            self.step(Command::default(), None);
        }
    }
}

/// How long the record says that it takes to get onto the bike and off it, in milliseconds.
const ON_MS: u32 = 900;
const OFF_MS: u32 = 800;

/// The player sits on the bike at once, but it only listens when the player has got on. A game
/// that is saved in between goes on the same way.
fn gets_on() -> Result<String, String> {
    let mut drive = Drive::bike()?;
    let vehicle = drive.craft;
    drive.step(ahead(1.0), Some(Action::EnterSeat { vehicle, seat: 0 }));
    drive.seated(0)?;
    let first = drive.state_of(0)?.busy_ms;
    let mut waits_ms = TICK_MS;
    while drive.state_of(0)?.is_busy() && waits_ms < 3_000 {
        drive.step(ahead(1.0), None);
        waits_ms += TICK_MS;
    }
    let still = length(drive.body()?.body.vel);
    drive.run(ahead(1.0), 1.0);
    let goes = length(drive.body()?.body.vel);
    let mut other = Drive::bike()?;
    other.step(
        ahead(1.0),
        Some(Action::EnterSeat {
            vehicle: other.craft,
            seat: 0,
        }),
    );
    other.run(ahead(1.0), 0.3);
    let saved = goes_on_from_here(&mut other, ahead(1.0))?;
    check(
        u32::from(first) == ON_MS - TICK_MS
            && waits_ms.abs_diff(ON_MS) <= TICK_MS
            && still < 0.1
            && goes > 5.0,
        format!(
            "it took {waits_ms} ms to get on. The bike went {still:.2} m/s until then and {goes:.1} m/s one second later. A game that was saved on the way is {saved}"
        ),
    )
}

/// The player gets off a bike that stands. The seat says from the start to which exit the player
/// goes, and the player stands there at the end.
fn gets_off() -> Result<String, String> {
    let mut drive = Drive::riding()?;
    drive.run(Command::default(), 0.5);
    let press = Command {
        buttons: buttons::USE,
        ..ahead(1.0)
    };
    drive.step(press, None);
    let begins = drive.state_of(0)?;
    let mut waits_ms = TICK_MS;
    while drive.seat()?.is_some() && waits_ms < 3_000 {
        drive.step(ahead(1.0), None);
        waits_ms += TICK_MS;
    }
    let after = drive.state_of(0)?;
    let (at, bike) = (soles(&drive.character()?), drive.body()?.body);
    let side = at[1] - bike.pos.metres_f32()[1];
    check(
        begins.leaving == Some(0)
            && begins.occupant.is_some()
            && waits_ms.abs_diff(OFF_MS) <= 2 * TICK_MS
            && after
                == SeatState {
                    aim: after.aim,
                    ..SeatState::default()
                }
            && (side - 1.2).abs() < 0.1
            && length(bike.vel) < 0.1,
        format!(
            "the player goes to the exit {:?} and stands {side:.2} m to the left of the bike after {waits_ms} ms",
            begins.leaving
        ),
    )
}

/// A record that names an animation without its time is refused, and so is one with three hands.
fn wrong_records() -> Result<String, String> {
    let says = |fields: &str| -> Result<String, String> {
        let text = format!("schema = 1\nrecord = \"{BIKE}\"\n[fields.seats.pilot{fields}\n");
        let own = parse_record_toml(&text, "seats.rec.toml")?;
        let records = vehicle_builtin::records()?.with(&[("probe.seats".to_string(), own)])?;
        Ok(checked(&records).err().unwrap_or_else(String::new))
    };
    let no_time = says("]\nleave = \"kjk.vehicles:anim/dismount\"\nleave_ms = 0")?;
    let hands = says(".ik]\nhands_at = [[0, 0, 0], [0, 1, 0], [0, 2, 0]]")?;
    check(
        no_time.contains("seats.pilot.leave")
            && no_time.contains("leave_ms")
            && hands.contains("seats.pilot.ik.hands_at"),
        format!("\"{no_time}\" and \"{hands}\""),
    )
}

/// A mod with a third seat on the bike and with a small ship of its own.
const MORE_SEATS: &str = r#"
schema = 1

[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields.seats.sidecar]
order = 2
kind = "passenger"
at = [-0.75, 0.9, 0.2]

[[records]]
record = "probe.seats:vehicle/skiff"
[records.fields]
name = "Skiff"
mass_kg = 5000
hull = [{ at = [0.0, 0.0, 0.0], half = [2.0, 1.0, 1.0] }]
tuning = { vacuum = "kjk.vehicles:handling/courier_space" }
[records.fields.seats.pilot]
kind = "pilot"
at = [1.0, 0.0, 0.0]
channels = ["flight"]
"#;
const SKIFF: &str = "probe.seats:vehicle/skiff";

fn with_more_seats() -> Result<VehicleCatalog, String> {
    let own = parse_record_toml(MORE_SEATS, "seats.rec.toml")?;
    checked(&vehicle_builtin::records()?.with(&[("probe.seats".to_string(), own)])?)
}

/// Saves the game and loads it with the vehicles `catalog`.
fn loaded_with(drive: &mut Drive, catalog: VehicleCatalog) -> Result<(), String> {
    drive.level = level_on(ground(), catalog)?;
    orders::reload(drive)
}

/// Somebody sits in a seat of a mod, and the game is loaded without this mod. The character takes
/// another seat of the bike. When the whole vehicle is gone, the character stands on the ground,
/// or drifts in space.
fn seat_is_gone() -> Result<String, String> {
    let at = [0.0, 2.0, 0.9];
    let mut bike = Drive::with(BIKE, at, false, (ground(), with_more_seats()?))?;
    bike.enter(2);
    bike.seated(2)?;
    loaded_with(&mut bike, vehicles()?)?;
    bike.run(Command::default(), 0.1);
    let other = bike.seat()?;
    let press = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    bike.step(press, None);
    bike.finishes();
    // The character leaves the seat in the tick after that.
    bike.step(Command::default(), None);
    let gets_off = bike.seat()?.is_none();

    let mut ground_skiff = Drive::with(SKIFF, at, false, (ground(), with_more_seats()?))?;
    ground_skiff.enter(0);
    ground_skiff.seated(0)?;
    loaded_with(&mut ground_skiff, vehicles()?)?;
    ground_skiff.run(Command::default(), 0.5);
    let from = soles(&ground_skiff.character()?);
    ground_skiff.run(ahead(1.0), 1.0);
    let to = soles(&ground_skiff.character()?);
    let walked = length(std::array::from_fn(|axis| to[axis] - from[axis]));

    let mut skiff = Drive::with(SKIFF, at, true, (ground(), with_more_seats()?))?;
    skiff.enter(0);
    skiff.seated(0)?;
    loaded_with(&mut skiff, vehicles()?)?;
    skiff.run(Command::default(), 0.1);
    let player = skiff.player;
    let on = skiff.universe.craft(player).and_then(|own| own.attached);
    let on = on.and_then(|on| skiff.universe.craft(on.parent)?.body);
    let adrift = InternId::of("kjk.vehicles:object/person_adrift");
    let drifts = on.is_some_and(|on| on.class == adrift);
    check(
        other == Some(0) && gets_off && walked > 1.0 && drifts,
        format!(
            "the player sat in seat {other:?} of the bike and got off: {gets_off}. Without the vehicle the player walked {walked:.1} m on the ground, and drifted in space: {drifts}"
        ),
    )
}

/// A vehicle of an old saved game gets the seats that a mod added to it later.
fn seat_is_new() -> Result<String, String> {
    let mut drive = Drive::bike()?;
    loaded_with(&mut drive, with_more_seats()?)?;
    drive.enter(2);
    let seat = drive.seat()?;
    check(seat == Some(2), format!("the player sits in seat {seat:?}"))
}

/// A courier in space floats beside a platform, and the platform is 1 m higher than the lowest
/// part of its hull. There is nothing to stand on at the other sides.
fn gets_out_at_a_platform() -> Result<String, String> {
    let platform = Solid::level([-5.5, -1.1, -1.5], [15.5, 15.6, 0.0]);
    let level = level_on(BoxWorld::new().with(platform), vehicles()?)?;
    let mut frame = CellFrame::root(CELL);
    frame.medium = Medium::Vacuum;
    let mut drive = Drive::in_frame(level, frame, 1)?.parked(COURIER, [-6.5, -4.4, 1.0], true)?;
    drive.enter(0);
    drive.seated(0)?;
    let press = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    drive.step(press, None);
    drive.finishes();
    drive.run(Command::default(), 1.0);
    let (seat, state) = (drive.seat()?, drive.character()?);
    let at = soles(&state);
    check(
        seat.is_none() && state.ground.is_some() && at[2].abs() < 0.02 && at[1] > -1.1,
        format!("in {seat:?}, with the soles at {at:.2?}"),
    )
}

pub fn probes() -> Checks {
    vec![
        ("getting onto a bike takes time", gets_on()),
        ("getting off a bike takes time", gets_off()),
        (
            "getting out of a ship beside a platform",
            gets_out_at_a_platform(),
        ),
        ("wrong records of seats", wrong_records()),
        ("a seat of a mod that is gone", seat_is_gone()),
        ("a new seat in an old saved game", seat_is_new()),
    ]
}
