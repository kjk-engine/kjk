//! The openings through which somebody in one cell looks into another one.
//!
//! The doorways between docked ships, the ports of stations that lead into an area, and the
//! ramps of ships are portals ([`Portal`]). Each has an opening with a place and a size. A
//! player's client works them out from the portals that the host tells ([`opening`]), so the host
//! sends nothing more for them.
//!
//! A craft without an inside, such as an escape pod, has no portal. The port of the craft that a
//! player sits in has an opening too, which moves with the craft ([`Opening::seen_with`]).

use std::collections::BTreeMap;

use collision::UNIT;
use sim_core::CellId;
use sim_core::universe::{CellFrame, Portal, RigidXform, half_turn};
use sim_world::craft::RigidState;

use crate::universe_docks::{is_doorway, way_in};
use crate::universe_ramps::{is_ramp, ramp_way};

/// An open doorway, as somebody in one of its two cells sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opening {
    /// The number of its portal.
    pub portal: u32,
    /// The cell behind it.
    pub cell: CellId,
    /// The way from the places of that cell to those of the cell that somebody looks from.
    pub way: RigidXform,
    /// The way from the opening to the cell that somebody looks from. The origin is the middle
    /// of the opening. The first axis leads through it into the other cell, the second one leads
    /// to the side, and the third one leads up.
    pub at: RigidXform,
    /// Half the width and half the height of the opening, in metres.
    pub half: [f32; 2],
}

impl Opening {
    /// This opening of a craft for somebody who sees the craft at `craft`. Its own places are
    /// measured from the middle of the craft (`crate::CraftAtPort::looks_out`).
    pub fn seen_with(&self, craft: &RigidState) -> Option<Opening> {
        let out = way_in(self.cell, craft)?;
        Some(Opening {
            way: self.way.then(out)?,
            at: self.at.then(out)?,
            ..*self
        })
    }
}

/// The opening of `portal` for somebody in the cell `from`. The portal is where it is in `frames`
/// (`Portal::placed`). There is none when the portal is shut, when it does not lead out of this
/// cell, and when it is neither a doorway of ships and stations nor a ramp.
pub fn opening(
    portal: &Portal,
    frames: &BTreeMap<CellId, CellFrame>,
    from: CellId,
) -> Option<Opening> {
    doorway(portal, frames, from).filter(|_| portal.spec.open)
}

/// The same for a portal that is shut. Nobody looks through it, but sounds can be heard through its
/// door.
pub fn shut_opening(
    portal: &Portal,
    frames: &BTreeMap<CellId, CellFrame>,
    from: CellId,
) -> Option<Opening> {
    doorway(portal, frames, from).filter(|_| !portal.spec.open)
}

fn doorway(portal: &Portal, frames: &BTreeMap<CellId, CellFrame>, from: CellId) -> Option<Opening> {
    let spec = &portal.spec;
    let cell = portal.other_side(from)?;
    let axes = portal.axes(from)?;
    let is_ramp = is_ramp(spec.id);
    if !is_ramp && !is_doorway(portal) {
        return None;
    }
    // Both ends of a ramp look out of the ship. Every other opening looks out of its own cell.
    let at = match is_ramp && from == spec.cell_b {
        true => half_turn().then(axes)?,
        false => axes,
    };
    let way = match is_ramp {
        true => ramp_way(portal, cell),
        false => portal.way(frames, cell),
    };
    let half = match is_ramp {
        true => crate::universe_ramps::half_of(spec),
        false => [1, 2].map(|axis| spec.a_to_b_max_units[axis]),
    };
    Some(Opening {
        portal: spec.id,
        cell,
        way: way?,
        at,
        half: half.map(|units| units * UNIT),
    })
}
