//! The star systems of KOTOR and KOTOR 2 (`space_kotor`) compared with the installed
//! games. A planet has the name, the model and the picture of its row in
//! `planetary.2da`, and every area is there and has the name that its record gives. Every
//! landing place has ground, and the courier fits on it.

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffValue};
use fmt_odyssey::twoda::TwoDa;
use sim::probe::{Checks, check};
use space_api::{ShownText, UniverseCatalog};
use vfs::Game;

/// The rows that no record has: the ships, and the rows that the games never use.
const NO_PLACE: [&str; 4] = ["ebon_hawk", "endar_spire", "leviathan", "peragus_tutorial"];

/// Runs the checks on the games that this machine has.
pub fn probes() -> Checks {
    let games = [
        ("the planets of KOTOR", Game::Kotor1),
        ("the planets of KOTOR 2", Game::Kotor2),
    ];
    (games.into_iter())
        .map(|(name, game)| (name, planets(game)))
        .collect()
}

/// The ship for which the landing places are made.
const SHIP: &str = "kjk.vehicles:vehicle/courier";

/// How uneven the ground under a ship can be, in metres.
const UNEVEN_M: f32 = 0.8;

/// Loads every area with a landing place, from the games that this machine has.
pub fn landings() -> Checks {
    let games = [
        ("the landing places of KOTOR", Game::Kotor1),
        ("the landing places of KOTOR 2", Game::Kotor2),
    ];
    (games.into_iter())
        .map(|(name, game)| (name, room_to_land(game)))
        .collect()
}

fn room_to_land(game: Game) -> Result<String, String> {
    let discovery = kjk_game::discover();
    let Ok(install) = kjk_game::installs::open(&discovery, game) else {
        return Ok("the game is not installed: skipped".into());
    };
    let installer = crate::scenes::installer(&discovery, game.key())?;
    let universe = install.universe();
    let sites: Vec<_> = (universe.sites())
        .filter(|site| !site.record.landings.is_empty())
        .collect();
    // Each area takes some seconds to load, and the areas have nothing to do with each other.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let look = || {
        let mut found = Vec::new();
        loop {
            let nth = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(site) = sites.get(nth) else {
                return found;
            };
            found.push(uneven_places(&installer, &site.record));
        }
    };
    let found: Vec<Result<Vec<String>, String>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..3).map(|_| scope.spawn(look)).collect();
        (workers.into_iter())
            .flat_map(|worker| {
                (worker.join()).unwrap_or_else(|_| vec![Err("a worker stopped".into())])
            })
            .collect()
    });
    let wrong: Vec<String> = (found.into_iter())
        .flat_map(|found| found.unwrap_or_else(|why| vec![why]))
        .collect();
    let places: usize = sites.iter().map(|site| site.record.landings.len()).sum();
    check(
        wrong.is_empty() && places > 0,
        match wrong.is_empty() {
            true => format!(
                "the courier fits on all {places} places in {} areas",
                sites.len()
            ),
            false => wrong.join("; "),
        },
    )
}

/// What is wrong with the landing places of a site.
fn uneven_places(
    installer: &kjk_game::lifecycle::Installer,
    site: &space_api::records::SiteRecord,
) -> Result<Vec<String>, String> {
    let request = installer.request(&site.module, None, 1);
    let plan = installer.plan_without_encounters(&request);
    let level = plan.map_err(|why| format!("{}: {why}", site.module))?.level;
    let ship = sim::InternId::of(SHIP);
    let mut wrong = Vec::new();
    for (nth, landing) in site.landings.iter().enumerate() {
        let room = sim::landing_room(&level, ship, landing).ok_or("there is no courier")?;
        let has_ground = room.ground_m.is_some_and(|off| off.abs() < UNEVEN_M);
        if !has_ground || room.raised_m > UNEVEN_M || room.blocked > 0 {
            wrong.push(format!("{} place {nth}: {room:?}", site.module));
        }
    }
    Ok(wrong)
}

/// Loads the areas inside of the ships, from the games that this machine has.
pub fn insides() -> Checks {
    let games = [
        ("the ships of KOTOR", Game::Kotor1),
        ("the ships of KOTOR 2", Game::Kotor2),
    ];
    (games.into_iter())
        .map(|(name, game)| (name, room_in_ships(game)))
        .collect()
}

/// A place in an area where a character has to have room.
struct Spot {
    module: String,
    what: String,
    /// The place of the soles, in metres.
    at: [f32; 3],
}

/// How far the floor can be above or below such a place, in metres.
const OFF_FLOOR_M: f32 = 0.25;

