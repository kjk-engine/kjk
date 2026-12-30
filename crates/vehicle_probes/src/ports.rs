//! Checks of the ports of a station that lead into an area.
//!
//! The station has a hall. A record says that the front port of the station leads to the airlock
//! of the hall. A courier docks there, and the second player walks out of it.

use std::collections::BTreeMap;
use std::sync::Arc;

use collision::{BoxWorld, Solid};
use sim::action::Action;
use sim::module::{ObjectData, ObjectKind, Placement};
use sim::probe::{Checks, check};
use sim::{
    Command, Level, RecordedCellLifecycle, Snapshot, TickInput, UniverseRecording, WorldConfig,
    buttons,
};
use sim_core::math::{Vec3, length, sub};
use sim_core::universe::{CellFrame, RigidXform, frame_xform};
use sim_core::{CellId, CraftPos, SimId};
use sim_world::craft::{Contact, RigidState, vehicle_buttons};
use sim_world::notice::Notice;
use space_api::UniverseCatalog;
use vehicle_api::turned;

use crate::docks::{ABOARD, AIRLOCK, DOCK_FRONT, FLOOR_M, level_of, port_of};
use crate::guns::put_as;
use crate::hatches::sent;
use crate::pods::POD;
use crate::ramps::{AT_DOOR, Place, THROUGH_DOOR, is_at};
use crate::traffic::{catalogs, id};
use crate::travel::{GUEST, PILOT, Trip, level_for};
use crate::{CELL as SPACE, COURIER, holding, soles};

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

/// The port of the pod.
pub(crate) const COLLAR: u8 = 0;

pub(crate) const SITE: &str = "probe.trade:site/hall";

/// The cell of the hall.
pub(crate) const HALL: CellId = CellId(21);

/// Where the airlock of the hall is, in metres. Whoever comes out of it looks along the Y axis.
pub(crate) const AIRLOCK_AT: [f32; 2] = [10.0, 5.0];

/// In the middle of the hall, and behind its airlock.
const IN_HALL: [f32; 2] = [10.0, 10.0];
/// So far away from the airlock that the player is not sent the ship behind it.
const FAR_IN_HALL: [f32; 2] = [10.0, 40.0];
const OUT_OF_HALL: [f32; 2] = [10.0, 2.0];

/// How far the two ports are apart when the pilot docks, in metres.
const GAP_M: f64 = 1.5;

/// The level of the hall, with the vehicles and the star systems of `space`.
pub(crate) fn hall(space: &Level) -> Level {
    area(space, "hall", &[("wp_airlock", AIRLOCK_AT, 90.0)])
}

/// A waypoint: its tag, its place and the direction in which people come in there.
pub(crate) type Waypoint<'a> = (&'a str, [f32; 2], f32);

