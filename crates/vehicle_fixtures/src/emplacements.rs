//! What the checks in `vehicle_probes::emplacements` and in other crates begin with.

use crate::Drive;
use crate::vehicles;
use collision::BoxWorld;
use sim::Command;

pub const DROID: &str = "kjk.vehicles:vehicle/scout_droid";

/// A droid `from_m` metres ahead of the player, who does not have its seat yet.
pub fn beside(from_m: f64) -> Result<Drive, String> {
    let floor = BoxWorld::floor(1_000.0, 0.0, 1.0);
    let mut drive = Drive::with(DROID, [from_m, 0.0, 1.4], false, (floor, vehicles()?))?;
    drive.step(Command::default(), None);
    Ok(drive)
}

/// A droid `from_m` metres ahead of the player, who has its seat.
pub fn steers(from_m: f64) -> Result<Drive, String> {
    let floor = BoxWorld::floor(1_000.0, 0.0, 1.0);
    let mut drive = Drive::with(DROID, [from_m, 0.0, 1.4], false, (floor, vehicles()?))?;
    drive.enter(0);
    Ok(drive)
}
