//! The star systems of KOTOR and KOTOR 2 (`space_kotor`) compared with the installed
//! games. A planet has the name, the model and the picture of its row in
//! `planetary.2da`, and every area is there and has the name that its record gives.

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
