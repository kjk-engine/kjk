//! What the checks in `vehicle_probes::ports` and in other crates begin with.

use crate::CELL as SPACE;
use crate::COURIER;
use crate::docks::ABOARD;
use crate::docks::AIRLOCK;
use crate::docks::DOCK_FRONT;
use crate::docks::level_of;
use crate::docks::port_of;
use crate::guns::put_as;
use crate::holding;
use crate::pods::POD;
use crate::ramps::AT_DOOR;
use crate::ramps::Place;
use crate::ramps::THROUGH_DOOR;
use crate::soles;
use crate::traffic::catalogs;
use crate::traffic::id;
use crate::travel::PILOT;
use crate::travel::Trip;
use collision::{BoxWorld, Solid};
use sim::action::Action;
use sim::module::{ObjectData, ObjectKind, Placement};
use sim::{Command, Level, RecordedCellLifecycle, Snapshot, TickInput, WorldConfig, buttons};
use sim_core::universe::{CellFrame, RigidXform, frame_xform};
use sim_core::{CellId, CraftPos, SimId};
use sim_world::craft::{Contact, RigidState, vehicle_buttons};
use space_api::UniverseCatalog;
use std::sync::Arc;
use vehicle_api::turned;

pub const STATION: &str = "kjk.space:station/halvane_waystation";

pub const TEXT: &str = r#"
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

/// The port of the pod.
pub const COLLAR: u8 = 0;

pub const SITE: &str = "probe.trade:site/hall";

/// The cell of the hall.
pub const HALL: CellId = CellId(21);

/// Where the airlock of the hall is, in metres. Whoever comes out of it looks along the Y axis.
pub const AIRLOCK_AT: [f32; 2] = [10.0, 5.0];

/// In the middle of the hall, and behind its airlock.
pub const IN_HALL: [f32; 2] = [10.0, 10.0];

pub const OUT_OF_HALL: [f32; 2] = [10.0, 2.0];

/// How far the two ports are apart when the pilot docks, in metres.
pub const GAP_M: f64 = 1.5;

/// The level of the hall, with the vehicles and the star systems of `space`.
pub fn hall(space: &Level) -> Level {
    area(space, "hall", &[("wp_airlock", AIRLOCK_AT, 90.0)])
}

/// A waypoint: its tag, its place and the direction in which people come in there.
pub type Waypoint<'a> = (&'a str, [f32; 2], f32);

/// An area with a flat floor and with `waypoints`.
pub fn area(space: &Level, name: &str, waypoints: &[Waypoint<'_>]) -> Level {
    area_with(space, (name, &[]), waypoints)
}

/// The same with the walls `walls` on the floor.
pub fn area_with(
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
    pub fn at_station() -> Result<(Self, SimId), String> {
        Self::at_station_with(catalogs(TEXT)?)
    }

    /// The same with the vehicles and the star systems `catalogs`.
    pub fn at_station_with(
        catalogs: (vehicle_api::VehicleCatalog, UniverseCatalog),
    ) -> Result<(Self, SimId), String> {
        let mut trip = Self::in_traffic(catalogs, STATION, [400.0, 0.0, 0.0])?;
        trip.stood = None;
        trip.beside_station()
    }

    /// The same for a courier that is near the station.
    pub fn beside_station(self) -> Result<(Self, SimId), String> {
        // The airlock is on the left side of the ship.
        self.before_port(AIRLOCK, 90.0)
    }

    /// The same for the port `own` of any ship. It looks at the station when the ship is turned
    /// by `yaw` degrees against the station.
    pub fn before_port(self, own: u8, yaw: f32) -> Result<(Self, SimId), String> {
        let mut trip = self;
        let station = trip.puts_before(trip.ship, (STATION, DOCK_FRONT), (own, yaw))?;
        Ok((trip, station))
    }

    /// Puts `ship` in front of the port `theirs` of the station with this name. The port `own` of
    /// the ship looks at the port of the station when the ship is turned by `yaw` degrees against
    /// the station.
    pub fn puts_before(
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
    pub fn in_a_pod(text: &str) -> Result<(Self, SimId), String> {
        // The collar is on the nose of the pod.
        let place = (STATION, [400.0, 0.0, 0.0]);
        Self::flies_a(POD, catalogs(text)?, place, |level| level)?.before_port(COLLAR, 180.0)
    }

    /// A player in a craft without rooms, such as a pod. It is `away_m` metres away from the middle
    /// of `place`. The courier is 300 m beside it, and nobody is aboard. `change` changes the level
    /// of open space.
    pub fn flies_a(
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
    pub fn pilot_sits_down(&mut self) -> Result<(), String> {
        let mut input = TickInput::default();
        let (vehicle, seat) = (self.ship, 0);
        input.act(PILOT, Action::EnterSeat { vehicle, seat });
        self.tick(&input).map(drop)
    }

    /// The first player presses the use key. The answer is the cell that they are in after that.
    pub fn gets_out(&mut self) -> Result<CellId, String> {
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

    pub fn pilot_cell(&self) -> Result<CellId, String> {
        let home = self.drive.universe.seat_cell(PILOT);
        home.ok_or_else(|| "the player is in no cell".to_string())
    }

    pub fn presses_dock(&mut self) -> Result<(), String> {
        let mut input = TickInput::default();
        input.insert(PILOT, holding(Command::default(), vehicle_buttons::DOCK));
        self.tick(&input).map(drop)
    }

    /// The pilot docks. The station pulls the ship into its place, and then the host is asked for
    /// the hall.
    pub fn docks(&mut self, station: SimId) -> Result<(), String> {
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
    pub fn opens_hall(&mut self) -> Result<(), String> {
        self.opens(HALL)
    }

    /// The host loads the area with the number `cell`.
    pub fn opens(&mut self, cell: CellId) -> Result<(), String> {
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

    pub fn doors(&self) -> usize {
        self.drive.universe.portals().len()
    }

    /// The second player walks into the hall, through it and back into the ship. The answer is
    /// where they come out each time.
    pub fn visits(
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
    pub sides: [Near; 2],
    /// Where the opening is for each of the two sides.
    pub openings: [RigidXform; 2],
    /// The way from the ship to the area, and from the space around the ship to the ship.
    pub ways: [RigidXform; 2],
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
