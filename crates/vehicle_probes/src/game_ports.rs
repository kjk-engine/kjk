//! Checks of the stations of both games and of their ports.
//!
//! Citadel Station, Peragus, Yavin Station and the Star Forge each have a hull and a port that
//! leads into one of their areas (`space_kotor`). The Star Forge belongs to the story: its port is
//! shut until a variable of the scripts says that the story has the Ebon Hawk there. A check with
//! the waystation and a courier shows this rule. Other checks fire at the stations and let the
//! turrets of a station fire at its enemies. The group `ports of the games` of `kjk sim
//! probes` looks for the doors in the areas of the installed games.

use sim::Seat;
use sim::probe::{Checks, check};
use sim_core::{CraftPos, DetQuat, Medium, PartInstanceId, SimId};
use sim_world::craft::{Contact, CraftPilot, RigidState};
use sim_world::notice::Notice;
use sim_world::object::Repute;
use space_api::UniverseCatalog;
use vehicle_api::{Blow, PartRules, VehicleCatalog};
use vfs::Game;

use crate::COURIER;
use crate::docks::DOCK_FRONT;
use crate::port_crews::tells_every_port;
use crate::ports::{HALL, SITE, STATION, TEXT};
use crate::ramps::{AT_DOOR, THROUGH_DOOR};
use crate::traffic::{OTHERS, RAIDERS, catalogs, id};
use crate::travel::{GUEST, PILOT, Trip, catalogs_of};

/// The stations of each game that have a port.
const STATIONS: [(Game, [&str; 2]); 2] = [
    (Game::Kotor1, ["star_forge", "yavin_station"]),
    (Game::Kotor2, ["citadel_station", "peragus_mine"]),
];

/// The site of the hall when the story decides about it, and the number of its variable then.
const OF_STORY: &str = r#"module = "hall"
story_ships = [{ ship = "kjk.vehicles:vehicle/courier", global = "WHERE_IS_IT", is = 7 }]"#;
const THERE: i32 = 7;
const ELSEWHERE: i32 = 8;

fn of_game(game: Game) -> Result<(VehicleCatalog, UniverseCatalog), String> {
    catalogs_of(game, "probe.none", &[])
}

/// Every port of the games is a dock port of its station and leads to an area of that station, and
/// nobody can shoot these stations to pieces.
fn records() -> Result<String, String> {
    let (mut wrong, mut says) = (Vec::new(), Vec::new());
    for (game, wanted) in STATIONS {
        let (vehicles, universe) = of_game(game)?;
        for name in wanted {
            let station = id(&format!("kjk.space:station/{name}"));
            let known = universe.station(station).ok_or(format!("no {name}"))?;
            let hull = (known.record.vehicle.as_deref())
                .and_then(|vehicle| vehicles.vehicle(id(vehicle)))
                .ok_or(format!("{name} has no hull"))?;
            if hull.record.least_hull_points == 0 || !hull.record.spared {
                wrong.push(format!("{name} can be destroyed"));
            }
            if hull.record.sensors_m <= 0.0 || !hull.record.repairs_docked {
                wrong.push(format!("{name} has no sensors or no workshop"));
            }
            if universe.ports_of(station).next().is_none() {
                wrong.push(format!("{name} has no port"));
            }
        }
        for port in universe.ports() {
            let record = &port.record;
            let station = universe.station(id(&record.station));
            let hull = (station.and_then(|station| station.record.vehicle.as_deref()))
                .and_then(|vehicle| vehicles.vehicle(id(vehicle)));
            let is_dock = hull.is_some_and(|hull| {
                let mut points = hull.hardpoints.iter();
                points.any(|point| point.name == record.hardpoint && point.is_dock())
            });
            let site = (record.site.as_deref()).and_then(|site| universe.site(id(site)));
            let is_own = (site.zip(station)).is_some_and(|(site, station)| site.of == station.id);
            let place = record.way_in().place();
            if !is_dock || !is_own || place.is_none() {
                wrong.push(format!(
                    "{}: dock {is_dock}, site of the station {is_own}, place {:?}",
                    port.name, record.at
                ));
            }
            says.push(format!("{} {}", game.key(), port.name));
        }
    }
    check(
        wrong.is_empty(),
        match wrong.is_empty() {
            true => says.join(", "),
            false => wrong.join("; "),
        },
    )
}

