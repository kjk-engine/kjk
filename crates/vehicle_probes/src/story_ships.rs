//! Checks of the ships that the story of a game has (`sim::universe_story_ships`).
//!
//! A variable of the scripts says where the ship of these checks is. It is the courier, and its
//! inside is an area as in `ship_areas`. The players begin in a meadow on Dantooine. The story
//! can have the ship at the meadow, or in a cave that the host never loads. The ship can also
//! land in the field of the checks of `landing`.

use std::sync::Arc;

use sim::action::{Action, Goal, TravelOrder};
use sim::probe::{Checks, check};
use sim::{Command, Seat, TickInput, TravelStep, buttons};
use sim_core::universe::CellFrame;
use sim_core::{CellId, CraftPos, DetQuat, Medium, PartInstanceId, SimId};
use sim_world::craft::RigidState;
use sim_world::travel::{Refusal, Travel};

use crate::boarding::stand_at;
use crate::docks::level_of;
use crate::guns::put_as;
use crate::ship_areas::{DECK, DECKS};
use crate::travel::{DANTOOINE, FIELD, GUEST, PILOT, Trip, catalogs_of, catalogs_with, id};
use crate::{BIKE, CELL as MEADOW, COURIER, Drive, ground};

const SITES: &str = r#"
schema = 1

[[records]]
record = "kjk.space:body/dantooine"
[records.fields]
sites = ["probe.trade:site/meadow", "probe.trade:site/cave", "probe.trade:site/field"]

[[records]]
record = "probe.trade:site/meadow"
[records.fields]
module = "meadow"
least_ms = 1500
landings = [{ at = [60.0, 60.0, 0.0] }]
story_ships = [{ ship = "kjk.vehicles:vehicle/courier", global = "WHERE_IS_IT", is = 15 }]

[[records]]
record = "probe.trade:site/cave"
[records.fields]
module = "cave"
least_ms = 1500
story_ships = [{ ship = "kjk.vehicles:vehicle/courier", global = "WHERE_IS_IT", is = 20 }]

[[records]]
record = "probe.trade:site/field"
[records.fields]
module = "field"
least_ms = 1500
landings = [{ at = [-60.0, 60.0, 0.0], facing_deg = 90.0 }]
story_ships = [{ ship = "probe.trade:vehicle/not_there", global = "WHERE_IS_IT", is = 30 }]
"#;

const AT_MEADOW: (&str, i32) = ("probe.trade:site/meadow", 15);
const AT_CAVE: (&str, i32) = ("probe.trade:site/cave", 20);
const AT_FIELD: &str = "probe.trade:site/field";

/// Where people stand in the area after leaving the seat of the pilot and of the copilot.
const AT_SEATS: [[f32; 3]; 2] = [[39.4, 25.4, 0.0], [40.6, 25.4, 0.0]];

/// Two players in the meadow, beside a speeder bike. `has_flights` says whether the host can load
/// other areas, as in a campaign with flights.
fn in_meadow(has_flights: bool) -> Result<Trip, String> {
    let text = [SITES, DECKS].concat();
    let (vehicles, universe) = catalogs_with("probe.trade", &[("story.rec.toml", &text)])?;
    let universe = Arc::new(universe);
    let level = level_of("meadow", ground(), &Arc::new(vehicles));
    let level = level.with_universe(Arc::clone(&universe));
    let mut drive = Drive::among_cells(5, level, CellFrame::root(MEADOW), 2)?;
    let at = [120.0, 0.0, 1.0];
    let bike = put_as(&mut drive, BIKE, at, (0.0, [0.0; 3]), |_| {})?;
    let mut trip = Trip::over(drive, universe, (bike, DANTOOINE), has_flights);
    trip.drive.universe.set_moves_players(has_flights);
    trip.fly(Command::default(), 1.5)?;
    Ok(trip)
}

impl Trip {
    /// The scripts set the variable.
    pub(crate) fn story_says(&mut self, number: i32) -> Result<(), String> {
        self.drive.universe.change_kept(|campaign| {
            let numbers = &mut campaign.scripts.numbers;
            numbers.insert("where_is_it".to_string(), number);
        });
        self.fly(Command::default(), 1.5)
    }

