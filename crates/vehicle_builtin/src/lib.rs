//! The vehicles that come with kjk.
//!
//! [`register`] adds this crate to an engine: the handling models of
//! `vehicle_handling`, the pilots of `vehicle_ai`, and the vehicles themselves.
//! They are records like those of a mod, and a mod can change every field of
//! them. A project can add its own records to the same registry
//! (`EngineBuilder::registry::<ContentRecords>`). [`catalog`] checks the records of
//! kjk and of the mods together and makes the vehicles of a level from them
//! (`sim::Level::with_vehicles`).

use record::{ContentRecords, RecordProblem, catalog_of, own_records};
use sim_world::engine::{EngineBuilder, EngineError, NativePlugin};
use vehicle_api::records::schemas;
use vehicle_api::{VehicleCatalog, VehicleEngine, VehicleModels};

/// The owner in the ids of the records of this crate.
pub const OWNER: &str = "kjk.vehicles";

/// It goes up when a vehicle or a handling model behaves in another way. Players
/// with different versions cannot play together.
pub const VERSION: &str = "1.0.0";

/// The record files of this crate, each with its name.
const FILES: [(&str, &str); 9] = [
    (
        "courier.rec.toml",
        include_str!("../records/courier.rec.toml"),
    ),
    (
        "courier_space.rec.toml",
        include_str!("../records/courier_space.rec.toml"),
    ),
    (
        "energy.rec.toml",
        include_str!("../records/energy.rec.toml"),
    ),
    (
        "light_laser.rec.toml",
        include_str!("../records/light_laser.rec.toml"),
    ),
    (
        "light_laser_cannon.rec.toml",
        include_str!("../records/light_laser_cannon.rec.toml"),
    ),
    (
        "regular_pilot.rec.toml",
        include_str!("../records/regular_pilot.rec.toml"),
    ),
    (
        "speeder_bike.rec.toml",
        include_str!("../records/speeder_bike.rec.toml"),
    ),
    (
        "speeder_hover.rec.toml",
        include_str!("../records/speeder_hover.rec.toml"),
    ),
    (
        "waystation.rec.toml",
        include_str!("../records/waystation.rec.toml"),
    ),
];

/// Adds the handling models, the pilots and the vehicles of kjk to an engine.
pub fn register(engine: &mut EngineBuilder) -> Result<(), EngineError> {
    engine.plugin(NativePlugin {
        id: OWNER,
        version: VERSION,
        several_cells: true,
    })?;
    engine.handling_model(vehicle_handling::Hover)?;
    engine.handling_model(vehicle_handling::Space)?;
    engine.pilot_model(vehicle_ai::Fighter)?;
    records()
        .and_then(|own| engine.registry::<ContentRecords>().add(own))
        .map_err(|why| EngineError::Wrong {
            id: OWNER.to_string(),
            why,
        })
}

/// The handling models and the pilot models that this crate adds to an engine.
pub fn models() -> VehicleModels {
    let mut engine = EngineBuilder::new();
    // An empty engine refuses nothing: no model of this crate is there twice.
    let _ = register(&mut engine);
    std::mem::take(engine.registry::<VehicleModels>())
}

/// The records of this crate. The changes of the mods go on top of them
/// (`RecordDB::content_over`).
pub fn records() -> Result<ContentRecords, String> {
    own_records(OWNER, &FILES)
}

/// Checks every record of the kinds in `vehicle_api::records::schemas`, and makes
/// the catalog from them. All problems are reported, and not only the first one.
pub fn catalog(
    records: &ContentRecords,
    models: &VehicleModels,
) -> Result<VehicleCatalog, Vec<RecordProblem>> {
    let kinds = schemas().map(|(kind, _)| kind);
    catalog_of(records, &kinds, |read| {
        VehicleCatalog::build(read.iter().map(|(id, json)| (id.as_str(), json)), models)
    })
}
