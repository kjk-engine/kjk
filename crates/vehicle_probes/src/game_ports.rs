//! Checks of the stations of both games and of their ports.
//!
//! Citadel Station, Peragus, Yavin Station and the Star Forge each have a hull and a port that
//! leads into one of their areas (`space_kotor`). The Star Forge belongs to the story: its port is
//! shut until a variable of the scripts says that the story has the Ebon Hawk there. A check with
//! the waystation and a courier shows this rule. The group `ports of the games` of `kjk sim
//! probes` looks for the doors in the areas of the installed games.

use sim::Seat;
use sim::probe::{Checks, check};
use sim_world::craft::Contact;
use sim_world::notice::Notice;
use space_api::UniverseCatalog;
use vehicle_api::VehicleCatalog;
use vfs::Game;

use crate::docks::DOCK_FRONT;
use crate::port_crews::tells_every_port;
use crate::ports::{HALL, SITE, STATION, TEXT};
use crate::ramps::{AT_DOOR, THROUGH_DOOR};
use crate::traffic::{catalogs, id};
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
            if hull.record.hull_points != 0 || !hull.record.spared {
                wrong.push(format!("{name} can be destroyed"));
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
    check(
        is_docked
            && !asks_before
            && asks_then

    let kept = format!("{OF_STORY}\nport_stays_open = true");
    let text = TEXT.replacen("module = \"hall\"", &kept, 1);
    let (mut trip, station) = Trip::at_station_with(catalogs(&text)?)?;
    trip.story_says(ELSEWHERE)?;
    trip.docks(station)?;
    trip.opens(HALL)?;
    let kept_open = trip.doors();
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

pub fn probes() -> Checks {
    vec![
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