    /// The couriers of the active cells, each with its cell and its journey.
    fn couriers(&mut self) -> Vec<(SimId, CellId, Option<Travel>)> {
        let mut found = Vec::new();
        for cell in self.drive.universe.active_cell_ids() {
            let Some(world) = self.drive.universe.cell_mut(cell) else {
                continue;
            };
            for (ship, craft) in world.snapshot().crafts.iter() {
                if craft.body.is_some_and(|body| body.class == id(COURIER)) {
                    found.push((*ship, cell, craft.travel));
                }
            }
        }
        found
    }

    /// The only courier, which is moored at `site`.
    fn moored(&mut self, site: &str) -> Result<SimId, String> {
        match self.couriers()[..] {
            [(ship, cell, Some(Travel::Moored(at)))] if at == id(site) && cell != MEADOW => {
                Ok(ship)
            }
            ref other => Err(format!("no single ship is moored at {site}: {other:?}")),
        }
    }

    /// Both players come into the area of the ship, as through a door of the game, and the first
    /// one takes the seat of the pilot.
    fn goes_aboard(&mut self, ship: SimId) -> Result<(), String> {
        if self.drive.universe.cell(DECK).is_none() {
            self.opens(DECK)?;
        }
        for (seat, at) in [PILOT, GUEST].into_iter().zip(AT_SEATS) {
            stand_at(&mut self.drive, seat, (DECK, at))?;
        }
        self.fly(Command::default(), 1.5)?;
        let mut input = TickInput::default();
        let (vehicle, seat) = (ship, 0);
        input.act(PILOT, Action::EnterSeat { vehicle, seat });
        self.tick(&input)?;
        self.fly(Command::default(), 0.5)?;
        (self.ship, self.drive.craft) = (ship, ship);
        self.told.clear();
        self.is_steered()
    }

    /// The moored ship takes off from `site`.
    fn casts_off(&mut self, site: &str) -> Result<(), String> {
        self.goes(Goal::Launch)?;
        self.until_told(1.0, TravelStep::Launched(id(site)))?;
        self.until_told(10.0, TravelStep::Risen(id(DANTOOINE)))
    }

    fn home_of(&self, seat: Seat) -> Option<CellId> {
        self.drive.universe.seat_cell(seat)
    }
}

/// The ship is there as soon as the variable says so, and its pilot can take off and come back.
fn flies() -> Result<String, String> {
    let mut trip = in_meadow(true)?;
    let before = trip.couriers().len();
    trip.story_says(3)?;
    let nowhere = trip.couriers().len();
    trip.story_says(AT_MEADOW.1)?;
    let ship = trip.moored(AT_MEADOW.0)?;
    trip.goes_aboard(ship)?;
    let stops = trip.order(TravelOrder::Stop)?;
    trip.casts_off(AT_MEADOW.0)?;
    trip.fly(crate::ahead(1.0), 1.0)?;
    let guest = trip.home_of(GUEST);
    let flies = trip.travel()?;
    // The variable has not changed, so nobody brings the ship back.
    trip.goes(Goal::Land(id(AT_MEADOW.0)))?;
    trip.until_told(20.0, TravelStep::Landed(id(AT_MEADOW.0)))?;
    trip.is_steered()?;
    let back = trip.moored(AT_MEADOW.0)?;
    check(
        [before, nowhere] == [0, 0]
            && stops == Some(Refusal::NotNow)
            && guest == Some(DECK)
            && flies.is_none()
            && back == ship,
        format!(
            "there were {before} ships without the variable and {nowhere} with another number. The answer to an order to stop was {stops:?}. The second player was in {guest:?} during the flight, and the ship had the journey {flies:?}. The same ship is moored again: {}",
            back == ship
        ),
    )
}

/// The story moves the ship. The players inside of it go along.
fn moves() -> Result<String, String> {
    let story = |between: fn(&mut Trip) -> Result<(), String>| {
        let mut trip = in_meadow(true)?;
        trip.story_says(AT_MEADOW.1)?;
        between(&mut trip)?;
        let ship = trip.moored(AT_MEADOW.0)?;
        trip.goes_aboard(ship)?;
        trip.story_says(AT_CAVE.1)?;
        between(&mut trip)?;
        let same = trip.moored(AT_CAVE.0)? == ship;
        let crew = [PILOT, GUEST].map(|seat| trip.home_of(seat));
        trip.casts_off(AT_CAVE.0)?;
        between(&mut trip)?;
        trip.fly(Command::default(), 1.0)?;
        Ok::<_, String>((trip, same, crew))
    };
    let (plain, same, crew) = story(|_| Ok(()))?;
    let (loaded, ..) = story(Trip::reload)?;
    let is_same = plain.hash == loaded.hash;
    check(
        same && crew[1] == Some(DECK) && crew[0] != Some(MEADOW) && is_same,
        format!(
            "it is the same ship at the other site: {same}. The players are in {crew:?}. The same after loads: {is_same}"
        ),
    )
}

