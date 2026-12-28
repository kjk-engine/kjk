//! Checks of seats that take time to get into and out of.

use record::parse_record_toml;
use sim::Command;
use sim::action::Action;
use sim::buttons;
use sim::probe::{Checks, check};
use sim_world::craft::SeatState;

use crate::{BIKE, Drive, TICK_MS, ahead, checked, goes_on_from_here, length, soles};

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
        Ok(checked(&records).err().unwrap_or_default())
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

pub fn probes() -> Checks {
    vec![
        ("getting onto a bike takes time", gets_on()),
        ("getting off a bike takes time", gets_off()),
        ("wrong records of seats", wrong_records()),
    ]
}