/// An area with a flat floor and with `waypoints`.
pub(crate) fn area(space: &Level, name: &str, waypoints: &[Waypoint<'_>]) -> Level {
    area_with(space, (name, &[]), waypoints)
}

/// The same with the walls `walls` on the floor.
pub(crate) fn area_with(
    space: &Level,
    (name, walls): (&str, &[Solid]),
    waypoints: &[Waypoint<'_>],
) -> Level {
    let mut world = BoxWorld::floor(1_000.0, 0.0, 1.0);
    world.solids.extend_from_slice(walls);
    let level = level_of(name, world, space.vehicles()).with_universe(Arc::clone(space.universe()));
    let Ok(mut module) = crate::empty_module() else {
        return level;
    };
    let placed = waypoints.iter().map(|&(tag, [x, y], facing)| {
        Placement::Own(ObjectData {
            kind: ObjectKind::Waypoint,
            tag: tag.to_string(),
            ..ObjectData::unknown(tag, [x, y, 0.0], facing)
        })
    });
    module.placements.extend(placed);
    let library = sim::probe::library_of([], sim::inventory::Catalog::default());
    level.with_module(module).with_scripts(library)
}

impl Trip {
    /// Two players in a courier that is in front of the port of the station.
    fn at_station() -> Result<(Self, SimId), String> {
        Self::at_station_with(catalogs(TEXT)?)
    }

    /// The same with the vehicles and the star systems `catalogs`.
    pub(crate) fn at_station_with(
        catalogs: (vehicle_api::VehicleCatalog, UniverseCatalog),
    ) -> Result<(Self, SimId), String> {
        let mut trip = Self::in_traffic(catalogs, STATION, [400.0, 0.0, 0.0])?;
        trip.stood = None;
        trip.beside_station()
    }

    /// The same for a courier that is near the station.
    pub(crate) fn beside_station(self) -> Result<(Self, SimId), String> {
        // The airlock is on the left side of the ship.
        self.before_port(AIRLOCK, 90.0)
    }

    /// The same for the port `own` of any ship. It looks at the station when the ship is turned
    /// by `yaw` degrees against the station.
    fn before_port(self, own: u8, yaw: f32) -> Result<(Self, SimId), String> {
        let mut trip = self;
        let station = trip.puts_before(trip.ship, (STATION, DOCK_FRONT), (own, yaw))?;
        Ok((trip, station))
    }

    /// Puts `ship` in front of the port `theirs` of the station with this name. The port `own` of
    /// the ship looks at the port of the station when the ship is turned by `yaw` degrees against
    /// the station.
    pub(crate) fn puts_before(
        &mut self,
        ship: SimId,
        (station, theirs): (&str, u8),
        (own, yaw): (u8, f32),
    ) -> Result<SimId, String> {
        let vehicles = Arc::clone(self.drive.level.vehicles());
        let universe = &mut self.drive.universe;
        let station = (universe.station_craft(id(station))).ok_or("the station is not there")?;
        let home = universe.entity_cell(station);
        if home != universe.entity_cell(ship) {
            return Err("the ship and the station are in different cells".into());
        }
        let hub = (universe.craft(station).and_then(|craft| craft.body)).ok_or("no station")?;
        let (at, out) = port_of(&vehicles, &hub, theirs)?;
        let nose = hub.body.rot.after(turned([yaw, 0.0, 0.0]));
        let class = (universe.craft(ship).and_then(|craft| craft.body)).map(|body| body.class);
        let vehicle = class.and_then(|class| vehicles.vehicle(class));
        let port = (vehicle.and_then(|vehicle| vehicle.dock(own))).ok_or("the ship has no port")?;
        let to_port = nose.turn(port.at.pos.metres());
        let middle = std::array::from_fn(|axis| at[axis] + out[axis] * GAP_M - to_port[axis]);
        let body = RigidState {
            vel: hub.body.vel,
            ..RigidState::at(CraftPos::from_metres(middle).ok_or("too far")?, nose)
        };
        let cell = home.and_then(|home| universe.cell_mut(home));
        (cell.ok_or("the cell does not run")?.sim_mut()).change_craft(ship, |craft| {
            if let Some(own) = &mut craft.body {
                own.body = body;
            }
        });
        Ok(station)
    }

    /// A player in a pod that is in front of the port of the station, with the records `text`. No
    /// ship there has a room, because nobody is aboard of the courier.
    pub(crate) fn in_a_pod(text: &str) -> Result<(Self, SimId), String> {
        // The collar is on the nose of the pod.
        let place = (STATION, [400.0, 0.0, 0.0]);
        Self::flies_a(POD, catalogs(text)?, place, |level| level)?.before_port(COLLAR, 180.0)
    }

    /// A player in a craft without rooms, such as a pod. It is `away_m` metres away from the middle
    /// of `place`. The courier is 300 m beside it, and nobody is aboard. `change` changes the level
    /// of open space.
    pub(crate) fn flies_a(
        pod: &str,
        catalogs: (vehicle_api::VehicleCatalog, UniverseCatalog),
        (place, away_m): (&str, [f64; 3]),
        change: impl FnOnce(Level) -> Level,
    ) -> Result<Self, String> {
        let (mut drive, universe, courier) = Self::begin_in_traffic(catalogs, away_m, change)?;
        let aside = CraftPos::from_metres([0.0, -300.0, 0.0]).ok_or("too far")?;
        let cell = drive.universe.cell_mut(SPACE).ok_or("no space")?;
        cell.sim_mut().change_craft(courier, |craft| {
            if let Some(own) = &mut craft.body {
                own.body.pos = aside;
            }
        });
        let [x, y, z] = soles(&drive.character()?);
        let beside = [x, y - 2.0, z + 1.0];
        let pod = put_as(&mut drive, pod, beside, (0.0, [0.0; 3]), |_| {})?;
        let mut trip = Self::over(drive, universe, (pod, place), true);
        trip.pilot_sits_down()?;
        trip.fly(Command::default(), 1.0)?;
        trip.is_steered()?;
        Ok(trip)
    }

    /// The first player wants to sit down in the ship.
    pub(crate) fn pilot_sits_down(&mut self) -> Result<(), String> {
        let mut input = TickInput::default();
        let (vehicle, seat) = (self.ship, 0);
        input.act(PILOT, Action::EnterSeat { vehicle, seat });
        self.tick(&input).map(drop)
    }

    /// The first player presses the use key. The answer is the cell that they are in after that.
    pub(crate) fn gets_out(&mut self) -> Result<CellId, String> {
        let mut input = TickInput::default();
        let buttons = buttons::USE;
        input.insert(
            PILOT,
            Command {
                buttons,
                ..Command::default()
            },
        );
        self.tick(&input)?;
        self.fly(Command::default(), 0.2)?;
        self.pilot_cell()
    }

    pub(crate) fn pilot_cell(&self) -> Result<CellId, String> {
        let home = self.drive.universe.seat_cell(PILOT);
        home.ok_or_else(|| "the player is in no cell".to_string())
    }

    pub(crate) fn presses_dock(&mut self) -> Result<(), String> {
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
    pub(crate) fn opens_hall(&mut self) -> Result<(), String> {
        self.opens(HALL)
    }

    /// The host loads the area with the number `cell`.
    pub(crate) fn opens(&mut self, cell: CellId) -> Result<(), String> {
        let frame = CellFrame::root(cell);
        let level = (self.levels)(cell, &self.drive.level);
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

/// A cell of a ship at a port, as the computer of a player there has it.
pub struct Near {
    pub cell: CellId,
    pub level: Level,
    pub snapshot: Arc<Snapshot>,
}

/// The two sides of the port of a station: the ship at the port, and the area behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Ship,
    Area,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Ship => Side::Area,
            Side::Area => Side::Ship,
        }
    }
}

/// A courier at the port of a station whose area runs.
pub struct AtBerth {
    pub ship: SimId,
    pub station: SimId,
    pub portal: u32,
    /// The space around the ship.
    pub space: Near,
    sides: [Near; 2],
    /// Where the opening is for each of the two sides.
    openings: [RigidXform; 2],
    /// The way from the ship to the area, and from the space around the ship to the ship.
    ways: [RigidXform; 2],
}

impl AtBerth {
    pub fn side(&self, side: Side) -> &Near {
        &self.sides[usize::from(side == Side::Area)]
    }

    /// The opening as `side` sees it.
    pub fn opening(&self, side: Side) -> RigidXform {
        self.openings[usize::from(side == Side::Area)]
    }

    /// The way from the places of the side `from` to those of the side `to`.
    pub fn way(&self, from: Side, to: Side) -> RigidXform {
        match (from, to) {
            (Side::Ship, Side::Area) => self.ways[0],
            (Side::Area, Side::Ship) => self.ways[0].inverse(),
            _ => RigidXform::IDENTITY,
        }
    }

    /// The way from the space around the ship to the places of `side`.
    pub fn out(&self, side: Side) -> Option<RigidXform> {
        self.ways[1].then(self.way(Side::Ship, side))
    }
}

/// A courier with two players that has docked at a station. The area behind the port runs.
pub fn at_berth() -> Result<AtBerth, String> {
    let (mut trip, station) = Trip::at_station()?;
    trip.docks(station)?;
    trip.opens_hall()?;
    let universe = &mut trip.drive.universe;
    let mut near = |cell: CellId| {
        let world = universe.cell_mut(cell).ok_or("a cell does not run")?;
        let snapshot = Arc::new(world.snapshot());
        let level = world.sim().level().clone();
        Ok::<Near, String>(Near {
            cell,
            level,
            snapshot,
        })
    };
    let (space, mut sides) = (near(SPACE)?, [near(ABOARD)?, near(HALL)?]);
    // The room of these checks does not say which ship is around it, as one of the game does.
    let room = space.level.inside_of(id(COURIER));
    sides[0].level = room.ok_or("the ship has no room")?;
    let out = frame_xform(universe.frames(), SPACE, ABOARD).ok_or("the ship has no place")?;
    let mut portals = universe.portals().iter();
    let portal = portals.find(|portal| portal.other_side(ABOARD) == Some(HALL));
    let portal = portal.ok_or("there is no way into the hall")?;
    let into_area = portal.own_way(ABOARD).ok_or("the port has no way")?;
    let [Some(of_ship), Some(of_area)] = [ABOARD, HALL].map(|cell| portal.axes(cell)) else {
        return Err("the port has no place".into());
    };
    Ok(AtBerth {
        ship: trip.ship,
        station,
        portal: portal.spec.id,
        space,
        sides,
        openings: [of_ship, of_area],
        ways: [into_area, out],
    })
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