/// A pod docks at each port of the games, and the host tells the players in the area what the key
/// needs.
fn told() -> Result<String, String> {
    let mut all = Vec::new();
    for (game, wanted) in STATIONS {
        let own = tells_every_port(|| of_game(game))?;
        if own.len() < wanted.len() {
            return Err(format!("{}: only {own:?}", game.key()));
        }
        all.extend(own);
    }
    Ok(format!(
        "the host tells everything about {}",
        all.join(", ")
    ))
}

/// A site with `story_ships` and without `landings` has a shut port until the story has a ship
/// there. With a landing place, or with `port_stays_open`, the port is always open.
fn only_with_the_story() -> Result<String, String> {
    let text = TEXT.replacen("module = \"hall\"", OF_STORY, 1);
    let (mut trip, station) = Trip::at_station_with(catalogs(&text)?)?;
    let asks = |trip: &mut Trip| trip.drive.universe.wanted_sites().contains(&id(SITE));
    trip.story_says(ELSEWHERE)?;
    trip.presses_dock()?;
    trip.fly(Default::default(), 20.0)?;
    let is_docked = trip.contact(trip.ship) == Some(Contact::Docked(station, DOCK_FRONT));
    let asks_before = asks(&mut trip);
    trip.opens(HALL)?;
    let before = trip.doors();
    trip.story_says(THERE)?;
    let (asks_then, then) = (asks(&mut trip), trip.doors());
    trip.walks(AT_DOOR)?;
    let (cell, _) = trip.walks(THROUGH_DOOR)?;
    trip.story_says(ELSEWHERE)?;
    let after = trip.doors();

    let free = format!("{OF_STORY}\nlandings = [{{ at = [30.0, 30.0, 0.0] }}]");
    let text = TEXT.replacen("module = \"hall\"", &free, 1);
    let (mut trip, station) = Trip::at_station_with(catalogs(&text)?)?;
    trip.story_says(ELSEWHERE)?;
    trip.docks(station)?;
    trip.opens(HALL)?;
    let with_landing = trip.doors();

    let kept = format!("{OF_STORY}\nport_stays_open = true");
    let text = TEXT.replacen("module = \"hall\"", &kept, 1);
    let (mut trip, station) = Trip::at_station_with(catalogs(&text)?)?;
    trip.story_says(ELSEWHERE)?;
    trip.docks(station)?;
    trip.opens(HALL)?;
    let kept_open = trip.doors();
    check(
        is_docked
            && !asks_before
            && asks_then
            && [before, then, after] == [0, 1, 0]
            && cell == HALL
            && with_landing == 1
            && kept_open == 1,
        format!(
            "the ship docks at {STATION}: {is_docked}. Before the story comes there it asks for the area: {asks_before}, and {before} ways lead into it. While the story is there it asks: {asks_then}, {then} ways lead into it, and the second player comes into the cell {}. After that there are {after} ways. With a landing place there are {with_landing} ways without the story, and with `port_stays_open` there are {kept_open}",
            cell.0
        ),
    )
}

/// In a game without flights none of these stations is in space, so no port opens. The galaxy map
/// and the scripts decide where the players go, as they always did.
fn not_without_flights() -> Result<String, String> {
    let mut counts = [0; 2];
    for (game, stations) in STATIONS {
        for name in stations {
            for (count, flies) in counts.iter_mut().zip([false, true]) {
                let place = format!("kjk.space:station/{name}");
                let (drive, universe, ship) =
                    Trip::begin_in_traffic(of_game(game)?, [3_000.0, 0.0, 0.0], |level| level)?;
                let mut trip = Trip::over(drive, universe, (ship, &place), flies);
                trip.fly(Default::default(), 2.0)?;
                let station = trip.drive.universe.station_craft(id(&place));
                *count += usize::from(station.is_some());
            }
        }
    }
    check(
        counts == [0, 4],
        format!(
            "{} of the 4 stations are in space without flights, and {} with flights",
            counts[0], counts[1]
        ),
    )
}