/// The story moves the ship during a fast flight while another ship flies along. The other ship
/// stays in space, in a cell that meets others.
fn leaves_others() -> Result<String, String> {
    let mut trip = in_meadow(true)?;
    trip.story_says(AT_MEADOW.1)?;
    let ship = trip.moored(AT_MEADOW.0)?;
    trip.goes_aboard(ship)?;
    trip.casts_off(AT_MEADOW.0)?;
    trip.fly(Command::default(), 0.5)?;
    trip.goes(Goal::Cruise(None))?;
    trip.until_told(10.0, TravelStep::Started(None))?;
    let cell = trip.drive.universe.entity_cell(ship).ok_or("no ship")?;
    let vehicles = Arc::clone(trip.drive.level.vehicles());
    let courier = vehicles.vehicle(id(COURIER)).ok_or("no courier")?;
    let at = CraftPos::from_metres([0.0, 300.0, 0.0]).ok_or("no such place")?;
    let body = RigidState::at(at, DetQuat::IDENTITY);
    let craft = vehicles.new_craft(courier, body, Medium::Vacuum, PartInstanceId::default);
    let other = trip.drive.universe.spawn_craft_in_cell(cell, &craft);
    let other = other.ok_or("no number is left")?;
    // The pilot gets up. The key has to be up before.
    for buttons in [0, buttons::USE, 0] {
        let command = Command {
            buttons,
            ..Command::default()
        };
        trip.fly(command, 0.05)?;
    }
    trip.fly(Command::default(), 0.5)?;
    let flies = matches!(trip.travel()?, Some(Travel::Cruise(_)));
    trip.story_says(AT_CAVE.1)?;
    let couriers = trip.couriers();
    let of = |ship: SimId| couriers.iter().find(|(own, ..)| *own == ship).copied();
    let (own, other) = (
        of(ship).ok_or("no ship")?,
        of(other).ok_or("no other ship")?,
    );
    let is_moored = own.2 == Some(Travel::Moored(id(AT_CAVE.0)));
    check(
        flies && is_moored && other.2.is_none() && own.1 != other.1,
        format!(
            "the ship flew fast when the story moved it: {flies}. It is moored at the other site: {is_moored}. It is in {:?}, and the ship that flew along is in {:?}",
            own.1, other.1
        ),
    )
}

/// The players fly the ship to an area and leave it there. The host stores this area. When the
/// story has the ship somewhere else, the universe asks for the area, and the ship goes.
fn comes_from_a_stored_area() -> Result<String, String> {
    let mut trip = in_meadow(true)?;
    trip.story_says(AT_MEADOW.1)?;
    let ship = trip.moored(AT_MEADOW.0)?;
    let bike = trip.ship;
    trip.goes_aboard(ship)?;
    trip.casts_off(AT_MEADOW.0)?;
    trip.fly(Command::default(), 0.5)?;
    trip.goes(Goal::Land(id(AT_FIELD)))?;
    trip.until_told(10.0, TravelStep::Descending(id(AT_FIELD)))?;
    trip.open_field()?;
    trip.until_told(10.0, TravelStep::Landed(id(AT_FIELD)))?;
    let landed = trip.drive.universe.entity_cell(ship);
    // The pilot gets up. The key has to be up before.
    for buttons in [0, buttons::USE, 0] {
        let command = Command {
            buttons,
            ..Command::default()
        };
        trip.fly(command, 0.05)?;
    }
    trip.fly(Command::default(), 0.5)?;
    for (seat, x) in [(PILOT, 0.0), (GUEST, 2.0)] {
        stand_at(&mut trip.drive, seat, (MEADOW, [x, 0.0, 0.0]))?;
    }
    trip.ship = bike;
    trip.fly(Command::default(), 1.0)?;
    // The host stores both areas, because nobody is in them.
    for cell in [DECK, FIELD] {
        trip.drive.universe.demote_cell(cell)?;
    }
    trip.fly(Command::default(), 1.5)?;
    let before = trip.drive.universe.wanted_modules();
    trip.story_says(AT_CAVE.1)?;
    let asked = trip.drive.universe.wanted_modules();
    trip.open_field()?;
    trip.fly(Command::default(), 1.5)?;
    let after = trip.drive.universe.wanted_modules();
    let is_moored = trip
        .couriers()
        .iter()
        .any(|(own, _, travel)| *own == ship && *travel == Some(Travel::Moored(id(AT_CAVE.0))));
    check(
        landed == Some(FIELD)
            && before.is_empty()
            && asked == ["field"]
            && after.is_empty()
            && is_moored,
        format!(
            "the ship landed in {landed:?}. The universe asked for {before:?}, for {asked:?} after the story had the ship somewhere else, and for {after:?} at the end. The same ship is moored there: {is_moored}"
        ),
    )
}

