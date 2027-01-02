//! What the checks in `vehicle_probes::port_crews` and in other crates begin with.

use crate::CELL as SPACE;
use crate::boarding::stand_at;
use crate::docks::DOCK_FRONT;
use crate::holding;
use crate::ports::COLLAR;
use crate::ports::HALL;
use crate::ports::STATION;
use crate::ports::TEXT;
use crate::ports::Waypoint;
use crate::ports::area;
use crate::traffic::catalogs;
use crate::travel::GUEST;
use crate::travel::PILOT;
use crate::travel::Trip;
use crate::travel::id;
use sim::action::Action;
use sim::{Command, CraftAtPort, Level, Seat, Snapshot, TickInput, buttons};
use sim_core::SimId;
use sim_world::craft::{Contact, vehicle_buttons};

pub const BOARDING_POD: &str = "kjk.vehicles:vehicle/boarding_pod";

pub const PLAYERS: usize = 2;

/// The airlocks of the hall. The first player comes out at the first one.
pub const AIRLOCKS: [Waypoint<'static>; PLAYERS] = [
    ("wp_airlock", [10.0, 5.0], 90.0),
    ("wp_rear", [30.0, 5.0], 90.0),
];

/// The hall with both airlocks.
pub fn hall(space: &Level) -> Level {
    area(space, "hall", &AIRLOCKS)
}

impl Trip {
    /// Puts the second player beside the seat `nth` of `craft`, and the player sits down in it.
    pub fn guest_sits_in(&mut self, craft: SimId, nth: u8) -> Result<(), String> {
        let universe = &mut self.drive.universe;
        let body = (universe.craft(craft).and_then(|craft| craft.body)).ok_or("no craft")?;
        let catalog = self.drive.level.vehicles();
        let vehicle = catalog.vehicle(body.class).ok_or("an unknown vehicle")?;
        let seat = vehicle.seats.get(usize::from(nth)).ok_or("no such seat")?;
        let [at, way] = [
            body.body.pos.metres_f32(),
            body.body.rot.turn_f32(seat.record.at),
        ];
        let place = std::array::from_fn(|axis| at[axis] + way[axis]);
        stand_at(&mut self.drive, GUEST, (SPACE, place))?;
        let mut input = TickInput::default();
        let (vehicle, seat) = (craft, nth);
        input.act(GUEST, Action::EnterSeat { vehicle, seat });
        self.tick(&input)?;
        let craft = self.drive.universe.craft(craft).ok_or("no craft")?;
        let taken = craft
            .seats
            .and_then(|seats| seats.0[usize::from(nth)].occupant);
        taken
            .map(drop)
            .ok_or_else(|| "the second player has no seat".into())
    }

    /// The universe puts the station into space when it looks at its cells the next time.
    pub fn waits_for_station(&mut self) -> Result<(), String> {
        self.until(Command::default(), 5.0, |trip| {
            Ok(trip.drive.universe.station_craft(id(STATION)).is_some())
        })
    }

    /// The players `seats` press the use key. They leave their seats and stand in the rooms of
    /// their ship. Whoever just sat down let go of the key before that.
    pub fn stand_up(&mut self, seats: &[Seat]) -> Result<(), String> {
        for buttons in [0, buttons::USE] {
            let mut input = TickInput::default();
            for seat in seats {
                let command = Command {
                    buttons,
                    ..Command::default()
                };
                input.insert(*seat, command);
            }
            self.tick(&input)?;
        }
        self.fly(Command::default(), 0.2)?;
        let home = |seat: &Seat| self.drive.universe.seat_cell(*seat);
        match seats.iter().find(|seat| home(seat) == Some(SPACE)) {
            None => Ok(()),
            Some(seat) => Err(format!("{seat:?} does not stand up")),
        }
    }

    /// Both pilots press the key for the ports in the same tick.
    pub fn both_dock(&mut self) -> Result<(), String> {
        let mut input = TickInput::default();
        for seat in [PILOT, GUEST] {
            input.insert(seat, holding(Command::default(), vehicle_buttons::DOCK));
        }
        self.tick(&input).map(drop)
    }

    pub fn contact(&mut self, craft: SimId) -> Option<Contact> {
        Some(self.drive.universe.craft(craft)?.body?.contact)
    }

    /// The crafts of the record `class` in open space.
    pub fn crafts_of(&mut self, class: &str) -> Vec<SimId> {
        let Some(space) = self.drive.universe.cell_mut(SPACE) else {
            return Vec::new();
        };
        let space = space.snapshot();
        let is_one = |craft: &sim_world::craft::CraftState| {
            craft.body.is_some_and(|body| body.class == id(class))
        };
        (space.crafts.iter())
            .filter(|(_, craft)| is_one(craft))
            .map(|(craft, _)| *craft)
            .collect()
    }
}

/// The list for a player in an area with a pod at a port, and what it takes to check the key.
pub struct AtThePort {
    /// The world of the area. The player stands where the port leads.
    pub area: Snapshot,
    pub level: Level,
    pub ports: Vec<CraftAtPort>,
    pub pod: SimId,
    pub who: Seat,
}

/// Somebody who has just left a pod through a port of a station.
pub fn at_the_port() -> Result<AtThePort, String> {
    let mut trip = in_hall(BOARDING_POD)?;
    let area = trip.drive.universe.cell_mut(HALL).ok_or("no hall")?;
    let (level, area) = (area.sim().level().clone(), area.snapshot());
    let mut ports = trip.drive.universe.crafts_at_ports();
    Ok(AtThePort {
        area,
        level,
        ports: ports.remove(&HALL).ok_or("the host tells nothing")?,
        pod: trip.ship,
        who: PILOT,
    })
}

/// A player who got out of the craft `pod` into the hall.
pub fn in_hall(pod: &str) -> Result<Trip, String> {
    let place = (STATION, [400.0, 0.0, 0.0]);
    let mut trip = Trip::flies_a(pod, catalogs(TEXT)?, place, |level| level)?;
    let station = trip.puts_before(trip.ship, (STATION, DOCK_FRONT), (COLLAR, 180.0))?;
    trip.docks(station)?;
    trip.opens_hall()?;
    match trip.gets_out()? {
        HALL => Ok(trip),
        other => Err(format!("the player is in {other:?} and not in the hall")),
    }
}