/// A player in the ship who walks up to a port that the story keeps shut is told so once. A player
/// who goes away from it and comes back is told again. After the story has opened the port nobody
/// is told anything. The player in a pod is told once when the pod docks.
fn told_that_it_is_shut() -> Result<String, String> {
    /// Close to the port, a step away from it, and where the second player begins.
    const NEAR: [f32; 2] = [3.0, 2.2];
    const STEP_AWAY: [f32; 2] = [3.0, 1.0];
    const FAR: [f32; 2] = [1.0, 0.0];
    let text = TEXT.replacen("module = \"hall\"", OF_STORY, 1);
    let times = |trip: &Trip, seat: Seat| {
        let told = |(to, notice): &&(Seat, Notice)| *to == seat && *notice == Notice::PortShut;
        trip.heard.iter().filter(told).count()
    };
    /// How long the station needs to pull a ship into its place, in seconds.
    const PULLS_S: f32 = 5.0;
    let docks = |trip: &mut Trip| {
        trip.presses_dock()?;
        trip.fly(Default::default(), PULLS_S)
    };
    let (mut trip, _) = Trip::at_station_with(catalogs(&text)?)?;
    trip.story_says(ELSEWHERE)?;
    docks(&mut trip)?;
    let mut told = vec![times(&trip, GUEST)];
    for goal in [NEAR, STEP_AWAY, NEAR, FAR, NEAR] {
        trip.walks(goal)?;
        trip.fly(Default::default(), 0.2)?;
        told.push(times(&trip, GUEST));
    }
    trip.walks(FAR)?;
    trip.story_says(THERE)?;
    trip.walks(NEAR)?;
    told.push(times(&trip, GUEST));
    let pilot = times(&trip, PILOT);

    let (mut trip, _) = Trip::in_a_pod(&text)?;
    trip.story_says(ELSEWHERE)?;
    let before = times(&trip, PILOT);
    docks(&mut trip)?;
    let in_pod = [before, times(&trip, PILOT)];
    check(
        told == [0, 1, 1, 1, 1, 2, 2] && pilot == 0 && in_pod == [0, 1],
        format!(
            "the player in the ship was told {told:?} times until each place of the walk, the pilot in the seat {pilot} times, and the player in the pod {in_pod:?} times before and after the pod docked"
        ),
    )
}

/// Heavy lasers wear the shields, the parts and the hull of each station of the games down. The
/// station is never out of action, and its hull keeps a quarter of its points.
fn last() -> Result<String, String> {
    const HEAVY: &str = "kjk.vehicles:part/heavy_laser_turret";
    let rules = PartRules::default();
    let (mut wrong, mut says) = (Vec::new(), Vec::new());
    for (game, names) in STATIONS {
        let (vehicles, _) = of_game(game)?;
        let shot = vehicles.gun(id(HEAVY)).ok_or("no heavy laser")?.shot;
        for name in names {
            let own = vehicles.vehicle(id(&format!("kjk.space:vehicle/{name}")));
            let own = own.ok_or(format!("no {name}"))?;
            let body = RigidState::at(CraftPos::default(), DetQuat::IDENTITY);
            let new = vehicles.new_craft(own, body, Medium::Vacuum, PartInstanceId::default);
            let mut now = new.systems.ok_or(format!("{name} has no systems"))?;
            let (shield, hull) = (now.shields, now.hull);
            let generators = own.hardpoints.iter().enumerate();
            let generators = generators.filter(|(_, own)| own.name.starts_with("shield"));
            let generators: Vec<(usize, [f32; 3])> =
                generators.map(|(nth, own)| (nth, own.record.at)).collect();
            let mut over = 0;
            // Enough for the shields, for all generators and for the whole hull.
            let shots = (hull + 20_000) / i32::from(shot.record.damage) * 4;
            for nth in 0..shots as usize {
                let (part, at) = generators[nth % generators.len()];
                let blow = Blow {
                    at,
                    part: Some(part),
                };
                over += vehicles.strike(own, &mut now, shot, &blow, &rules);
            }
            let (left, whole) = (now.hull, vehicles.shield(&now, &rules).points);
            if shield[0] <= 0
                || whole != 0
                || left != own.record.least_hull_points
                || left * 4 != hull
                || over != 0
                || own.is_disabled(Some(&now))
            {
                wrong.push(name);
            }
            says.push(format!(
                "{name} had shields of {} points, and its hull went from {hull} to {left} points. Its broken generators make {whole} points",
                shield[0]
            ));
        }
    }
    check(
        wrong.is_empty(),
        format!("{}. Wrong: {wrong:?}", says.join(". ")),
    )
}

