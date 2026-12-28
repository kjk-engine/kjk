//! Checks of the ports of a station that lead into an area.
//!
//! The station has a hall. A record says that the front port of the station leads to the airlock
//! of the hall. A courier docks there, and the second player walks out of it.

use std::sync::Arc;

use collision::BoxWorld;
use sim::module::{ObjectData, ObjectKind, Placement};
use sim::probe::{Checks, check};
use sim::{Command, Level, RecordedCellLifecycle, TickInput, UniverseRecording, WorldConfig};
use sim_core::universe::CellFrame;
use sim_core::{CellId, CraftPos, SimId};
use sim_world::craft::{Contact, RigidState, vehicle_buttons};
use vehicle_api::turned;

use crate::docks::{ABOARD, AIRLOCK, DOCK_FRONT, FLOOR_M, level_of, port_of};
use crate::ramps::{AT_DOOR, Place, THROUGH_DOOR, is_at};
use crate::traffic::{catalogs, id};
use crate::travel::{PILOT, Trip, level_for};
use crate::{COURIER, holding};

pub(crate) const STATION: &str = "kjk.space:station/halvane_waystation";

pub(crate) const TEXT: &str = r#"
schema = 1

[[records]]
record = "kjk.space:station/halvane_waystation"
[records.fields]
sites = ["probe.trade:site/hall"]

[[records]]
record = "probe.trade:site/hall"
[records.fields]
module = "hall"

[[records]]
record = "probe.trade:port/front"
[records.fields]
station = "kjk.space:station/halvane_waystation"
hardpoint = "dock_front"
site = "probe.trade:site/hall"
door = "wp_airlock"
"#;

pub(crate) const SITE: &str = "probe.trade:site/hall";

/// The cell of the hall.
pub(crate) const HALL: CellId = CellId(21);

/// Where the airlock of the hall is, in metres. Whoever comes out of it looks along the Y axis.
const AIRLOCK_AT: [f32; 2] = [10.0, 5.0];

/// In the middle of the hall, and behind its airlock.
const IN_HALL: [f32; 2] = [10.0, 10.0];
const OUT_OF_HALL: [f32; 2] = [10.0, 2.0];

/// How far the two ports are apart when the pilot docks, in metres.
const GAP_M: f64 = 1.5;

/// The level of the hall, with the vehicles and the star systems of `space`.
pub(crate) fn hall(space: &Level) -> Level {
    area(space, "hall", ("wp_airlock", AIRLOCK_AT, 90.0))
}

/// An area with a flat floor and one waypoint. The waypoint has a tag, a place and the direction
/// in which people come in there.
pub(crate) fn area(space: &Level, name: &str, (tag, at, facing): (&str, [f32; 2], f32)) -> Level {
    let level = level_of(name, BoxWorld::floor(1_000.0, 0.0, 1.0), space.vehicles())
        .with_universe(Arc::clone(space.universe()));
    let Ok(mut module) = crate::empty_module() else {
        return level;
    };
    let [x, y] = at;
    module.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Waypoint,
        tag: tag.to_string(),
        ..ObjectData::unknown(tag, [x, y, 0.0], facing)
    }));
    let library = sim::probe::library_of([], sim::inventory::Catalog::default());
    level.with_module(module).with_scripts(library)
}

impl Trip {
    /// Two players in a courier that is in front of the port of the station.
    fn at_station() -> Result<(Self, SimId), String> {
        let mut trip = Self::in_traffic(catalogs(TEXT)?, STATION, [400.0, 0.0, 0.0])?;
        trip.stood = None;
        trip.beside_station()
    }

