//! Checks of a journey through a galaxy that a generator fills.
//!
//! Halvane is in such a galaxy. A courier begins there, high above a planet. It jumps to the
//! nearest generated system that has a station and is in another sector, and it flies to that
//! station. Then it jumps to a system that a record describes and that no generator surrounds.
//!
//! Other checks look at what people have in the generated systems: markets, ships that fly on
//! their own, and areas where a ship can land.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

use sim::action::{Goal, TravelOrder};
use sim::probe::{Checks, check};
use sim::{
    Command, InGalaxy, Level, SimWorld, Snapshot, TravelStep, Universe, UniverseHead,
    UniverseLoadPolicy, UniverseRecording, WorldConfig,
};
use sim_core::campaign::files_of_area;
use sim_core::universe::CellFrame;
use sim_core::{CellId, InternId, UniverseId};
use sim_world::travel::GeneratedGalaxies;
use space_api::{HOUR_MS, PlaceKind, Traffic, TrafficStep, UniverseCatalog, sector_of};

use crate::docks::level_of;
use crate::ground;
use crate::systems::FrontierV2;
use crate::traffic::{catalogs_with, skies};
use crate::travel::{Trip, id, level_for};

const HALVANE: &str = "kjk.space:system/halvane";
const PRIME: &str = "kjk.space:body/halvane_prime";
const GALAXY: &str = "kjk.space:galaxy/frontier";
const HOME: &str = "probe.trade:system/home";

/// The courier begins this far from the middle of the planet, in metres: 20,000 kilometres. A
/// jump can begin there.
const AWAY_M: [f64; 3] = [0.0, 0.0, 2.0e7];

/// A system that names no galaxy, 50 light years away from Halvane.
const HOME_TEXT: &str = r#"
schema = 1

[[records]]
record = "probe.trade:system/home"
[records.fields]
name = "Home"
galaxy_km = [212_473_000_000_000_000, -84_000_000_000_000_000, 1_100_000_000_000_000]
stars = ["probe.trade:body/home_sun"]

[[records]]
record = "probe.trade:body/home_sun"
[records.fields]
name = "Home's Sun"
kind = "star"
radius_km = 600_000
"#;

/// The same with a mod that asks for a newer version of the generator.
fn newer() -> String {
    format!(
        "{HOME_TEXT}\n[[records]]\nrecord = \"{GALAXY}\"\n[records.fields]\ngenerator_version = 2\n"
    )
}

/// The same with an area that half of the generated planets and moons have.
const MINES_TEXT: &str = r#"
[[records]]
record = "kjk.space:galaxy/frontier"
[records.fields.settled.areas.mine]
share = 0.5
[records.fields.settled.areas.mine.site]
name = "Mine"
module = "mine"
landings = [{ at = [-60.0, 60.0, 0.0] }]
"#;

/// The cell of a mine.
const MINE: CellId = CellId(40);

fn begins() -> Result<Trip, String> {
    Trip::in_traffic(catalogs_with(HOME_TEXT, |_| Ok(()))?, PRIME, AWAY_M)
}

/// A snapshot of a cell, the level of a new game in which it is, and where the cell is.
pub type Shown = (Arc<Snapshot>, Level, InGalaxy);

/// What a player sees who has been above Halvane Prime for two seconds, for the checks of the
/// views.
pub fn above_halvane() -> Result<Shown, String> {
    let mut trip = begins()?;
    trip.fly(Command::default(), 2.0)?;
    let universe = &mut trip.drive.universe;
    let cell = universe.entity_cell(trip.ship).ok_or("no ship")?;
    let place = universe.in_galaxy(cell).ok_or("the cell is nowhere")?;
    let snapshot = universe.cell_mut(cell).ok_or("no cell")?.snapshot();
    Ok((Arc::new(snapshot), trip.drive.level.clone(), place))
}

/// What the ship's cell knows, and what the ship has as its charts.
struct Known {
    stars: Arc<UniverseCatalog>,
    charts: Option<Arc<GeneratedGalaxies>>,
}

