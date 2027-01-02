//! Checks of the ports of a station that lead into an area.
//!
//! The station has a hall. A record says that the front port of the station leads to the airlock
//! of the hall. A courier docks there, and the second player walks out of it.

use std::collections::BTreeMap;
use std::sync::Arc;
pub(crate) use vehicle_fixtures::ports::{
    AIRLOCK_AT, COLLAR, HALL, IN_HALL, OUT_OF_HALL, SITE, STATION, TEXT, area, area_with, hall,
};
pub use vehicle_fixtures::ports::{AtBerth, Near, Side, at_berth};

use sim::action::Action;
use sim::probe::{Checks, check};
use sim::{Command, TickInput, UniverseRecording, WorldConfig};
use sim_core::CellId;
use sim_core::math::{Vec3, length, sub};
use sim_core::universe::CellFrame;
use sim_world::notice::Notice;

use crate::CELL as SPACE;
use crate::docks::{ABOARD, FLOOR_M};
use crate::hatches::sent;
use crate::ramps::{AT_DOOR, Place, THROUGH_DOOR, is_at};
use crate::traffic::catalogs;
use crate::travel::{GUEST, PILOT, Trip, level_for};

/// The same station without rooms, as a mod can make it.
const DEPOT: &str = r#"
[[records]]
record = "probe.trade:vehicle/depot"
[records.fields]
name = "Depot"
mass_kg = 4000000
hull = [{ at = [0.0, 0.0, 0.0], half = [38.0, 5.0, 5.0] }]
hull_points = 60000
[records.fields.hardpoints.dock_front]
order = 0
kinds = ["dock"]
size = 3
at = [38.0, 0.0, 0.25]
half = [0.5, 0.8, 1.25]
[records.fields.hardpoints.dock_rear]
order = 1
kinds = ["dock"]
size = 3
at = [-38.0, 0.0, 0.25]
turn_deg = [180.0, 0.0, 0.0]
half = [0.5, 0.8, 1.25]
"#;

/// A pod whose seat has a check.
const GUARDED_POD: &str = r#"
[[records]]
record = "kjk.vehicles:vehicle/escape_pod"
[records.fields.seats.occupant]
check = "asks"
"#;

/// The check lets nobody in until the text `guest` says `all`.
const ASKS: &str = r#"
int StartingConditional()
{
    return GetGlobalString("guest") == "all";
}
"#;

/// So far away from the airlock that the player is not sent the ship behind it.
const FAR_IN_HALL: [f32; 2] = [10.0, 40.0];

/// Where somebody comes out who goes into the hall, and who goes back into the ship. It is right
/// behind the opening.
const COMES_OUT: [Place; 2] = [
    (HALL, [AIRLOCK_AT[0], AIRLOCK_AT[1] + 0.1, 0.0]),
    (ABOARD, [3.0, 2.9, FLOOR_M]),
];

fn there_and_back() -> Result<String, String> {
    let (mut trip, station) = Trip::at_station()?;
    let before = trip.drive.universe.wanted_sites().len();
    trip.docks(station)?;
    // The hall does not run yet, so nobody gets out.
    trip.walks(AT_DOOR)?;
    let (waits, _) = trip.walks([3.0, 3.9])?;
    let closed = trip.doors();
    trip.walks(AT_DOOR)?;
    trip.opens_hall()?;
    // The host stores an area that nobody asks for, so the ship asks for one that runs too.
    let (open, wanted) = (trip.doors(), trip.drive.universe.wanted_sites().len());
    let found = trip.visits(|_| Ok(()))?;
    trip.is_steered()?;
    let right = (found.iter().zip(COMES_OUT)).all(|(found, wanted)| is_at(*found, wanted));
    check(
        before == 0 && waits == ABOARD && [closed, open] == [0, 1] && wanted == 1 && right,
        format!(
            "the ship asks for {before} areas before it docks and for {wanted} when the hall runs. There were {closed} ways out before and {open} after that. The second player came out at {}",
            found
                .map(|(cell, at)| format!("{at:.2?} in {}", cell.0))
                .join(", and at ")
        ),
    )
}

