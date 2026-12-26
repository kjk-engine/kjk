//! The star system, the generator, the travel rules and the economy that come with kjk.
//!
//! [`register`] adds this crate to an engine: its generators, its travel rules, its economy
//! and the records of its star system. They are records like those of a mod, and a mod can change
//! every field of them. The crate `content_catalog` checks the records of kjk and of the mods
//! together, and it adds the systems that a generator made up.

mod frontier;

use record::{ContentRecords, own_records};
use sim_world::engine::{EngineBuilder, EngineError, NativePlugin};
use space_api::{EconomyEngine, SpaceEngine, TravelEngine};

pub use content_catalog::universe as catalog;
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
