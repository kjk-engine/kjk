//! Checks the records of new content, and makes the vehicles and the star systems of a
//! level from them.
//!
//! The crates of an engine bring records (`EngineBuilder::registry::<ContentRecords>`), and
//! mods change them and add others. [`records_of`] returns the records of an engine.
//! [`vehicles`] and [`universe`] make the catalogues from the records of both. None of
//! them needs a certain crate in the engine. An engine without vehicles and star systems
//! gives empty catalogues, and a mod can still add its own.

use std::collections::BTreeSet;

use record::{ContentRecords, GameRecords, RecordId, RecordProblem, catalog_of};
use sim_world::engine::Engine;
use space_api::{GeneratedGalaxies, SpacePlugins, UniverseCatalog, Value};
use vehicle_api::{CatalogError, VehicleCatalog, VehicleModels, shapes};
use vfs::Game;

/// The owner of the star systems that kjk itself brings.
const OWN_SPACE: &str = "kjk.space";

/// The records that the crates of `engine` bring to the game `game`.
pub fn records_of(engine: &Engine, game: Game) -> Result<ContentRecords, String> {
    let own = engine.registry::<ContentRecords>().cloned();
    let mut own = own.unwrap_or_else(ContentRecords::default);
    let of_game = (engine.registry::<GameRecords>()).and_then(|records| records.of(game));
    if let Some(of_game) = of_game {
        own.add(of_game.clone())?;
    }
    Ok(own)
}

/// Checks every record of the kinds in `vehicle_api::records::schemas`, and makes
/// the catalog from them. All problems are reported, and not only the first one.
pub fn vehicles(
    records: &ContentRecords,
    models: &VehicleModels,
) -> Result<VehicleCatalog, Vec<RecordProblem>> {
    let kinds = vehicle_api::records::schemas().map(|(kind, _)| kind);
    let files = (records.files().iter()).map(|(name, bytes)| (name.as_str(), &**bytes));
    let shapes =
        shapes(files).map_err(|errors| errors.into_iter().map(broken_file).collect::<Vec<_>>())?;
    catalog_of(records, &kinds, |read| {
        let read = read.iter().map(|(id, json)| (id.as_str(), json));
        VehicleCatalog::build(read, models, &shapes)
    })
}

/// The problem with a file of a mod. Its name is one such as
/// `my_mod:collision/station`.
fn broken_file(error: CatalogError) -> RecordProblem {
    let (mod_id, file) = error.record.split_once(':').unwrap_or(("", &error.record));
    RecordProblem {
        mod_id: mod_id.into(),
        file: file.into(),
        line: None,
        error,
    }
}

/// Checks every record of the kinds in `space_api::records::schemas`, and makes
/// the catalog from them. `vehicles` are those of the same records. All problems
/// are reported, and not only the first one.
///
/// The generators in `plugins` fill the galaxies that name one, and the galaxies can name
/// the travel rules in it. `kept` says how the galaxies of a running game came to be. The
/// catalog has the systems of every sector in it, and it is empty when a new game starts.
/// When a mod has a record with the id of a generated one, the generated one is left out. A galaxy
/// with the field `replaces_others` leaves out the star systems of all others.
///
/// The catalogue of a galaxy with a generator grows while the game runs
/// ([`UniverseCatalog::charted`]).
pub fn universe(
    records: &ContentRecords,
    vehicles: &VehicleCatalog,
    plugins: &SpacePlugins,
    kept: &GeneratedGalaxies,
) -> Result<UniverseCatalog, Vec<RecordProblem>> {
    let kinds = space_api::records::schemas().map(|(kind, _)| kind);
    catalog_of(records, &kinds, |read| {
        let read = space_api::without_replaced(read);
        let catalog = universe_of(&read, vehicles, plugins, kept)?;
        let catalog = catalog.with_map_rows(|record, field| is_changed(records, record, field));
        if catalog.generated_galaxies().next().is_none() {
            return Ok(catalog);
        }
        let (read, vehicles, plugins) = (read.into_owned(), vehicles.clone(), plugins.clone());
        let first = catalog.clone();
        Ok(catalog.growing(move |kept| {
            let grown = universe_of(&read, &vehicles, &plugins, kept).map_err(|errors| {
                let lines: Vec<String> = errors.iter().map(ToString::to_string).collect();
                lines.join("\n")
            })?;
            Ok(grown.with_map_rows_of(&first))
        }))
    })
}

/// Whether a mod wrote the field `field` of `record`.
fn is_changed(records: &ContentRecords, record: &str, field: &str) -> bool {
    let record = RecordId::parse(record).ok().and_then(|id| records.get(&id));
    record.is_some_and(|record| {
        let origin = record.origin(field).map(|origin| origin.mod_id.as_str());
        record.fields().contains_key(field) && origin != Some(OWN_SPACE)
    })
}

/// The catalogue of the records `read` and of the systems that the generators write for `kept`.
fn universe_of(
    read: &[(String, Value)],
    vehicles: &VehicleCatalog,
    plugins: &SpacePlugins,
    kept: &GeneratedGalaxies,
) -> Result<UniverseCatalog, Vec<CatalogError>> {
    let read = || read.iter().map(|(id, json)| (id.as_str(), json));
    let mut made = plugins.generators.generate(read(), kept);
    let own: BTreeSet<&str> = read().map(|(id, _)| id).collect();
    let written = (made.records.iter())
        .filter(|record| !own.contains(record.id.as_str()))
        .map(|record| (record.id.as_str(), &record.fields));
    let hand_made = read().map(|(id, json)| (id, made.galaxies.get(id).unwrap_or(json)));
    match UniverseCatalog::build(hand_made.chain(written), vehicles, plugins) {
        Ok(catalog) if made.errors.is_empty() => Ok(catalog),
        built => {
            made.errors.extend(built.err().into_iter().flatten());
            Err(made.errors)
        }
    }
}
