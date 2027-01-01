//! Checks of the ramps between the inside of a ship and the ground that it stands on.
//!
//! The courier has a door on its left side that leads to the foot of its ramp. In these
//! checks it also has stairs on its right side, and the stairs are a part of its inside.

use std::sync::Arc;
pub use vehicle_fixtures::ramps::stands;
pub(crate) use vehicle_fixtures::ramps::{AT_DOOR, BESIDE_RAMP, Place, STAIRS, THROUGH_DOOR};

use collision::Solid;
use sim::action::{Goal, TravelOrder};
use sim::probe::{Checks, check};
use sim::{Command, Level, TickInput, TravelStep, UniverseRecording};

use crate::docks::{ABOARD, level_of};
use crate::guns::put_as;
use crate::travel::{GUEST, Trip, catalogs_with, id, level_for};
use crate::{CELL as FIELD, COURIER, TICKS_A_SECOND, ground};

/// Where the ship stands in the area.
const SHIP_AT: [f32; 2] = [20.0, 0.0];

/// How deep the floor of the ship is under its middle, and the ground, in metres.
const FLOOR_M: f32 = -1.0;
const GROUND_M: f32 = -2.15;

const SITE: &str = "probe.lane:site/field";

pub(crate) fn field() -> Result<Level, String> {
    Trip::area("field", ground())
}

/// Whether two places are the same to within 60 cm. The players walk with some speed, and the
/// steps of the stairs are 60 cm long.
pub(crate) fn is_at((cell, at): Place, wanted: Place) -> bool {
    let off: [f32; 3] = std::array::from_fn(|axis| at[axis] - wanted.1[axis]);
    cell == wanted.0 && crate::length(off) < 0.6
}

/// Over the ramp and the stairs of a ship that has landed, in both directions.
fn out_and_in() -> Result<String, String> {
    let mut trip = Trip::landed(field()?)?;
    let ramps = trip.ramps();
    let found = trip.goes_round(|_| Ok(()))?;
    trip.is_steered()?;
    let [x, y] = SHIP_AT;
    let wanted = [
        (FIELD, [x + 3.0, y + 4.3, 0.0]),
        (ABOARD, [1.0, -5.3, GROUND_M]),
        (FIELD, [x + 1.0, y - 5.5, 0.0]),
        (ABOARD, [3.0, 2.9, FLOOR_M]),
    ];
    let end = trip.guest_place()?;
    let right = (found.iter().zip(wanted)).all(|(found, wanted)| is_at(*found, wanted));
    check(
        ramps == 2 && right && end.0 == ABOARD,
        format!(
            "{ramps} ramps are down. The second player came out at {}, and stands at {:.2?} in the end",
            found
                .map(|(cell, at)| format!("{at:.2?} in {}", cell.0))
                .join(", at "),
            end.1
        ),
    )
}

/// The ramp is up as soon as the ship gets ready to leave. Who is outside stays there and
/// gets in again when the ship has come back.
fn left_behind() -> Result<String, String> {
    let mut trip = Trip::landed(field()?)?;
    trip.walks(AT_DOOR)?;
    trip.walks(THROUGH_DOOR)?;
    trip.goes(Goal::Launch)?;
    trip.fly(Command::default(), 0.5)?;
    let ready = trip.ramps();
    // It is up, so nobody gets in.
    let shut_out = trip.walks_over(&[BESIDE_RAMP]).is_ok() && trip.walks([23.0, 3.6])?.0 == FIELD;
    trip.order(TravelOrder::Stop)?;
    trip.fly(Command::default(), 0.5)?;
    let stopped = trip.ramps();
    let (back_in, _) = trip.guest_place()?;
    if back_in == ABOARD {
        trip.walks(AT_DOOR)?;
        trip.walks(THROUGH_DOOR)?;
    }
    trip.walks(BESIDE_RAMP)?;
    trip.goes(Goal::Launch)?;
    trip.until_told(12.0, TravelStep::Risen(id(crate::travel::DANTOOINE)))?;
    let away = trip.ramps();
    let (alone, _) = trip.guest_place()?;
    trip.goes(Goal::Land(id(SITE)))?;
    trip.until_told(15.0, TravelStep::Landed(id(SITE)))?;
    trip.fly(Command::default(), 2.0)?;
    let landed = trip.ramps();
    // To the foot of the ramp at the landing place, which is at -60, -60.
    let (home, at) = trip.walks_over(&[[-40.0, -40.0], [-57.0, -51.0], [-57.0, -56.6]])?;
    trip.is_steered()?;
    check(
        [ready, stopped, away, landed] == [0, 2, 0, 2]
            && shut_out
            && back_in == ABOARD
            && alone == FIELD
            && home == ABOARD,
        format!(
            "{ready} ramps are down while the ship gets ready, {stopped} after the order was taken back, {away} in space and {landed} after the landing. Nobody got in over a ramp that is up: {shut_out}. The second player got in when it came down again: {}. They stayed in the area when the ship left: {}, and then got in at {at:.2?}: {}",
            back_in == ABOARD,
            alone == FIELD,
            home == ABOARD
        ),
    )
}