    /// The same for a courier that is near the station.
    pub(crate) fn beside_station(self) -> Result<(Self, SimId), String> {
        let mut trip = self;
        let vehicles = Arc::clone(trip.drive.level.vehicles());
        let ship = trip.ship;
        let universe = &mut trip.drive.universe;
        let station = (universe.station_craft(id(STATION))).ok_or("the station is not there")?;
        let home = universe.entity_cell(station);
        if home != universe.entity_cell(ship) {
            return Err("the ship and the station are in different cells".into());
        }
        let theirs = (universe.craft(station).and_then(|craft| craft.body)).ok_or("no station")?;
        let (at, out) = port_of(&vehicles, &theirs, DOCK_FRONT)?;
        // The airlock is on the left side of the ship and has to look at the station.
        let nose = theirs.body.rot.after(turned([90.0, 0.0, 0.0]));
        let courier = vehicles.vehicle(id(COURIER)).ok_or("no courier")?;
        let port = courier.dock(AIRLOCK).ok_or("the courier has no port")?;
        let to_port = nose.turn(port.at.pos.metres());
        let middle = std::array::from_fn(|axis| at[axis] + out[axis] * GAP_M - to_port[axis]);
        let body = RigidState {
            vel: theirs.body.vel,
            ..RigidState::at(CraftPos::from_metres(middle).ok_or("too far")?, nose)
        };
        let cell = home.and_then(|home| universe.cell_mut(home));
        (cell.ok_or("the cell does not run")?.sim_mut()).change_craft(ship, |craft| {
            if let Some(own) = &mut craft.body {
                own.body = body;
            }
        });
        Ok((trip, station))
    }

    fn presses_dock(&mut self) -> Result<(), String> {
        let mut input = TickInput::default();
        input.insert(PILOT, holding(Command::default(), vehicle_buttons::DOCK));
        self.tick(&input).map(drop)
    }

    /// The pilot docks. The station pulls the ship into its place, and then the host is asked for
    /// the hall.
    pub(crate) fn docks(&mut self, station: SimId) -> Result<(), String> {
        self.presses_dock()?;
        let craft = self.drive.universe.craft(self.ship);
        let contact = craft.and_then(|craft| craft.body).map(|body| body.contact);
        if contact != Some(Contact::Docked(station, DOCK_FRONT)) {
            return Err(format!("the port did not catch the ship: {contact:?}"));
        }
        self.until(Command::default(), 20.0, |trip| {
            Ok(trip.drive.universe.wanted_sites() == [id(SITE)])
        })
    }

    /// The host loads the hall.
    fn opens_hall(&mut self) -> Result<(), String> {
        self.opens(HALL)
    }

    /// The host loads the area with the number `cell`.
    pub(crate) fn opens(&mut self, cell: CellId) -> Result<(), String> {
        let frame = CellFrame::root(cell);
        let level = level_for(cell, &self.drive.level);
        let digest = level.id().digest;
        let config = WorldConfig::one_seat();
        (self.drive.universe).activate_cell(cell, frame, level, config)?;
        self.lifecycle.push(RecordedCellLifecycle::ActivateCell {
            cell,
            frame,
            digest,
        });
        self.fly(Command::default(), 0.2)
    }

    pub(crate) fn doors(&self) -> usize {
        self.drive.universe.portals().len()
    }

    /// The second player walks into the hall, through it and back into the ship. The answer is
    /// where they come out each time.
    fn visits(
        &mut self,
        between: impl Fn(&mut Self) -> Result<(), String>,
    ) -> Result<[Place; 2], String> {
        self.walks(AT_DOOR)?;
        let into_hall = self.walks(THROUGH_DOOR)?;
        between(self)?;
        self.walks(IN_HALL)?;
        between(self)?;
        let into_ship = self.walks(OUT_OF_HALL)?;
        between(self)?;
        self.walks([1.0, 0.0])?;
        Ok([into_hall, into_ship])
    }
}

/// Where somebody comes out who goes into the hall, and who goes back into the ship.
const COMES_OUT: [Place; 2] = [
    (HALL, [AIRLOCK_AT[0], AIRLOCK_AT[1] + 1.0, 0.0]),
    (ABOARD, [3.0, 2.0, FLOOR_M]),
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

pub fn probes() -> Checks {
    vec![
        (
            "people walk from a docked ship into the area of a station and back",
            there_and_back(),
        ),
        ("a ship leaves somebody behind in a station", left_in_hall()),
        (
            "a walk through a port that is saved, turned round and replayed",
            repeats(),
        ),
    ]
}