/// A trip of two players near `place`, where the raiders are at war with `faction`.
fn at_war_with(
    faction: u8,
    catalogs: (VehicleCatalog, UniverseCatalog),
    place: (&str, [f64; 3]),
) -> Result<(Trip, SimId), String> {
    let repute = Repute::at_war([RAIDERS, faction]);
    let mut trip = Trip::in_traffic_with(catalogs, place, |level| level.with_factions(repute))?;
    trip.fly(Default::default(), 1.0)?;
    let station = trip.drive.universe.station_craft(id(place.0));
    Ok((trip, station.ok_or("the station is not there")?))
}

impl Trip {
    /// A courier with an AI pilot of `faction` comes `out` metres from the middle of `station`.
    fn comes(&mut self, faction: u8, station: SimId, out: [f32; 3]) -> Result<SimId, String> {
        let universe = &mut self.drive.universe;
        let hub = (universe.craft(station).and_then(|craft| craft.body)).ok_or("no station")?;
        let at = CraftPos::from_metres(hub.body.point(out)).ok_or("out of reach")?;
        let vehicles = std::sync::Arc::clone(self.drive.level.vehicles());
        let courier = vehicles.vehicle(id(COURIER)).ok_or("no courier")?;
        let body = RigidState::at(at, DetQuat::IDENTITY);
        let mut craft = vehicles.new_craft(courier, body, Medium::Vacuum, PartInstanceId::default);
        craft.pilot = Some(CraftPilot::new(id("kjk.vehicles:pilot/regular"), faction));
        let cell = universe.entity_cell(station).ok_or("no cell")?;
        (universe.spawn_craft_in_cell(cell, &craft)).ok_or("no number is left".into())
    }

    /// Whether `one` and `other` fire within `seconds`.
    fn who_fires(&mut self, [one, other]: [SimId; 2], seconds: usize) -> Result<[bool; 2], String> {
        let mut fires = [false; 2];
        for _ in 0..seconds * 10 {
            self.fly(Default::default(), 0.1)?;
            for cell in self.drive.universe.active_cell_ids() {
                let Some(cell) = self.drive.universe.cell_mut(cell) else {
                    continue;
                };
                for shot in &cell.snapshot().shots {
                    fires[0] |= shot.shooter == one;
                    fires[1] |= shot.shooter == other;
                }
            }
        }
        Ok(fires)
    }
}