/// Another ship stands in front of the ramp, or the ground there is higher than it should be.
fn no_room() -> Result<String, String> {
    let mut blocked = Trip::landed(field()?)?;
    put_as(
        &mut blocked.drive,
        COURIER,
        [23.0, 13.5, 2.2],
        (-90.0, [0.0; 3]),
        |_| {},
    )?;
    blocked.fly(Command::default(), 0.5)?;
    blocked.walks(AT_DOOR)?;
    let (stays, at) = blocked.walks([3.0, 3.9])?;

    let terrace = Solid::level([22.0, 3.6, 0.0], [27.0, 9.0, 0.7]);
    let mut high = Trip::landed(Trip::area("terrace", ground().with(terrace))?)?;
    high.walks(AT_DOOR)?;
    let (out, on) = high.walks(THROUGH_DOOR)?;
    let (back, inside) = high.walks([23.0, 3.7])?;
    check(
        stays == ABOARD
            && out == FIELD
            && (on[2] - 0.7).abs() < 0.05
            && back == ABOARD
            && (inside[2] - FLOOR_M).abs() < 0.05,
        format!(
            "with a ship in front of the ramp the second player stays inside at {at:.2?}: {}. On higher ground they come out at {on:.2?} and go back in to {inside:.2?}",
            stays == ABOARD
        ),
    )
}

/// A ship comes down on uneven ground. A flat rock is under its middle, so its hull stands on the
/// rock and is 30 cm above the rest of the ground. The ramp comes down there too, and people walk
/// out and back in.
fn on_a_rock() -> Result<String, String> {
    let [x, y] = SHIP_AT;
    let rock = Solid::level([x - 1.0, y - 1.0, 0.0], [x + 1.0, y + 1.0, 0.3]);
    let mut trip = Trip::landed(Trip::area("rock", ground().with(rock))?)?;
    trip.walks(AT_DOOR)?;
    let (out, on) = trip.walks(THROUGH_DOOR)?;
    trip.walks(BESIDE_RAMP)?;
    let (back, inside) = trip.walks([BESIDE_RAMP[0], 3.5])?;
    check(
        out == FIELD && on[2].abs() < 0.05 && back == ABOARD,
        format!(
            "the second player comes out at {on:.2?} in {} and goes back in to {inside:.2?} in {}",
            out.0, back.0
        ),
    )
}

/// The same walk is the same after loads, with the cells in the other order, and in a
/// recording.
fn repeats() -> Result<String, String> {
    let mut plain = Trip::landed(field()?)?;
    plain.recording = Some(UniverseRecording::start(&mut plain.drive.universe));
    plain.goes_round(|_| Ok(()))?;
    let mut saved = Trip::landed(field()?)?;
    saved.goes_round(Trip::reload)?;
    let mut turned = Trip::landed(field()?)?;
    turned.backwards = true;
    turned.goes_round(|_| Ok(()))?;
    let recording = plain.recording.take().ok_or("there is no recording")?;
    let level = plain.drive.level.clone();
    let replayed = UniverseRecording::decode(&recording.encode())
        .map_err(|error| error.to_string())?
        .replay(|cell| level_for(cell, &level));
    let why = replayed.as_ref().err().cloned().unwrap_or_else(String::new);
    let [loaded, backwards] = [&saved, &turned].map(|other| other.hash == plain.hash);
    check(
        loaded && backwards && replayed.is_ok(),
        format!(
            "equal after loads {loaded}, with the cells in the other order {backwards}, in a recording of {} ticks {} {why}",
            recording.ticks.len(),
            replayed.is_ok()
        ),
    )
}

/// A courier that is removed when its pilot loses the connection.
const SHORT_STAY: &str = r#"
schema = 1
record = "kjk.vehicles:vehicle/courier"
[fields]
on_disconnect = "despawn"
despawn_after_s = 2
"#;

/// The pilot of a landed ship loses the connection while the second player is inside. The ship
/// stays, and the second player can walk out of it.
fn stays_for_people() -> Result<String, String> {
    let own = [
        ("sites.rec.toml", crate::landing::SITES),
        ("stairs.rec.toml", STAIRS),
        ("short_stay.rec.toml", SHORT_STAY),
    ];
    let (vehicles, universe) = catalogs_with("probe.lane", &own)?;
    let area = level_of("field", ground(), &Arc::new(vehicles));
    let mut trip = Trip::landed(area.with_universe(Arc::new(universe)))?;
    let mut input = TickInput::default();
    input.insert(GUEST, Command::default());
    for _ in 0..4 * TICKS_A_SECOND {
        trip.tick(&input)?;
    }
    let craft = trip.drive.universe.craft(trip.ship);
    let is_there = craft.is_some_and(|craft| craft.body.is_some());
    let inside = trip.guest_place()?.0;
    trip.walks(AT_DOOR)?;
    let (outside, _) = trip.walks(THROUGH_DOOR)?;
    check(
        is_there && inside == ABOARD && outside == FIELD,
        format!(
            "4 s after the pilot was gone the ship was there: {is_there}. The second player walked from the cell {} into the cell {}",
            inside.0, outside.0
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("people walk out of a landed ship and back in", out_and_in()),
        (
            "a ship leaves somebody behind and comes back",
            left_behind(),
        ),
        ("a ramp without room at its foot", no_room()),
        ("the ramp of a ship on uneven ground", on_a_rock()),
        ("a ship whose pilot is gone", stays_for_people()),
        (
            "a walk over ramps that is saved, turned round and replayed",
            repeats(),
        ),
    ]
}
