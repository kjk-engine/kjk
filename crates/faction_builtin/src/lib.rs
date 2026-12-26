//! The factions that KOTOR and TSL have themselves, as records, so that the factions of mods can
//! say what they think of them.
//!
//! These records say nothing about how the games' factions stand to each other. The table of the
//! area and its scripts decide that, as without this crate.

use faction_api::FactionCatalog;
use faction_api::records::schemas;
use record::{ContentRecords, RecordProblem, catalog_of, own_records};
use sim_world::engine::{EngineBuilder, EngineError, NativePlugin};

/// The owner in the ids of the records of this crate.
pub const OWNER: &str = "kjk.kotor";

/// The name of this crate among the parts of an engine.
pub const PLUGIN: &str = "kjk.factions";

/// It goes up when a record of this crate changes how the game plays. Players with different
/// versions cannot play together.
pub const VERSION: &str = "1.0.0";

/// The record files of this crate, each with its name.
const FILES: [(&str, &str); 1] = [(
    "factions.rec.toml",
    include_str!("../records/factions.rec.toml"),
)];

/// Adds the records of this crate to an engine.
pub fn register(engine: &mut EngineBuilder) -> Result<(), EngineError> {
    engine.plugin(NativePlugin {
        id: PLUGIN,
        version: VERSION,
        several_cells: true,
    })?;
    records()
        .and_then(|own| engine.registry::<ContentRecords>().add(own))
        .map_err(|why| EngineError::Wrong {
            id: PLUGIN.to_string(),
            why,
        })
}

/// The records of this crate. The changes of the mods go on top of them
/// (`RecordDB::content_over`).
pub fn records() -> Result<ContentRecords, String> {
    own_records(OWNER, &FILES)
}

/// Checks every record of the kind `faction`, and makes the catalog from them. All problems are
/// reported, and not only the first one.
pub fn catalog(records: &ContentRecords) -> Result<FactionCatalog, Vec<RecordProblem>> {
    let kinds = schemas().map(|(kind, _)| kind);
    catalog_of(records, &kinds, |read| {
        FactionCatalog::build(read.iter().map(|(id, json)| (id.as_str(), json)))
    })
}
