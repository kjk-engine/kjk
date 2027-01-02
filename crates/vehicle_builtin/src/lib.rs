//! The vehicles that come with kjk.
//!
//! [`register`] adds this crate to an engine: the handling models of
//! `vehicle_handling`, the pilots of `vehicle_ai`, and the vehicles themselves.
//! They are records like those of a mod, and a mod can change every field of
//! them. A project can add its own records to the same registry
//! (`EngineBuilder::registry::<ContentRecords>`). The crate `content_catalog` checks the
//! records of kjk and of the mods together and makes the vehicles of a level from them
//! (`sim::Level::with_vehicles`).

use record::{ContentRecords, own_records};
use sim_world::engine::{EngineBuilder, EngineError, NativePlugin};
use vehicle_api::{VehicleEngine, VehicleModels};

pub use content_catalog::vehicles as catalog;

/// The owner in the ids of the records of this crate.
pub const OWNER: &str = "kjk.vehicles";

/// It goes up when a vehicle or a handling model behaves in another way. Players
/// with different versions cannot play together.
pub const VERSION: &str = "1.0.0";

/// The record files of this crate, each with its name.
const FILES: [(&str, &str); 76] = [
    (
        "afterburner.rec.toml",
        include_str!("../records/afterburner.rec.toml"),
    ),
    (
        "arrowhead.rec.toml",
        include_str!("../records/arrowhead.rec.toml"),
    ),
    (
        "bike_racer.rec.toml",
        include_str!("../records/bike_racer.rec.toml"),
    ),
    (
        "black_paint.rec.toml",
        include_str!("../records/black_paint.rec.toml"),
    ),
    (
        "blue_paint.rec.toml",
        include_str!("../records/blue_paint.rec.toml"),
    ),
    (
        "boarding_pod.rec.toml",
        include_str!("../records/boarding_pod.rec.toml"),
    ),
    (
        "boarding_pod_space.rec.toml",
        include_str!("../records/boarding_pod_space.rec.toml"),
    ),
    ("buoy.rec.toml", include_str!("../records/buoy.rec.toml")),
    (
        "captain.rec.toml",
        include_str!("../records/captain.rec.toml"),
    ),
    (
        "cargo_capsule.rec.toml",
        include_str!("../records/cargo_capsule.rec.toml"),
    ),
    (
        "chaff_launcher.rec.toml",
        include_str!("../records/chaff_launcher.rec.toml"),
    ),
    (
        "concussion_missile.rec.toml",
        include_str!("../records/concussion_missile.rec.toml"),
    ),
    (
        "courier.rec.toml",
        include_str!("../records/courier.rec.toml"),
    ),
    (
        "courier_air.rec.toml",
        include_str!("../records/courier_air.rec.toml"),
    ),
    (
        "courier_salvage.rec.toml",
        include_str!("../records/courier_salvage.rec.toml"),
    ),
    (
        "courier_scout.rec.toml",
        include_str!("../records/courier_scout.rec.toml"),
    ),
    (
        "courier_space.rec.toml",
        include_str!("../records/courier_space.rec.toml"),
    ),
    ("duels.rec.toml", include_str!("../records/duels.rec.toml")),
    (
        "droid_hover.rec.toml",
        include_str!("../records/droid_hover.rec.toml"),
    ),
    (
        "energy.rec.toml",
        include_str!("../records/energy.rec.toml"),
    ),
    (
        "escape_pod.rec.toml",
        include_str!("../records/escape_pod.rec.toml"),
    ),
    (
        "escape_pod_drift.rec.toml",
        include_str!("../records/escape_pod_drift.rec.toml"),
    ),
    (
        "evasive_pilot.rec.toml",
        include_str!("../records/evasive_pilot.rec.toml"),
    ),
    (
        "explosion.rec.toml",
        include_str!("../records/explosion.rec.toml"),
    ),
    (
        "freighter.rec.toml",
        include_str!("../records/freighter.rec.toml"),
    ),
    (
        "freighter_air.rec.toml",
        include_str!("../records/freighter_air.rec.toml"),
    ),
    (
        "freighter_gunship.rec.toml",
        include_str!("../records/freighter_gunship.rec.toml"),
    ),
    (
        "freighter_space.rec.toml",
        include_str!("../records/freighter_space.rec.toml"),
    ),
    (
        "frigate.rec.toml",
        include_str!("../records/frigate.rec.toml"),
    ),
    (
        "frigate_space.rec.toml",
        include_str!("../records/frigate_space.rec.toml"),
    ),
    (
        "furniture.rec.toml",
        include_str!("../records/furniture.rec.toml"),
    ),
    (
        "gun_emplacement.rec.toml",
        include_str!("../records/gun_emplacement.rec.toml"),
    ),
    (
        "heavy_engine.rec.toml",
        include_str!("../records/heavy_engine.rec.toml"),
    ),
    (
        "heavy_laser.rec.toml",
        include_str!("../records/heavy_laser.rec.toml"),
    ),
    (
        "heavy_laser_turret.rec.toml",
        include_str!("../records/heavy_laser_turret.rec.toml"),
    ),
    (
        "heavy_shield.rec.toml",
        include_str!("../records/heavy_shield.rec.toml"),
    ),
    (
        "helmsman.rec.toml",
        include_str!("../records/helmsman.rec.toml"),
    ),
    (
        "hyperdrive.rec.toml",
        include_str!("../records/hyperdrive.rec.toml"),
    ),
    ("ion.rec.toml", include_str!("../records/ion.rec.toml")),
    (
        "ion_engine.rec.toml",
        include_str!("../records/ion_engine.rec.toml"),
    ),
    (
        "jammer.rec.toml",
        include_str!("../records/jammer.rec.toml"),
    ),
    (
        "large_hyperdrive.rec.toml",
        include_str!("../records/large_hyperdrive.rec.toml"),
    ),
    (
        "large_reactor.rec.toml",
        include_str!("../records/large_reactor.rec.toml"),
    ),
    (
        "light_ion.rec.toml",
        include_str!("../records/light_ion.rec.toml"),
    ),
    (
        "light_ion_cannon.rec.toml",
        include_str!("../records/light_ion_cannon.rec.toml"),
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
        "light_shield.rec.toml",
        include_str!("../records/light_shield.rec.toml"),
    ),
    ("mine.rec.toml", include_str!("../records/mine.rec.toml")),
    (
        "missile_launcher.rec.toml",
        include_str!("../records/missile_launcher.rec.toml"),
    ),
    (
        "modular_turret.rec.toml",
        include_str!("../records/modular_turret.rec.toml"),
    ),
    (
        "one_person_pod.rec.toml",
        include_str!("../records/one_person_pod.rec.toml"),
    ),
    (
        "patrol_pilot.rec.toml",
        include_str!("../records/patrol_pilot.rec.toml"),
    ),
    (
        "person_adrift.rec.toml",
        include_str!("../records/person_adrift.rec.toml"),
    ),
    (
        "raider_pilot.rec.toml",
        include_str!("../records/raider_pilot.rec.toml"),
    ),
    (
        "red_paint.rec.toml",
        include_str!("../records/red_paint.rec.toml"),
    ),
    (
        "regular_gunner.rec.toml",
        include_str!("../records/regular_gunner.rec.toml"),
    ),
    (
        "regular_pilot.rec.toml",
        include_str!("../records/regular_pilot.rec.toml"),
    ),
    (
        "riding.rec.toml",
        include_str!("../records/riding.rec.toml"),
    ),
    (
        "scout_droid.rec.toml",
        include_str!("../records/scout_droid.rec.toml"),
    ),
    (
        "seeker.rec.toml",
        include_str!("../records/seeker.rec.toml"),
    ),
    (
        "sensor_cloak.rec.toml",
        include_str!("../records/sensor_cloak.rec.toml"),
    ),
    (
        "shield_overcharger.rec.toml",
        include_str!("../records/shield_overcharger.rec.toml"),
    ),
    (
        "small_arms.rec.toml",
        include_str!("../records/small_arms.rec.toml"),
    ),
    (
        "small_arms_damage.rec.toml",
        include_str!("../records/small_arms_damage.rec.toml"),
    ),
    (
        "small_reactor.rec.toml",
        include_str!("../records/small_reactor.rec.toml"),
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
        "tow_line.rec.toml",
        include_str!("../records/tow_line.rec.toml"),
    ),
    (
        "tractor_beam.rec.toml",
        include_str!("../records/tractor_beam.rec.toml"),
    ),
    (
        "trader_pilot.rec.toml",
        include_str!("../records/trader_pilot.rec.toml"),
    ),
    (
        "twin_laser_turret.rec.toml",
        include_str!("../records/twin_laser_turret.rec.toml"),
    ),
    (
        "veteran_gunner.rec.toml",
        include_str!("../records/veteran_gunner.rec.toml"),
    ),
    (
        "waystation.rec.toml",
        include_str!("../records/waystation.rec.toml"),
    ),
    (
        "workshop.rec.toml",
        include_str!("../records/workshop.rec.toml"),
    ),
    ("wreck.rec.toml", include_str!("../records/wreck.rec.toml")),
];

/// Adds the handling models, the pilots and the vehicles of kjk to an engine.
pub fn register(engine: &mut EngineBuilder) -> Result<(), EngineError> {
    engine.plugin(NativePlugin {
        id: OWNER,
        version: VERSION,
        several_cells: true,
    })?;
    engine.handling_model(vehicle_handling::Atmosphere)?;
    engine.handling_model(vehicle_handling::Hover)?;
    engine.handling_model(vehicle_handling::Rail)?;
    engine.handling_model(vehicle_handling::Space)?;
    engine.handling_model(vehicle_handling::Walker)?;
    engine.handling_model(vehicle_handling::Wheeled)?;
    engine.pilot_model(vehicle_ai::Captain)?;
    engine.pilot_model(vehicle_ai::Fighter)?;
    engine.pilot_model(vehicle_ai::Helmsman)?;
    engine.turret_policy(vehicle_ai::Threat)?;
    records()
        .and_then(|own| engine.registry::<ContentRecords>().add(own))
        .map_err(|why| EngineError::Wrong {
            id: OWNER.to_string(),
            why,
        })
}

/// The handling models, the pilot models and the turret policies that this crate adds to
/// an engine.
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
