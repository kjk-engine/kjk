//! What the checks in `vehicle_probes::hatches` and in other crates begin with.

use crate::CELL as SPACE;
use crate::ports::HALL;
use crate::ports::TEXT;
use crate::travel::Trip;
use sim::{CraftAtPort, Level, Snapshot, Universe};
use sim_core::{CellId, SimId};
use std::sync::Arc;

/// What the host tells the players in open space about crafts at ports.
pub fn told(universe: &mut Universe) -> Vec<CraftAtPort> {
    (universe.crafts_at_ports().remove(&SPACE)).unwrap_or_else(Vec::new)
}

/// A player in the seat of a pod that is at the port of a station, and what the player's computer
/// has of it.
pub struct InPod {
    pub level: Level,
    pub snapshot: Arc<Snapshot>,
    /// What the host tells about crafts at ports.
    pub told: Arc<[CraftAtPort]>,
    pub pod: SimId,
    /// The character of the player.
    pub player: SimId,
    /// The cell behind the port.
    pub hall: CellId,
}

/// A pod at the port of a station whose area runs.
pub fn at_the_port() -> Result<InPod, String> {
    let (mut trip, station) = Trip::in_a_pod(TEXT)?;
    trip.docks(station)?;
    trip.opens_hall()?;
    let told = told(&mut trip.drive.universe).into();
    Ok(InPod {
        level: trip.drive.level().clone(),
        snapshot: Arc::new(trip.drive.snapshot()?),
        told,
        pod: trip.ship,
        player: trip.drive.player(),
        hall: HALL,
    })
}