/// Every place in the areas of the ships has room for a character: the exits of the seats, the
/// repair spots, the places for the escape pods, and the doors with the way back behind them.
fn room_in_ships(game: Game) -> Result<String, String> {
    let discovery = kjk_game::discover();
    let Ok(install) = kjk_game::installs::open(&discovery, game) else {
        return Ok("the game is not installed: skipped".into());
    };
    let installer = crate::scenes::installer(&discovery, game.key())?;
    let vehicles = install.vehicles();
    let (mut spots, mut ships): (Vec<Spot>, usize) = (Vec::new(), 0);
    let mut tags: Vec<(String, String)> = Vec::new();
    for ship in vehicles.vehicles() {
        let Some(area) = ship.inside_area() else {
            continue;
        };
        ships += 1;
        let there = ship.seen_inside();
        let mut add = |module: &str, what: String, at: [f64; 3]| {
            spots.push(Spot {
                module: module.to_ascii_lowercase(),
                what: format!("{} {what}", ship.name),
                at: at.map(|metres| metres as f32),
            });
        };
        for (nth, seat) in ship.seats.iter().enumerate() {
            for exit in &seat.record.exits {
                let what = format!("exit of seat {nth}");
                add(&area.module, what, there.point(*exit));
            }
        }
        for hardpoint in &ship.hardpoints {
            let record = &hardpoint.record;
            for place in [record.repair_at, record.enter_at].into_iter().flatten() {
                add(&area.module, hardpoint.name.clone(), there.point(place));
            }
        }
        for (name, door) in &area.doors {
            let module = door.module.as_ref().unwrap_or(&area.module);
            if let Some(tag) = &door.tag {
                tags.push((module.to_ascii_lowercase(), tag.clone()));
            }
            let Some(place) = door.place() else { continue };
            // The door looks out of the area. The way back begins behind it.
            for out in [-1.0, 0.0, 0.6] {
                add(
                    module,
                    format!("{name} {out}"),
                    place.point([out, 0.0, 0.0]),
                );
            }
        }
    }
    let modules: std::collections::BTreeSet<&str> = (spots.iter().map(|spot| &*spot.module))
        .chain(tags.iter().map(|(module, _)| &**module))
        .collect();
    let mut wrong = Vec::new();
    for module in &modules {
        let request = installer.request(module, None, 1);
        let plan = installer.plan_without_encounters(&request);
        let level = plan.map_err(|why| format!("{module}: {why}"))?.level;
        for spot in spots.iter().filter(|spot| spot.module == **module) {
            let stands = sim::standing_room(&level, spot.at);
            if !stands.is_some_and(|at| (at[2] - spot.at[2]).abs() < OFF_FLOOR_M) {
                wrong.push(format!(
                    "{module} {} {:.2?}: {stands:.2?}",
                    spot.what, spot.at
                ));
            }
        }
        for (_, tag) in tags.iter().filter(|(own, _)| own == module) {
            let known = level
                .module()
                .is_some_and(|own| own.entry_for(Some(tag)).1.is_some());
            if !known {
                wrong.push(format!("{module} has no {tag}"));
            }
        }
    }
    check(
        wrong.is_empty() && ships > 0,
        match wrong.is_empty() {
            true => format!(
                "a character has room in all {} places of {ships} ships in {} areas",
                spots.len(),
                modules.len()
            ),
            false => wrong.join("; "),
        },
    )
}

fn planets(game: Game) -> Result<String, String> {
    let Ok(install) = kjk_game::installs::open(&kjk_game::discover(), game) else {
        return Ok("the game is not installed: skipped".into());
    };
    let universe = install.universe();
    let base = install.resolver(None)?;
    let table = base.two_da("planetary").ok_or("no planetary.2da")?;
    let mut wrong = Vec::new();
    let mut rows = 0;
    for row in 0..table.cells.len() {
        let label = table
            .text(row, "label")
            .unwrap_or_else(String::new)
            .to_lowercase();
        let Some(name) = table
            .int(row, "name")
            .and_then(|name| u32::try_from(name).ok())
        else {
            continue;
        };
        if NO_PLACE.contains(&label.as_str()) || label.starts_with("live_planet") && row > 11 {
            continue;
        }
        rows += 1;
        if let Err(why) = same(&universe, &table, row, name) {
            wrong.push(format!("{label}: {why}"));
        }
    }
    let mut areas = 0;
    for site in universe.sites() {
        let ShownText::Line(line) = site.record.name else {
            continue;
        };
        areas += 1;
        let module = &site.record.module;
        match area_name(&install.resolver(Some(module))?) {
            Ok(name) if name == line => {}
            other => wrong.push(format!(
                "{module}: named {line}, and the game says {other:?}"
            )),
        }
    }
    check(
        wrong.is_empty() && rows > 0 && areas > 0,
        match wrong.is_empty() {
            true => format!("{rows} planets and stations and {areas} areas are as in the game"),
            false => wrong.join("; "),
        },
    )
}

/// Whether a body or a station has the name `name`, and the model and the picture of
/// `row`.
fn same(universe: &UniverseCatalog, table: &TwoDa, row: usize, name: u32) -> Result<(), String> {
    let line = ShownText::Line(name);
    let place = (universe.systems())
        .flat_map(|system| &system.places)
        .find(|place| universe.shown_name(**place) == Some(&line))
        .ok_or(format!("no record has the name {name}"))?;
    let rows = (universe.body(*place).map(|body| &body.record.map_rows)).or_else(|| {
        universe
            .station(*place)
            .map(|station| &station.record.map_rows)
    });
    if !rows.is_some_and(|rows| rows.iter().any(|own| usize::from(*own) == row)) {
        return Err(format!("the record does not have the row {row}"));
    }
    // A station has no look.
    let Some(body) = universe.body(*place) else {
        return Ok(());
    };
    let look = (universe.look(body.record.look.as_deref())).ok_or("the planet has no look")?;
    let cell = |column: &str| {
        (table.text(row, column))
            .filter(|cell| !cell.is_empty())
            .map(|cell| cell.to_lowercase())
    };
    let own = (look.record.model.clone(), look.record.icon.clone());
    let games = (cell("model"), cell("icon"));
    if own != games {
        return Err(format!("the record has {own:?} and the game {games:?}"));
    }
    Ok(())
}

/// The number of the line that names the area of a module.
fn area_name(module: &vfs::resolver::Resolver) -> Result<u32, String> {
    let gff = |name: &str, kind: ResType| {
        let bytes = module.read(name, kind).ok_or(format!("no {name}"))?;
        Gff::parse(&bytes).map_err(|error| error.to_string())
    };
    let area = (gff("module", ResType::IFO)?.root)
        .resref("Mod_Entry_Area")
        .ok_or("module.ifo names no area")?;
    match gff(&area, ResType::ARE)?.root.get("Name") {
        Some(GffValue::LocString(name)) => Ok(name.strref),
        other => Err(format!("the area's name is {other:?}")),
    }
}
