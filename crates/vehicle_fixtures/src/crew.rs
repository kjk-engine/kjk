//! What the checks in `vehicle_probes::crew` and in other crates begin with.

use sim_core::quat::DVec3;
use sim_core::{CellId, DetQuat};

/// A place that a character walks to.
#[derive(Clone, Copy)]
pub struct Goal {
    pub at: [f32; 2],
    /// The character goes on until it is in this cell. Without one it stops at the
    /// place.
    pub into: Option<CellId>,
}

pub const fn to(at: [f32; 2]) -> Goal {
    Goal { at, into: None }
}

pub const fn through(at: [f32; 2], cell: CellId) -> Goal {
    Goal {
        at,
        into: Some(cell),
    }
}

/// The share of a full turn, from -1 to 1, that brings `own` closer to the
/// direction `nose` and turns its top to `top`. The order is that of
/// [`VehicleAxes::new`].
pub fn turn_to(own: DetQuat, nose: DVec3, top: DVec3) -> [f32; 3] {
    let into = own.inverse();
    let (nose, top) = (into.turn(nose), into.turn(top));
    let errors = [
        nose[2].atan2(nose[0]),
        nose[1].atan2(nose[0]),
        (-top[1]).atan2(top[2]),
    ];
    errors.map(|radians| (radians * 1.2).clamp(-1.0, 1.0) as f32)
}
