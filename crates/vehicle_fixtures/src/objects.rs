//! What the checks in `vehicle_probes::objects` and in other crates begin with.

use crate::checked;
use crate::guns::Fight;
use crate::holding;
use crate::news::Heard;
use record::parse_record_toml;
use sim::notice::Notice;
use sim::{Command, Snapshot};
use sim_core::craft::NewObject;
use sim_core::math::Vec3;
use sim_core::{InternId, SimId};
use sim_world::craft::vehicle_buttons;
use std::sync::Arc;
use vehicle_api::VehicleCatalog;

pub const TEXT: &str = r#"
schema = 1

[[records]]
record = "probe.objects:object/capsule"
[records.fields]
name = "Cargo Capsule"
hull = [{ at = [0.0, 0.0, 0.0], half = [3.0, 2.5, 2.5] }]
hull_points = 100
use_m = 40.0
use_text = "Take the capsule on board"
used_up = true
[records.fields.ports.lock]
kinds = ["dock"]
at = [3.0, 0.0, 0.0]

[[records]]
record = "probe.objects:object/mine"
[records.fields]
name = "Mine"
hull = [{ at = [0.0, 0.0, 0.0], half = [1.0, 1.0, 1.0] }]
solid = false
hull_points = 25
used_by = "near"
use_m = 60.0

[[records]]
record = "probe.objects:object/buoy"
[records.fields]
name = "Buoy"
hull = [{ at = [0.0, 0.0, 0.0], half = [1.0, 1.0, 1.0] }]
solid = false
stays_s = 3

[[records]]
record = "probe.objects:object/beacon"
[records.fields]
name = "Beacon"
hull = [{ at = [0.0, 0.0, 0.0], half = [6.0, 6.0, 6.0] }]
solid = false
use_m = 200.0

[[records]]
record = "probe.objects:object/asteroid"
[records.fields]
name = "Asteroid"
hull = [{ at = [0.0, 0.0, 0.0], half = [60.0, 60.0, 60.0] }]
blocks_sensors = true
"#;

/// The vehicles of kjk and the five objects.
pub fn catalog() -> Result<VehicleCatalog, String> {
    catalog_with("")
}

pub fn catalog_with(more: &str) -> Result<VehicleCatalog, String> {
    let own = parse_record_toml(&format!("{TEXT}{more}"), "objects.rec.toml")?;
    checked(
        &crate::builtin()?
            .records()?
            .with(&[("probe.objects".to_string(), own)])?,
    )
}

/// An object that stands still, `at` metres from `near`.
pub fn new(object: &str, near: SimId, at: Vec3) -> NewObject {
    NewObject {
        object: InternId::of(object),
        near,
        key: 0,
        at_cm: at.map(|part| (part * 100.0).round() as i32),
        vel_cm_s: [0; 3],
        turn: [0; 3],
        stays_ms: None,
        exact: None,
    }
}

/// The objects of the cell by their numbers.
pub fn objects(snapshot: &Snapshot) -> Vec<SimId> {
    let all = snapshot.crafts.iter();
    let own = all.filter(|(_, craft)| craft.object.is_some());
    own.map(|(id, _)| *id).collect()
}

/// A player in a courier in open space, whose nose points along the X axis.
pub fn flight() -> Result<Fight, String> {
    let mut fight = Fight::among_vehicles(catalog()?)?;
    fight.drive.universe.keep_mod_events(true);
    Ok(fight)
}

/// Puts an object `at` metres from the player's ship.
pub fn put(fight: &mut Fight, object: &str, at: Vec3) -> Result<SimId, String> {
    fight.target(object, at, 0.0, [0.0; 3])
}

/// The player flies a courier beside a wreck and searches it. The level, and what is there before and
/// after that.
pub fn at_a_wreck() -> Result<(sim::Level, Arc<Snapshot>, Arc<Snapshot>), String> {
    let mut fight = flight()?;
    put(&mut fight, "kjk.vehicles:object/wreck", [45.0, 20.0, 0.0])?;
    fight.wait(0.5);
    let before = Arc::new(fight.drive.snapshot()?);
    presses(&mut fight, vehicle_buttons::USE_OBJECT);
    let after = Arc::new(fight.drive.snapshot()?);
    Ok((fight.drive.level().clone(), before, after))
}

/// The pilot holds a key for a while. What the pilot is told and what the mods hear.
pub fn presses(fight: &mut Fight, button: u16) -> (Vec<Notice>, Heard) {
    let key = holding(Command::default(), button);
    let mut told = Vec::new();
    for command in [key; 12].into_iter().chain([Command::default(); 2]) {
        fight.drive.step(command, None);
        told.extend(fight.drive.notices());
    }
    (told, Heard::from(&mut fight.drive.universe))
}
