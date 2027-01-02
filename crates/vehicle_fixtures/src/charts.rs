//! What the checks in `vehicle_probes::charts` and in other crates begin with.

use crate::traffic::catalogs_with;
use crate::travel::Trip;
use sim::{Command, InGalaxy, Level, Snapshot};
use std::sync::Arc;

pub const PRIME: &str = "kjk.space:body/halvane_prime";

/// The courier begins this far from the middle of the planet, in metres: 20,000 kilometres. A
/// jump can begin there.
pub const AWAY_M: [f64; 3] = [0.0, 0.0, 2.0e7];

/// A system that names no galaxy, 50 light years away from Halvane.
pub const HOME_TEXT: &str = r#"
schema = 1

[[records]]
record = "probe.trade:system/home"
[records.fields]
name = "Home"
galaxy_km = [212_473_000_000_000_000, -84_000_000_000_000_000, 1_100_000_000_000_000]
stars = ["probe.trade:body/home_sun"]

[[records]]
record = "probe.trade:body/home_sun"
[records.fields]
name = "Home's Sun"
kind = "star"
radius_km = 600_000
"#;

pub fn begins() -> Result<Trip, String> {
    Trip::in_traffic(catalogs_with(HOME_TEXT, |_| Ok(()))?, PRIME, AWAY_M)
}

/// A snapshot of a cell, the level of a new game in which it is, and where the cell is.
pub type Shown = (Arc<Snapshot>, Level, InGalaxy);

/// What a player sees who has been above Halvane Prime for two seconds, for the checks of the
/// views.
pub fn above_halvane() -> Result<Shown, String> {
    let mut trip = begins()?;
    trip.fly(Command::default(), 2.0)?;
    let universe = &mut trip.drive.universe;
    let cell = universe.entity_cell(trip.ship).ok_or("no ship")?;
    let place = universe.in_galaxy(cell).ok_or("the cell is nowhere")?;
    let snapshot = universe.cell_mut(cell).ok_or("no cell")?.snapshot();
    Ok((Arc::new(snapshot), trip.drive.level.clone(), place))
}
