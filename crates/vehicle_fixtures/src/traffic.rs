//! What the checks in `vehicle_probes::traffic` and in other crates begin with.

use crate::checked;
use record::{ContentRecords, parse_record_toml};
use sim_core::InternId;
use sim_world::engine::{EngineBuilder, EngineError};
use space_api::{GeneratedGalaxies, SpacePlugins, UniverseCatalog};

/// The factions of the raiders and of everybody else.
pub const RAIDERS: u8 = 1;

pub const OTHERS: u8 = 5;

pub fn id(name: &str) -> InternId {
    InternId::of(name)
}

/// The vehicles and the star systems of kjk together with those of the mod `text`.
pub fn catalogs(text: &str) -> Result<(vehicle_api::VehicleCatalog, UniverseCatalog), String> {
    catalogs_with(text, |_| Ok(()))
}

/// The same with what `add` puts into the engine. A mod with an empty `text` has no records.
pub fn catalogs_with(
    text: &str,
    add: impl Fn(&mut EngineBuilder) -> Result<(), EngineError>,
) -> Result<(vehicle_api::VehicleCatalog, UniverseCatalog), String> {
    let mut records: ContentRecords = crate::builtin()?.records()?;
    records.add(space_builtin::records()?)?;
    let own = match text {
        "" => Vec::new(),
        text => parse_record_toml(text, "trade.rec.toml")?,
    };
    let records = records.with(&[("probe.trade".to_string(), own)])?;
    let vehicles = checked(&records)?;
    let mut engine = EngineBuilder::new();
    space_builtin::register(&mut engine).map_err(|error| error.to_string())?;
    add(&mut engine).map_err(|error| error.to_string())?;
    let plugins = SpacePlugins::of(&engine.build());
    let kept = GeneratedGalaxies::default();
    let universe = space_builtin::catalog(&records, &vehicles, &plugins, &kept)
        .map_err(|problems| record::list_problems(&problems))?;
    Ok((vehicles, universe))
}
