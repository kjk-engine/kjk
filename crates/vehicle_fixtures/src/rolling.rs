//! What the checks in `vehicle_probes::rolling` and in other crates begin with.

use crate::Drive;
use crate::checked;
use collision::{Brush, BrushWorld};
use record::parse_record_toml;
use sim::Command;
use vehicle_api::VehicleCatalog;

pub const RACER: &str = "probe.wheels:vehicle/racer";

/// The mod with the vehicles.
pub const RECORDS: &str = r#"
schema = 1

[[records]]
record = "probe.wheels:vehicle/rover"
[records.fields]
name = "Rover"
mass_kg = 1400
hull = [{ at = [0.0, 0.0, 0.2], half = [1.9, 0.9, 0.6] }]
tuning = { air = "probe.wheels:handling/rover" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.3, 0.4, 0.3]
channels = ["flight"]
[records.fields.wheels]
front_left = { at = [1.4, 1.0, -0.5], radius_m = 0.5, steers = true }
front_right = { at = [1.4, -1.0, -0.5], radius_m = 0.5, steers = true }
rear_left = { at = [-1.4, 1.0, -0.5], radius_m = 0.5 }
rear_right = { at = [-1.4, -1.0, -0.5], radius_m = 0.5 }

[[records]]
record = "probe.wheels:handling/rover"
[records.fields]
model = "wheeled"
top_speed_m_s = 25.0
boost_speed_m_s = 35.0
accel_m_s2 = 7.0
turn_deg_s = 80.0
turn_radius_m = 6.0

[[records]]
record = "probe.wheels:vehicle/tank"
[records.fields]
name = "Tank"
mass_kg = 20000
hull = [{ at = [0.0, 0.0, 0.3], half = [3.0, 1.5, 0.8] }]
tuning = { air = "probe.wheels:handling/tank" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.3, 0.4, 0.3]
channels = ["flight"]
[records.fields.wheels]
left_1 = { at = [2.4, 1.6, -0.7], radius_m = 0.4 }
left_2 = { at = [0.8, 1.6, -0.7], radius_m = 0.4 }
left_3 = { at = [-0.8, 1.6, -0.7], radius_m = 0.4 }
left_4 = { at = [-2.4, 1.6, -0.7], radius_m = 0.4 }
right_1 = { at = [2.4, -1.6, -0.7], radius_m = 0.4 }
right_2 = { at = [0.8, -1.6, -0.7], radius_m = 0.4 }
right_3 = { at = [-0.8, -1.6, -0.7], radius_m = 0.4 }
right_4 = { at = [-2.4, -1.6, -0.7], radius_m = 0.4 }

[[records]]
record = "probe.wheels:handling/tank"
[records.fields]
model = "wheeled"
steering = "tracks"
top_speed_m_s = 14.0
accel_m_s2 = 4.0
turn_deg_s = 45.0

[[records]]
record = "probe.wheels:vehicle/motorcycle"
[records.fields]
name = "Motorcycle"
mass_kg = 250
hull = [{ at = [0.0, 0.0, 0.1], half = [1.0, 0.25, 0.4] }]
tuning = { air = "probe.wheels:handling/motorcycle" }
[records.fields.seats.pilot]
kind = "pilot"
at = [-0.2, 0.0, 0.4]
channels = ["flight"]
[records.fields.wheels]
front = { at = [0.8, 0.0, -0.3], radius_m = 0.35, steers = true, drives = false }
rear = { at = [-0.8, 0.0, -0.3], radius_m = 0.35 }

[[records]]
record = "probe.wheels:handling/motorcycle"
[records.fields]
model = "wheeled"
top_speed_m_s = 40.0
accel_m_s2 = 9.0
turn_deg_s = 90.0
turn_radius_m = 4.0

[[records]]
record = "probe.wheels:vehicle/walker"
[records.fields]
name = "Walker"
mass_kg = 9000
hull = [{ at = [0.0, 0.0, 0.5], half = [1.6, 1.4, 1.2] }]
tuning = { air = "probe.wheels:handling/walker" }
[records.fields.seats.pilot]
kind = "pilot"
at = [0.3, 0.4, 0.3]
channels = ["flight"]
exits = [[0.0, 2.5, -4.0]]

[[records]]
record = "probe.wheels:handling/walker"
[records.fields]
model = "walker"
height_m = 4.0
stride_m = 5.0
top_speed_m_s = 6.0
accel_m_s2 = 4.0
turn_deg_s = 40.0

[[records]]
record = "probe.wheels:path/round"
[records.fields]
closed = true
points = [
    [60.0, 0.0, 1.0], [42.426, 42.426, 1.0], [0.0, 60.0, 1.0], [-42.426, 42.426, 1.0],
    [-60.0, 0.0, 1.0], [-42.426, -42.426, 1.0], [0.0, -60.0, 1.0], [42.426, -42.426, 1.0],
]

[[records]]
record = "probe.wheels:path/track"
[records.fields]
points = [[0.0, 0.0, 0.5], [100.0, 0.0, 0.5], [200.0, 40.0, 0.5]]

[[records]]
record = "probe.wheels:vehicle/train"
[records.fields]
name = "Train"
mass_kg = 40000
hull = [{ at = [0.0, 0.0, 0.0], half = [6.0, 1.4, 1.4] }]
tuning = { air = "probe.wheels:handling/train" }
path = "probe.wheels:path/round"

[[records]]
record = "probe.wheels:handling/train"
[records.fields]
model = "rail"
driver = "itself"
top_speed_m_s = 20.0
accel_m_s2 = 2.0
height_m = 1.5

[[records]]
record = "probe.wheels:vehicle/racer"
[records.fields]
name = "Racer"
mass_kg = 300
hull = [{ at = [0.0, 0.0, 0.0], half = [1.5, 0.4, 0.4] }]
tuning = { air = "probe.wheels:handling/racer" }
path = "probe.wheels:path/track"
[records.fields.seats.pilot]
kind = "pilot"
at = [0.0, 0.0, 0.3]
channels = ["flight"]

[[records]]
record = "probe.wheels:handling/racer"
[records.fields]
model = "rail"
top_speed_m_s = 60.0
accel_m_s2 = 20.0
height_m = 0.8
half_width_m = 6.0
side_speed_m_s = 8.0
bank = 0.5
"#;

/// The vehicles of kjk and of the mod, with `more` records on top.
pub fn catalog(more: &str) -> Result<VehicleCatalog, String> {
    let mut patches = Vec::new();
    for (name, text) in [("probe.wheels", RECORDS), ("probe.more", more)] {
        if !text.is_empty() {
            let own = parse_record_toml(text, "wheels.rec.toml")?;
            patches.push((name.to_string(), own));
        }
    }
    checked(&crate::builtin()?.records()?.with(&patches)?)
}

/// Level ground, `brushes` on it, and `vehicle` in the air beside the player.
pub fn driving(vehicle: &str, brushes: Vec<Brush>, height: f64) -> Result<Drive, String> {
    let mut world = BrushWorld::new().with(Brush::cuboid(
        [-1_000.0, -1_000.0, -2.0],
        [1_000.0, 1_000.0, 0.0],
    ));
    world.brushes.extend(brushes);
    let at = [0.0, 3.0, height];
    let mut drive = Drive::with(vehicle, at, false, (world, catalog("")?))?;
    drive.run(Command::default(), 2.0);
    if drive.state()?.seats.is_some() {
        drive.enter(0);
        drive.seated(0)?;
    }
    Ok(drive)
}

/// The racer on its track, with the player in the pilot's seat.
pub fn racing() -> Result<Drive, String> {
    driving(RACER, Vec::new(), 1.3)
}
