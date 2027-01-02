//! What the checks in `vehicle_probes::openings` and in other crates begin with.

use sim::{Opening, Universe, opening};
use sim_core::CellId;
use sim_core::math::Vec3;

/// The openings that somebody in `cell` sees.
pub fn seen(universe: &Universe, cell: CellId) -> Vec<Opening> {
    let frames = universe.frames();
    (universe.portals().iter())
        .filter_map(|portal| opening(portal, frames, cell))
        .collect()
}

/// The directions of an opening: through it, to its side and up.
pub fn axes(opening: &Opening) -> [Vec3; 3] {
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|axis| opening.at.turn(axis))
}

/// The middle of an opening, in metres.
pub fn middle(opening: &Opening) -> Vec3 {
    opening.at.apply_metres([0.0; 3])
}