fn known(universe: &mut Universe, ship: sim::SimId) -> Result<Known, String> {
    let cell = universe.entity_cell(ship).ok_or("the ship is in no cell")?;
    let stars = universe.cell(cell).ok_or("no cell")?.sim().level();
    let stars = Arc::clone(stars.universe());
    let craft = universe.craft(ship).ok_or("there is no ship")?;
    let charts = craft.charts.map(|charts| charts.0);
    Ok(Known { stars, charts })
}

impl Known {
    /// The systems that a generator made.
    fn made(&self) -> BTreeSet<InternId> {
        let hand_made = [id(HALVANE), id(HOME)];
        let all = self.stars.systems().map(|system| system.id);
        all.filter(|system| !hand_made.contains(system)).collect()
    }

    fn sectors(&self) -> Vec<[i32; 3]> {
        let charts = self.charts.iter().flat_map(|charts| &charts.sectors);
        charts.map(|(_, sector)| *sector).collect()
    }

    fn sector_of(&self, system: InternId) -> Result<[i32; 3], String> {
        let system = self.stars.system(system).ok_or("no such system")?;
        Ok(sector_of(system.record.galaxy_km))
    }

    /// Whether every system is in one of the `sectors` or beside it.
    fn is_near(&self, sectors: &[[i32; 3]]) -> Result<bool, String> {
        for system in self.made() {
            let at = self.sector_of(system)?;
            let beside = |sector: &[i32; 3]| (0..3).all(|axis| at[axis].abs_diff(sector[axis]) < 2);
            if !sectors.iter().any(beside) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The nearest system from Halvane that is in another sector and has a station, and the
    /// station.
    fn goal(&self) -> Result<(InternId, InternId), String> {
        let own = self.sector_of(id(HALVANE))?;
        let mut found: Option<(f64, InternId, InternId)> = None;
        for system in self.made() {
            let far = self.stars.light_years(id(HALVANE), system);
            let far = far.ok_or("no distance")?;
            let places = &self.stars.system(system).ok_or("no system")?.places;
            let station = (places.iter()).find(|place| self.stars.station(**place).is_some());
            if let Some(station) = station
                && self.sector_of(system)? != own
                && found.is_none_or(|(nearest, ..)| far < nearest)
            {
                found = Some((far, system, *station));
            }
        }
        let (_, system, station) = found.ok_or("no system with a station is near")?;
        Ok((system, station))
    }
}

/// The parts of the journey, each with what was known after it.
struct Journey {
    at_halvane: Known,
    /// In the middle of the jump.
    on_way: Known,
    arrived: Known,
    system: InternId,
    station: InternId,
    /// Whether the station is a real one near the ship.
    is_built: bool,
    at_home: Known,
}

/// Jumps to `goal` and waits until the ship is there. `between` runs in the middle.
fn jumps(
    trip: &mut Trip,
    goal: InternId,
    between: &mut dyn FnMut(&mut Trip) -> Result<(), String>,
) -> Result<(), String> {
    trip.goes(Goal::Jump(goal))?;
    trip.until(Command::default(), 20.0, |trip| {
        let last = trip.told.last().map(|(_, what)| *what);
        Ok(matches!(last, Some(TravelStep::Entered(_))))
    })?;
    trip.fly(Command::default(), 2.0)?;
    between(trip)?;
    trip.until(Command::default(), 120.0, |trip| {
        let last = trip.told.last().map(|(_, what)| *what);
        Ok(matches!(last, Some(TravelStep::Exited(_))))
    })?;
    trip.fly(Command::default(), 2.0)
}

/// The whole journey. `between` runs after each part.
fn journey(
    trip: &mut Trip,
    mut between: impl FnMut(&mut Trip) -> Result<(), String>,
) -> Result<Journey, String> {
    trip.fly(Command::default(), 2.0)?;
    let ship = trip.ship;
    let at_halvane = known(&mut trip.drive.universe, ship)?;
    let (system, station) = at_halvane.goal()?;
    between(trip)?;

    let mut on_way = None;
    jumps(trip, system, &mut |trip| {
        on_way = Some(known(&mut trip.drive.universe, ship)?);
        between(trip)
    })?;
    let arrived = known(&mut trip.drive.universe, ship)?;
    between(trip)?;

    trip.goes(Goal::Cruise(Some(station)))?;
    trip.until_told(300.0, TravelStep::Ended(Some(station)))?;
    trip.fly(Command::default(), 2.0)?;
    let def = arrived.stars.station(station).ok_or("no station")?;
    let vehicle = def.record.vehicle.as_deref().map(InternId::of);
    let cell = trip.drive.universe.entity_cell(ship).ok_or("no ship")?;
    let around = trip.drive.universe.cell_mut(cell).ok_or("no cell")?;
    let is_built = (around.snapshot().crafts.iter())
        .filter_map(|(_, craft)| craft.body)
        .any(|body| Some(body.class) == vehicle);
    between(trip)?;

    // A jump begins farther away from the planet of the station.
    let sun = arrived
        .stars
        .system(system)
        .and_then(|system| system.places.first());
    let sun = *sun.ok_or("the system has no star")?;
    trip.goes(Goal::Cruise(Some(sun)))?;
    trip.until_told(10.0, TravelStep::Started(Some(sun)))?;
    trip.fly(Command::default(), 20.0)?;
    trip.order(TravelOrder::Stop)?;
    jumps(trip, id(HOME), &mut between)?;
    let at_home = known(&mut trip.drive.universe, ship)?;
    Ok(Journey {
        at_halvane,
        on_way: on_way.ok_or("the ship did not jump")?,
        arrived,
        system,
        station,
        is_built,
        at_home,
    })
}

fn there_and_back() -> Result<String, String> {
    let mut trip = begins()?;
    let before = known(&mut trip.drive.universe, trip.ship)?;
    let seen = journey(&mut trip, |_| Ok(()))?;
    let own = seen.at_halvane.sector_of(id(HALVANE))?;
    let there = seen.at_halvane.sector_of(seen.system)?;
    let new = (seen.arrived.made())
        .difference(&seen.at_halvane.made())
        .count();
    let visited = &trip.drive.universe.campaign().scripts.galaxy.generated;
    let was_in: Vec<[i32; 3]> = visited.sectors.iter().map(|(_, sector)| *sector).collect();
    let mut both = vec![own, there];
    both.sort_unstable();
    let is_right = seen.at_halvane.sectors() == [own]
        && seen.on_way.sectors() == both
        && seen.arrived.sectors() == [there]
        && seen.at_halvane.is_near(&[own])?
        && seen.arrived.is_near(&[there])?
        && new > 0
        && seen.is_built
        && seen.at_home.charts.is_none()
        && seen.at_home.made().is_empty()
        && was_in == both
        && visited.made_by[GALAXY].version == 1;
    let name = |stars: &UniverseCatalog, system| -> Option<String> {
        Some(stars.system(system)?.name.clone())
    };
    let station = (seen.arrived.stars.place(seen.station)).map(|place| place.name.clone());
    check(
        is_right,
        format!(
            "the ship knew {} generated systems at the beginning and {} after two seconds. It jumped to {:?} in the sector {there:?} and knew {new} more systems there. It flew to the station {station:?}, which is a real one: {}. At home it knew {} generated systems and had no charts: {}. The game keeps the sectors {was_in:?}",
            before.made().len(),
            seen.at_halvane.made().len(),
            name(&seen.arrived.stars, seen.system),
            seen.is_built,
            seen.at_home.made().len(),
            seen.at_home.charts.is_none(),
        ),
    )
}

/// A game that is saved and loaded after each part of the journey goes on in the same way, and
/// a recording repeats all of it.
fn repeats() -> Result<String, String> {
    let mut plain = begins()?;
    plain.recording = Some(UniverseRecording::start(&mut plain.drive.universe));
    journey(&mut plain, |_| Ok(()))?;
    let mut saved = begins()?;
    let mut loads = 0;
    journey(&mut saved, |trip| {
        loads += 1;
        trip.reload()
    })?;
    let recording = plain.recording.take().ok_or("there is no recording")?;
    let level = plain.drive.level.clone();
    let replayed = UniverseRecording::decode(&recording.encode())
        .map_err(|error| error.to_string())?
        .replay(|cell| level_for(cell, &level));
    let why = replayed.as_ref().err().cloned().unwrap_or_else(String::new);
    let is_same = saved.hash == plain.hash;
    check(
        is_same && replayed.is_ok(),
        format!(
            "equal after {loads} loads {is_same}, in a recording of {} ticks {} {why}",
            recording.ticks.len(),
            replayed.is_ok()
        ),
    )
}

/// The game is saved in a generated system. A newer program loads it, where a mod asks for
/// another version of the generator. The ship is still in the same system. A ship of a new game
/// finds other systems.
fn newer_program() -> Result<String, String> {
    let mut trip = begins()?;
    trip.fly(Command::default(), 2.0)?;
    let ship = trip.ship;
    let old = known(&mut trip.drive.universe, ship)?;
    let (system, _) = old.goal()?;
    jumps(&mut trip, system, &mut |_| Ok(()))?;
    let before = known(&mut trip.drive.universe, ship)?;

    let (vehicles, universe) = catalogs_with(&newer(), |engine| {
        space_api::SpaceEngine::system_generator(engine, FrontierV2)
    })?;
    let mut new_game = Trip::in_traffic((vehicles, universe.clone()), PRIME, AWAY_M)?;
    new_game.fly(Command::default(), 2.0)?;
    let other = known(&mut new_game.drive.universe, new_game.ship)?;

    let head = trip.drive.universe.to_head().encode();
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let level = (trip.drive.level.clone()).with_universe(Arc::new(universe));
    let levels = |cell| level_for(cell, &level);
    let loaded = Universe::from_head(&head, levels, UniverseLoadPolicy::default());
    trip.drive.universe = loaded.map_err(|error| error.to_string())?.universe;
    let at_load = known(&mut trip.drive.universe, ship)?;
    trip.fly(Command::default(), 3.0)?;
    let after = known(&mut trip.drive.universe, ship)?;
    let is_right = at_load.made() == before.made()
        && after.made() == before.made()
        && after.charts == before.charts
        && other.stars.systems().ne(old.stars.systems());
    check(
        is_right,
        format!(
            "the loaded game knows the same {} systems as before. A new game has {} systems around Halvane, and the old one has {}",
            after.made().len(),
            other.made().len(),
            old.made().len()
        ),
    )
}

/// A client gets a cell as the bytes of a snapshot. It has the level of a new game and finds the
/// same systems as the host. What the snapshot of the ship costs is counted.
fn a_client() -> Result<String, String> {
    let mut trip = begins()?;
    let ship = trip.ship;
    trip.fly(Command::default(), 2.0)?;
    let host = known(&mut trip.drive.universe, ship)?;
    let cell = trip.drive.universe.entity_cell(ship).ok_or("no ship")?;
    let cell = trip.drive.universe.cell_mut(cell).ok_or("no cell")?;
    let bytes = cell.snapshot().encode();
    let snapshot = Snapshot::decode(&bytes).map_err(|error| error.to_string())?;
    let mut plain = snapshot.clone();
    for (_, craft) in &mut plain.crafts {
        craft.charts = None;
    }
    let without = plain.encode().len();
    let level = trip.drive.level.clone();
    let knew = level.universe().systems().count();
    let mut client =
        SimWorld::from_snapshot(&snapshot, level).map_err(|error| error.to_string())?;
    let found = Arc::clone(client.level().universe());
    (client.restore_from(&snapshot, &trip.drive.level)).map_err(|error| error.to_string())?;
    let is_right = *found == *host.stars
        && Arc::ptr_eq(client.level().universe(), &found)
        && knew == 2
        && client.snapshot().encode() == bytes;
    check(
        is_right,
        format!(
            "the client knew {knew} systems, and it knows {} like the host. The snapshot has {} bytes, and {without} without the charts of the ship",
            found.systems().count(),
            bytes.len()
        ),
    )
}

/// How long it takes to make the systems of the 27 sectors around Halvane.
fn costs() -> Result<String, String> {
    let (_, universe) = catalogs_with(HOME_TEXT, |_| Ok(()))?;
    let nobody = std::collections::BTreeMap::new();
    let charts = universe.charts_of([id(HALVANE)], &nobody);
    let charts = Arc::new(charts.ok_or("Halvane is in no galaxy")?);
    let since = Instant::now();
    let grown = universe.charted(Some(&charts)).ok_or("nothing grows")?;
    let first_ms = since.elapsed().as_secs_f64() * 1_000.0;
    let since = Instant::now();
    let again = universe.charted(Some(&charts)).ok_or("nothing grows")?;
    let again_ms = since.elapsed().as_secs_f64() * 1_000.0;
    check(
        Arc::ptr_eq(&grown, &again) && again_ms < 5.0,
        format!(
            "{} systems with {} places in {first_ms:.0} ms, and {again_ms:.3} ms when they are known",
            grown.systems().count(),
            grown
                .systems()
                .map(|system| system.places.len())
                .sum::<usize>()
        ),
    )
}

/// The systems of the records, and those of the generator in the sector of Halvane.
fn visited(text: &str) -> Result<(vehicle_api::VehicleCatalog, Arc<UniverseCatalog>), String> {
    let (vehicles, universe) = catalogs_with(text, |_| Ok(()))?;
    let charts = universe.charts_of([id(HALVANE)], &std::collections::BTreeMap::new());
    let charts = charts.ok_or("Halvane is in no galaxy")?;
    Ok((vehicles, Arc::new(universe).visited(&charts)))
}

/// Stations, planets and moons of the generator have markets, and ships fly between them while
/// nobody looks. A mod adds an area for some planets and moons. This changes no market, and every
/// place has an area of its own.
fn people() -> Result<String, String> {
    let (vehicles, universe) = visited(HOME_TEXT)?;
    let markets = |stars: &UniverseCatalog| -> Vec<(InternId, InternId)> {
        stars
            .markets()
            .map(|market| (market.id, market.at))
            .collect()
    };
    let own = markets(&universe);
    let stations = |at: &InternId| universe.station(*at).is_some();
    let in_stations = own.iter().filter(|(_, at)| stations(at)).count();
    let all_stations = (universe.places())
        .filter(|place| place.kind == PlaceKind::Station && place.system != id(HALVANE));
    let all_stations = all_stations.count();
    let system = own.first().and_then(|(_, at)| universe.place(*at));
    let system = system.ok_or("no generated place has a market")?.system;

    let skies = skies(&vehicles, &universe);
    let (mut traffic, mut next) = (Traffic::default(), 0);
    traffic.touch(skies, system, 0, &mut || {
        next += 1;
        Some(UniverseId(next))
    });
    let told = traffic.catch_up_to(skies, 24 * HOUR_MS);
    let fleets = traffic.fleets().count();
    // Only the last hour of a gap is told exactly.
    let traded = (told.iter()).filter(|event| matches!(event.what, TrafficStep::Traded { .. }));
    let places: BTreeSet<InternId> = (told.iter())
        .filter_map(|event| match event.what {
            TrafficStep::Traded { at, .. } | TrafficStep::Arrived(at) => Some(at),
            _ => None,
        })
        .collect();
    let traded = traded.count();

    let (_, with_mines) = visited(&format!("{HOME_TEXT}{MINES_TEXT}"))?;
    let sites: Vec<_> = with_mines.landable().collect();
    let areas: BTreeSet<&str> = sites.iter().map(|site| site.area.as_str()).collect();
    let is_mine = |site: &&space_api::SiteDef| {
        let place = with_mines.place(site.of).map(|place| place.kind);
        let is_ground = matches!(place, Some(PlaceKind::Body(_)));
        files_of_area(&site.area) == "mine" && is_ground
    };
    let bodies = with_mines.places();
    let bodies = bodies.filter(|place| matches!(place.kind, PlaceKind::Body(_)));
    let bodies = bodies.count();
    check(
        in_stations == all_stations
            && own.len() >= 2
            && fleets > 0
            && !places.is_empty()
            && markets(&with_mines) == own
            && !sites.is_empty()
            && areas.len() == sites.len()
            && sites.iter().all(is_mine),
        format!(
            "{} places have markets, {in_stations} of the {all_stations} stations among them. {fleets} groups of ships fly between them. In the last of 24 hours they traded {traded} times and came to {} places. With the mod {} of {bodies} bodies have a mine, and there are {} different ones",
            own.len(),
            places.len(),
            sites.len(),
            areas.len(),
        ),
    )
}

/// A courier jumps to a generated system, flies to a body with a mine, lands there and takes off
/// again. The host hears which area it has to load.
fn lands() -> Result<String, String> {
    let text = format!("{HOME_TEXT}{MINES_TEXT}");
    let mut trip = Trip::in_traffic(catalogs_with(&text, |_| Ok(()))?, PRIME, AWAY_M)?;
    trip.fly(Command::default(), 2.0)?;
    let ship = trip.ship;
    let at_halvane = known(&mut trip.drive.universe, ship)?;
    let mut goal: Option<(f64, InternId, InternId, InternId)> = None;
    for site in at_halvane.stars.landable() {
        let system = at_halvane
            .stars
            .place(site.of)
            .ok_or("no such place")?
            .system;
        let far = at_halvane.stars.light_years(id(HALVANE), system);
        let far = far.ok_or("a system is nowhere")?;
        if goal.is_none_or(|(least, ..)| far < least) {
            goal = Some((far, system, site.of, site.id));
        }
    }
    let (_, system, body, site) = goal.ok_or("no body has a mine")?;
    jumps(&mut trip, system, &mut |_| Ok(()))?;
    trip.goes(Goal::Cruise(Some(body)))?;
    trip.until_told(600.0, TravelStep::Ended(Some(body)))?;
    trip.goes(Goal::Land(site))?;
    trip.until_told(20.0, TravelStep::Descending(site))?;
    trip.fly(Command::default(), 1.0)?;
    let universe = &mut trip.drive.universe;
    let is_wanted = universe.wanted_sites() == [site];
    let area = universe.area_of_site(site).ok_or("nobody knows the area")?;
    let vehicles = trip.drive.level.vehicles();
    let level = level_of("mine", ground(), vehicles)
        .with_universe(Arc::clone(&trip.catalog))
        .renamed(&area);
    let mut frame = CellFrame::root(MINE);
    frame.origin_mm = [7_000_000, 0, 0];
    (trip.drive.universe).activate_cell(MINE, frame, level, WorldConfig::one_seat())?;
    trip.until_told(10.0, TravelStep::Landed(site))?;
    trip.fly(Command::default(), 1.0)?;
    let landed_in = trip.drive.universe.entity_cell(ship);
    trip.goes(Goal::Launch)?;
    trip.until_told(20.0, TravelStep::Launched(site))?;
    trip.until_told(20.0, TravelStep::Risen(body))?;
    let back_in = trip.drive.universe.entity_cell(ship);
    check(
        is_wanted
            && files_of_area(&area) == "mine"
            && area != "mine"
            && landed_in == Some(MINE)
            && back_in.is_some_and(|cell| cell != MINE),
        format!(
            "the host had to load {area}: {is_wanted}. The ship landed in the cell {landed_in:?} and is in {back_in:?} after it took off"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("people in generated systems", people()),
        ("a landing in a generated system", lands()),
        ("a ship visits a generated system", there_and_back()),
        ("a journey that is saved and replayed", repeats()),
        ("an old save in a newer program", newer_program()),
        ("a client knows the same systems", a_client()),
        ("the cost of the systems nearby", costs()),
    ]
}