/// The second player is sent the space around the docked ship in the hall too, as long as the ship
/// itself. Its windows are seen from there, and whoever goes back into the ship needs that cell.
fn space_seen_from_hall() -> Result<String, String> {
    let (mut trip, station) = Trip::at_station()?;
    trip.docks(station)?;
    trip.opens_hall()?;
    let mut seen = Vec::new();
    for goal in [AT_DOOR, THROUGH_DOOR, IN_HALL, FAR_IN_HALL, IN_HALL] {
        trip.walks(goal)?;
        seen.push(sent(&mut trip.drive.universe, GUEST));
    }
    let ship = trip.drive.universe.craft(trip.ship);
    let ship = (ship.and_then(|craft| craft.body)).ok_or("the ship is gone")?;
    let ship = ship.body.pos.metres_f32();
    let from_ship = |cells: &BTreeMap<CellId, Vec3>| {
        let eye = cells.get(&SPACE);
        eye.is_some_and(|eye| length(sub(*eye, ship)) < 0.1)
    };
    let all = [SPACE, ABOARD, HALL];
    let is_right = |nth: usize, wanted: &[CellId]| {
        let mut wanted = wanted.to_vec();
        wanted.sort_unstable();
        seen[nth].keys().eq(&wanted)
    };
    let near = [0, 1, 2, 4].map(|nth| is_right(nth, &all) && from_ship(&seen[nth]));
    let far = is_right(3, &[HALL]);
    check(
        near == [true; 4] && far,
        format!(
            "before the port, behind it, in the hall and back in the hall the player is sent the ship, the space around it from where it is, and the hall: {near:?}. Far in the hall the player is sent only the hall: {far}"
        ),
    )
}

/// The way back is closed when the ship has left, and it is open again when the ship is back.
fn left_in_hall() -> Result<String, String> {
    let (mut trip, station) = Trip::at_station()?;
    trip.docks(station)?;
    trip.opens_hall()?;
    trip.walks(AT_DOOR)?;
    trip.walks(THROUGH_DOOR)?;
    trip.walks(IN_HALL)?;
    trip.presses_dock()?;
    trip.fly(Command::default(), 0.5)?;
    let away = trip.doors();
    let (stays, _) = trip.walks(OUT_OF_HALL)?;
    trip.walks(IN_HALL)?;
    trip.fly(Command::default(), 1.0)?;
    trip.presses_dock()?;
    trip.until(Command::default(), 20.0, |trip| Ok(trip.doors() == 1))?;
    let (home, at) = trip.walks(OUT_OF_HALL)?;
    check(
        away == 0 && stays == HALL && home == ABOARD,
        format!(
            "{away} ways lead out of the hall when the ship has left. The second player stays in the hall: {}. When the ship is back they come into it at {at:.2?}: {}",
            stays == HALL,
            home == ABOARD
        ),
    )
}

