//! The star system, the generator, the travel rules and the economy that come with kjk.
//!
//! [`register`] adds this crate to an engine: its generators, its travel rules, its economy
//! and the records of its star system. They are records like those of a mod, and a mod can change
//! every field of them. [`catalog`] checks the records of kjk and of the mods
//! together, and it adds the systems that a generator made up.

mod frontier;

use std::collections::BTreeSet;

use record::{ContentRecords, RecordProblem, catalog_of, own_records};
use sim_world::engine::{EngineBuilder, EngineError, NativePlugin};
use space_api::records::schemas;
use space_api::{
    EconomyEngine, GeneratedGalaxies, SpaceEngine, SpacePlugins, TravelEngine, UniverseCatalog,
};
use vehicle_api::VehicleCatalog;

pub use frontier::FrontierV1;

/// The owner in the ids of the records of this crate.
pub const OWNER: &str = "kjk.space";

/// It goes up when a record of this crate changes how the game plays. Players
/// with different versions cannot play together.
pub const VERSION: &str = "1.0.0";

/// The record files of this crate, each with its name.
const FILES: [(&str, &str); 3] = [
    (
        "halvane.rec.toml",
        include_str!("../records/halvane.rec.toml"),
    ),
    (
        "hyperdrive.rec.toml",
        include_str!("../records/hyperdrive.rec.toml"),
    ),
    (
        "market.rec.toml",
        include_str!("../records/market.rec.toml"),
    ),
];

/// Adds the generators, the travel rules, the economy and the star system of kjk to an engine.
pub fn register(engine: &mut EngineBuilder) -> Result<(), EngineError> {
    engine.plugin(NativePlugin {
        id: OWNER,
        version: VERSION,
        several_cells: true,
    })?;
    engine.system_generator(FrontierV1)?;
    engine.travel_rules(space_core::Hyperdrive)?;
    engine.economy_model(space_core::Market)?;
    records()
        .and_then(|own| engine.registry::<ContentRecords>().add(own))
        .map_err(|why| EngineError::Wrong {
            id: OWNER.to_string(),
            why,
        })
}

/// The records of this crate. The changes of the mods go on top of them
/// (`RecordDB::content_over`).
pub fn records() -> Result<ContentRecords, String> {
    own_records(OWNER, &FILES)
}

/// Checks every record of the kinds in `space_api::records::schemas`, and makes
/// the catalog from them. `vehicles` are those of the same records. All problems
/// are reported, and not only the first one.
///
/// The generators in `plugins` fill the galaxies that name one, and the galaxies can name
/// the travel rules in it. `kept` says how the galaxies of a running game came to be. The catalog has the systems of every sector in it, and
/// it is empty when a new game starts. When a mod has a record with the id of a
/// generated one, the generated one is left out.
pub fn catalog(
    records: &ContentRecords,
    vehicles: &VehicleCatalog,
    plugins: &SpacePlugins,
    kept: &GeneratedGalaxies,
) -> Result<UniverseCatalog, Vec<RecordProblem>> {
    let kinds = schemas().map(|(kind, _)| kind);
    catalog_of(records, &kinds, |read| {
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
    })
}