/// A game without flights has no such ship.
fn only_with_flights() -> Result<String, String> {
    let mut trip = in_meadow(false)?;
    trip.story_says(AT_MEADOW.1)?;
    let ships = trip.couriers().len();
    let cells = trip.drive.universe.active_cell_ids();
    check(
        ships == 0 && cells == [MEADOW],
        format!("{ships} ships came, and the cells are {cells:?}"),
    )
}

/// A project can use the star systems of a game without its ships.
fn has_no_record() -> Result<String, String> {
    let mut trip = in_meadow(true)?;
    let before = trip.drive.universe.active_cell_ids();
    trip.story_says(30)?;
    let after = trip.drive.universe.active_cell_ids();
    let ships = trip.couriers().len();
    check(
        ships == 0 && before == after,
        format!("{ships} ships came. The cells were {before:?}, and then {after:?}"),
    )
}

/// The records of KOTOR have the Ebon Hawk at Yavin Station while the story is there. The port of
/// the station is open to other ships at any time, and the port of the Star Forge is not.
fn is_at_yavin_station() -> Result<String, String> {
    const YAVIN: i32 = 55;
    const HAWK: &str = "kjk.space:vehicle/ebon_hawk";
    const SITE: &str = "kjk.space:site/yavin_station";
    let (vehicles, sky) = catalogs_of(vfs::Game::Kotor1, "probe.none", &[])?;
    let keeps_open = |site: &str| {
        let site = sky.site(id(site)).ok_or(format!("no {site}"))?;
        Ok::<bool, String>(site.record.port_stays_open)
    };
    let open = [SITE, "kjk.space:site/star_forge_deck_1"].map(keeps_open);
    let (drive, universe, ship) =
        Trip::begin_in_traffic((vehicles, sky), [3_000.0, 0.0, 0.0], |level| level)?;
    let mut trip = Trip::over(
        drive,
        universe,
        (ship, "kjk.space:station/yavin_station"),
        true,
    );
    trip.drive.universe.set_moves_players(true);
    let mut moored = Vec::new();
    for planet in [15, YAVIN] {
        trip.drive.universe.change_kept(|campaign| {
            let numbers = &mut campaign.scripts.numbers;
            numbers.insert("k_current_planet".to_string(), planet);
        });
        trip.fly(Command::default(), 1.5)?;
        for cell in trip.drive.universe.active_cell_ids() {
            let Some(cell) = trip.drive.universe.cell_mut(cell) else {
                continue;
            };
            for (_, craft) in cell.snapshot().crafts.iter() {
                if craft.body.is_some_and(|body| body.class == id(HAWK)) {
                    moored.push((planet, craft.travel));
                }
            }
        }
    }
    let at = |site: &str| Some(Travel::Moored(id(site)));
    check(
        moored
            == [
                (15, at("kjk.space:site/dantooine_enclave")),
                (YAVIN, at(SITE)),
            ]
            && open == [Ok(true), Ok(false)],
        format!(
            "the Ebon Hawk is moored at {moored:?}. The ports of Yavin Station and of the Star Forge stay open without the story: {open:?}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("the Ebon Hawk is at Yavin Station", is_at_yavin_station()),
        ("the story has a ship, and the players fly it", flies()),
        ("the story has the ship at another site", moves()),
        ("the story moves the ship out of a group", leaves_others()),
        (
            "the ship comes from a stored area",
            comes_from_a_stored_area(),
        ),
        (
            "a game without flights has no such ship",
            only_with_flights(),
        ),
        ("the story names a ship without a record", has_no_record()),
    ]
}