/// The turrets of Citadel Station fire at raiders. They leave traders and the players alone, and
/// AI pilots do not attack the station, because nobody can destroy it.
fn guards() -> Result<String, String> {
    const CITADEL: &str = "kjk.space:station/citadel_station";
    const FRIENDS: u8 = 2;
    let mut seen = Vec::new();
    for faction in [RAIDERS, FRIENDS] {
        let place = (CITADEL, [1_500.0, 0.0, 0.0]);
        let (mut trip, station) = at_war_with(FRIENDS, of_game(Game::Kotor2)?, place)?;
        let place = |trip: &mut Trip| {
            let craft = trip.drive.universe.craft(station);
            craft.and_then(|craft| craft.body).map(|craft| craft.body)
        };
        let before = place(&mut trip);
        let ship = trip.comes(faction, station, [0.0, 1_200.0, 500.0])?;
        let fires = trip.who_fires([station, ship], 8)?;
        seen.push((fires, before == place(&mut trip)));
    }
    check(
        seen == [([true, false], true), ([false, false], true)],
        format!(
            "whether the station and the ship fired, and whether the station stayed in its place: {:?} with a raider and {:?} with a friend",
            seen[0], seen[1]
        ),
    )
}

/// The station of a mod, which AI pilots attack and can destroy.
const FORT: &str = r#"
schema = 1

[[records]]
record = "kjk.space:station/halvane_waystation"
[records.fields]
vehicle = "probe.fort:vehicle/fort"
faction = 1

[[records]]
record = "probe.fort:vehicle/fort"
[records.fields]
name = "Fort"
mass_kg = 4000000
hull = [{ at = [0.0, 0.0, 0.0], half = [20.0, 20.0, 8.0] }]
hull_points = 900
sensors_m = 8000.0
signature = 3.0
breaks_up_ms = 2000

[records.fields.hardpoints.turret]
kinds = ["weapon"]
size = 2
at = [0.0, 0.0, 9.0]
half = [1.2, 1.2, 0.8]
arc = { yaw_deg = [-180.0, 180.0], pitch_deg = [-5.0, 85.0], turn_deg_s = 100.0 }
group = 1

[records.fields.hardpoints.reactor]
order = 1
kinds = ["reactor"]
size = 2

[records.fields.loadout]
turret = "kjk.vehicles:part/twin_laser_turret"
reactor = "kjk.vehicles:part/small_reactor"

[records.fields.seats.gunner]
kind = "gunner"
at = [0.0, 0.0, 0.0]
channels = ["turret", "weapon.1"]
crew = "kjk.vehicles:gunner/regular"
locked = true
exits = [[0.0, 0.0, 0.0]]
"#;

/// The station of a mod fights with the ships of its enemies, and they destroy it. It does not
/// come back.
fn falls() -> Result<String, String> {
    let catalogs = catalogs_of(Game::Kotor1, "probe.fort", &[("fort.rec.toml", FORT)])?;
    let place = (STATION, [900.0, 0.0, 0.0]);
    let (mut trip, station) = at_war_with(OTHERS, catalogs, place)?;
    let mut ships = Vec::new();
    for side in [-60.0, 0.0, 60.0] {
        ships.push(trip.comes(OTHERS, station, [0.0, 700.0, 200.0 + side])?);
    }
    let fires = trip.who_fires([station, ships[0]], 6)?;
    let mut took_s = 6;
    while trip.drive.universe.craft(station).is_some() && took_s < 90 {
        trip.fly(Default::default(), 1.0)?;
        took_s += 1;
    }
    let is_gone = trip.drive.universe.craft(station).is_none();
    trip.fly(Default::default(), 10.0)?;
    let again = trip.drive.universe.station_craft(id(STATION));
    let is_back = again.is_some_and(|again| trip.drive.universe.craft(again).is_some());
    check(
        fires == [true, true] && is_gone && !is_back,
        format!(
            "the station and a ship of its enemies fired: {fires:?}. The station was gone after {took_s} s: {is_gone}. It was there again 10 s later: {is_back}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("the stations of the games wear down but last", last()),
        ("Citadel Station fires at raiders", guards()),
        ("the station of a mod can be destroyed", falls()),
        ("the records of the games' ports", records()),
        ("the host tells of every port of the games", told()),
        ("a port that waits for the story", only_with_the_story()),
        (
            "a player is told that the story keeps a port shut",
            told_that_it_is_shut(),
        ),
        (
            "the stations of the games without flights",
            not_without_flights(),
        ),
    ]
}
