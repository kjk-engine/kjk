//! What the checks in `vehicle_probes::on_foot` and in other crates begin with.

use super::*;
use record::parse_record_toml;
use sim::Level;
use sim::combat::sheet::{Sheet, factions};
use sim::module::{ObjectData, Placement, Repute};
use sim::motion::AnimTable;
use std::sync::Arc;
use vehicle_api::VehicleCatalog;

/// Hit points of the people in these checks. They live through every fight.
pub const HP: u16 = 1_000;

/// A light vehicle with a free gun, and a heavy one that no hand weapon can hurt.
pub const RECORDS: &str = r#"
schema = 1

[[records]]
record = "probe.on_foot:vehicle/truck"
[records.fields]
name = "Gun truck"
mass_kg = 1400
hull = [{ at = [0.0, 0.0, 0.2], half = [2.0, 1.0, 0.6] }]
hull_points = 400
armour = "light"
tuning = { air = "kjk.vehicles:handling/speeder_hover" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.9, 0.0, 0.3]
channels = ["flight"]
[records.fields.seats.gunner]
order = 1
kind = "gunner"
at = [-0.8, 0.0, 0.5]
channels = ["turret", "weapon.1"]
[records.fields.hardpoints.turret]
kinds = ["weapon"]
size = 2
at = [-0.8, 0.0, 1.4]
half = [0.4, 0.4, 0.4]
arc = { yaw_deg = [-180.0, 180.0], pitch_deg = [-10.0, 60.0], turn_deg_s = 90.0 }
group = 1
[records.fields.loadout]
turret = "kjk.vehicles:part/twin_laser_turret"

[[records]]
record = "probe.on_foot:vehicle/fortress"
[records.fields]
name = "Fortress"
mass_kg = 60000
hull = [{ at = [0.0, 0.0, 0.6], half = [3.0, 2.0, 1.2] }]
hull_points = 4000
armour = "capital"
tuning = { air = "kjk.vehicles:handling/speeder_hover" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.9, 0.0, 0.3]
channels = ["flight"]
[records.fields.hardpoints.turret]
kinds = ["weapon"]
size = 2
at = [0.0, 0.0, 2.2]
half = [0.4, 0.4, 0.4]
arc = { yaw_deg = [-180.0, 180.0], pitch_deg = [-10.0, 60.0], turn_deg_s = 90.0 }
[records.fields.loadout]
turret = "kjk.vehicles:part/twin_laser_turret"
"#;

pub fn catalog() -> Result<VehicleCatalog, String> {
    let ours = parse_record_toml(RECORDS, "on_foot.rec.toml")?;
    checked(
        &crate::builtin()?
            .records()?
            .with(&[("probe.on_foot".into(), ours)])?,
    )
}

/// The player on level ground among `people`, with the combat of the game.
pub fn among(people: Vec<ObjectData>) -> Result<Drive, String> {
    let mut module = empty_module()?;
    module.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
    (module.placements).extend(people.into_iter().map(Placement::Own));
    let library = sim::probe::library_of([], sim::inventory::Catalog::default());
    let level = Level::new(
        "ground",
        Arc::new(ground()),
        Arc::new(AnimTable::stand_in()),
    )
    .with_stage_plugins(combat_builtin::stage_plugins())
    .with_module(module)
    .with_scripts(library)
    .with_nav(scripts::floor())
    .with_vehicles(Arc::new(catalog()?));
    Drive::in_level(level, false)
}

/// The player on foot with a bike to the left, and somebody at `at` whom the player can talk to.
/// `at` is in metres, and the player looks along the first axis.
pub fn beside_a_talker(at: [f32; 3]) -> Result<Drive, String> {
    let faction = factions::NEUTRAL;
    let talker = ObjectData {
        sheet: Some(Sheet {
            max_hp: HP,
            faction,
            ..Sheet::commoner()
        }),
        faction,
        conversation: "probe_talk".into(),
        ..ObjectData::unknown("probe_talker", at, 180.0)
    };
    among(vec![talker])?.parked(BIKE, [0.0, 2.0, 0.9], false)
}
