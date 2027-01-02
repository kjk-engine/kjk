//! What the checks in `vehicle_probes::squads` and in other crates begin with.

use crate::COURIER;
use crate::guns::Fight;
use crate::guns::WHOLE;
use crate::guns::put;
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{CraftPilot, Wing};

pub const REGULAR: &str = "kjk.vehicles:pilot/regular";

pub const ARROWHEAD: &str = "kjk.vehicles:formation/arrowhead";

/// A courier of a squad with an AI pilot, `at` metres from the player's ship.
pub fn member(
    fight: &mut Fight,
    at: [f32; 3],
    yaw: f32,
    (leader, slot): (SimId, u8),
    pilot: CraftPilot,
) -> Result<SimId, String> {
    let middle = fight.middle()?;
    let at = std::array::from_fn(|axis| middle[axis] + at[axis]);
    let wing = (slot > 0).then(|| Wing {
        leader,
        slot,
        formation: InternId::of(ARROWHEAD),
    });
    let pilot = CraftPilot { wing, ..pilot };
    put(
        &mut fight.drive,
        COURIER,
        at,
        (yaw, [0.0; 3]),
        (WHOLE, Some(pilot)),
    )
}

pub fn ally() -> CraftPilot {
    CraftPilot {
        party: true,
        ..CraftPilot::new(InternId::of(REGULAR), factions::NEUTRAL)
    }
}

pub fn pilot(fight: &mut Fight, craft: SimId) -> Result<CraftPilot, String> {
    let state = fight.drive.universe.craft(craft).ok_or("a ship is gone")?;
    state.pilot.ok_or("a ship has no pilot".into())
}