/// The same walk is the same after loads, with the cells in the other order, and in a recording.
fn repeats() -> Result<String, String> {
    let visit = |trip: &mut Trip, station, is_saved: bool| {
        let between = |trip: &mut Trip| if is_saved { trip.reload() } else { Ok(()) };
        trip.docks(station)?;
        between(trip)?;
        trip.opens_hall()?;
        trip.visits(between).map(drop)
    };
    let (mut plain, station) = Trip::at_station()?;
    plain.recording = Some(UniverseRecording::start(&mut plain.drive.universe));
    visit(&mut plain, station, false)?;
    let (mut saved, station) = Trip::at_station()?;
    visit(&mut saved, station, true)?;
    let (mut turned, station) = Trip::at_station()?;
    turned.backwards = true;
    visit(&mut turned, station, false)?;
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

/// A player leaves a pod through the port of a station and gets back into it. Neither the station
/// nor the pod nor another ship has a room, and the game is saved and loaded in between.
fn out_of_a_pod() -> Result<String, String> {
    let of_depot = "vehicle = \"probe.trade:vehicle/depot\"\nsites = [";
    let text = [&TEXT.replacen("sites = [", of_depot, 1), DEPOT].concat();
    let (mut trip, station) = Trip::in_a_pod(&text)?;
    trip.docks(station)?;
    // The hall does not run yet, so the player stays in the pod.
    let waits = trip.gets_out()?;
    trip.is_steered()?;
    trip.opens_hall()?;
    let out = trip.gets_out()?;
    trip.reload()?;
    trip.pilot_sits_down()?;
    let back = trip.pilot_cell()?;
    let steers = trip.is_steered();
    check(
        [waits, out, back] == [SPACE, HALL, SPACE] && steers.is_ok(),
        format!(
            "the player is in the cells {}, {} and {} before the hall runs, after getting out and after getting back in. Who steers the pod then is right: {steers:?}",
            waits.0, out.0, back.0
        ),
    )
}

/// A seat with a check in a pod at a port. The player asks from the area behind the port, so the
/// scripts of that area answer. The mod adds the check to a saved game, because space has no scripts
/// that could let the player in before.
fn into_a_guarded_pod() -> Result<String, String> {
    let (mut trip, station) = Trip::in_a_pod(TEXT)?;
    trip.docks(station)?;
    let (vehicles, _) = catalogs(&[TEXT, GUARDED_POD].concat())?;
    trip.drive.level = (trip.drive.level.clone()).with_vehicles(Arc::new(vehicles));
    trip.reload()?;
    let level = hall(&trip.drive.level).with_scripts(crate::scripts::library(&[("asks", ASKS)])?);
    let universe = &mut trip.drive.universe;
    universe.activate_cell(HALL, CellFrame::root(HALL), level, WorldConfig::one_seat())?;
    trip.fly(Command::default(), 0.2)?;
    let out = trip.gets_out()?;
    let mut input = TickInput::default();
    let (vehicle, seat) = (trip.ship, 0);
    input.act(PILOT, Action::EnterSeat { vehicle, seat });
    trip.drive.tick(&input);
    let told = (trip.drive.universe.cell_mut(HALL)).map(|cell| cell.take_notices());
    let told: Vec<Notice> = (told.into_iter().flatten())
        .map(|(_, notice)| notice)
        .collect();
    let opens = |state: &mut sim::script::State| {
        state.strings.insert("guest".to_string(), "all".to_string());
    };
    let universe = &mut trip.drive.universe;
    (universe.with_cell_script_state_mut(HALL, opens)).ok_or("the hall does not run")?;
    trip.fly(Command::default(), 0.2)?;
    let stays = trip.pilot_cell()?;
    trip.pilot_sits_down()?;
    let back = trip.pilot_cell()?;
    let steers = trip.is_steered();
    check(
        [out, stays, back] == [HALL, HALL, SPACE] && told == [Notice::CannotUse] && steers.is_ok(),
        format!(
            "the player is in the cells {}, {} and {} after getting out, after the check said no and after it said yes. After the no the player was told {told:?}. Who steers the pod then is right: {steers:?}",
            out.0, stays.0, back.0
        ),
    )
}

pub fn probes() -> Checks {
    let mut all: Checks = vec![
        (
            "people walk from a docked ship into the area of a station and back",
            there_and_back(),
        ),
        ("a ship leaves somebody behind in a station", left_in_hall()),
        (
            "the space around a docked ship for people in the station",
            space_seen_from_hall(),
        ),
        (
            "a walk through a port that is saved, turned round and replayed",
            repeats(),
        ),
        (
            "a player leaves a pod at a station without rooms and gets back in",
            out_of_a_pod(),
        ),
        (
            "a check for people in the area behind a port",
            into_a_guarded_pod(),
        ),
    ];
    all.extend(crate::openings::probes());
    all.extend(crate::passages::probes());
    all.extend(crate::hatches::probes());
    all.extend(crate::port_crews::probes());
    all.extend(crate::game_ports::probes());
    all
}
