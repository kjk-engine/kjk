//! The doorways between the insides of two crafts that are docked.
//!
//! A doorway is a portal that nobody adds by hand. It is there as long as the two
//! crafts are joined at their ports and the insides of both are known cells. It
//! follows from the crafts alone, so a loaded game and a host that has just
//! started make the same one.

use std::collections::BTreeMap;

use collision::UNIT;
use sim_core::universe::{CellFrame, CellKind, FrameMotion, Portal, PortalSpec, RigidXform};
use sim_core::{CellId, SimId};
use sim_world::craft::RigidState;

use crate::universe::Universe;
use crate::world::craft_docks::{Joined, joined};

/// The two highest bits in the number of a doorway. The others are the number of
/// the craft that is held. A craft has only one port in use when it is held, and the
/// number of an entity has neither of the two bits.
pub(crate) const DOORWAY: u32 = 0b10 << 30;

/// Where the box of a doorway begins and ends in front of the port, in metres.
/// Who goes through comes out as far behind the other port as the box begins, so
/// nobody goes back in the next tick.
pub(crate) const BOX_M: [f32; 2] = [0.1, 1.1];

/// How far the seam of a doorway reaches, in metres.
pub(crate) const BAND_M: f32 = 4.0;

/// Whether `portal` is a doorway between two docked crafts, or one between a ship and the area
/// behind a port (`crate::universe_ports`).
pub(crate) const fn is_doorway(portal: &Portal) -> bool {
    portal.spec.id >> 30 == DOORWAY >> 30
}

impl Universe {
    /// The crafts that have an inside of their own, each with that cell. The cell
    /// is not always active.
    pub(crate) fn insides(&self) -> BTreeMap<SimId, CellId> {
        (self.frames().values()).filter_map(inside).collect()
    }

    /// Opens the doorway between two crafts that have docked, and takes away
    /// those of crafts that have parted. A port of a station can lead into an area.
    pub(crate) fn dock_doors(&mut self, joined: &[(CellId, Joined)]) {
        let insides = self.insides();
        let had_none = !self.portals().iter().any(is_doorway);
        let gates = self.gates(joined);
        let gate_doors = self.gate_doors(&gates, &insides);
        if insides.len() < 2 && had_none && gate_doors.is_empty() {
            return;
        }
        let leads_on = |pair: &Joined| gates.iter().any(|gate| gate.held == pair.craft);
        let wanted: Vec<Portal> = (joined.iter())
            .filter(|(_, pair)| !leads_on(pair))
            .filter_map(|(_, pair)| {
                doorway(
                    pair,
                    *insides.get(&pair.craft)?,
                    *insides.get(&pair.parent)?,
                )
            })
            .chain(gate_doors)
            .collect();
        self.replace_portals(wanted, is_doorway);
    }

    /// Every craft that is in its place at a port of another one, with the cell of both.
    pub(crate) fn joined_crafts(&mut self) -> Vec<(CellId, Joined)> {
        let mut all = Vec::new();
        for id in self.active_cell_ids() {
            if let Some(cell) = self.cell_mut(id) {
                all.extend(joined(cell.peek()).into_iter().map(|pair| (id, pair)));
            }
        }
        all
    }
}

/// The craft whose inside the cell of `frame` is.
fn inside(frame: &CellFrame) -> Option<(SimId, CellId)> {
    match frame.motion {
        FrameMotion::Anchored { entity, .. } if frame.kind == CellKind::Interior => {
            Some((entity, frame.id))
        }
        _ => None,
    }
}

/// The doorway of `pair` between the cell inside of the craft and the one inside
/// of its parent. Both boxes are given along the axes of their ports. There is
/// none when a port is out of the reach of a cell.
fn doorway(pair: &Joined, craft: CellId, parent: CellId) -> Option<Portal> {
    let [near, far] = BOX_M.map(|metres| metres / UNIT);
    // The narrower of the two doors is the one that everybody has to fit through.
    let side = |axis: usize| {
        sim_core::math::fmin(pair.port.half[axis], pair.parent_port.half[axis]) / UNIT
    };
    let (low, high) = ([near, -side(1), -side(2)], [far, side(1), side(2)]);
    let mut portal = Portal::new(PortalSpec {
        id: DOORWAY | pair.craft.0,
        cell_a: craft,
        cell_b: parent,
        a_to_b_min_units: low,
        a_to_b_max_units: high,
        b_to_a_min_units: low,
        b_to_a_max_units: high,
        band_half_depth_units: BAND_M / UNIT,
        open: true,
    });
    portal.rest = [
        way_in(craft, &pair.port.at)?,
        way_in(parent, &pair.parent_port.at)?,
    ];
    Some(portal)
}

/// The way from the axes of the doorway `at` to those of the cell inside of its craft.
/// The middle of that cell is the middle of the craft.
pub(crate) fn way_in(cell: CellId, at: &RigidState) -> Option<RigidXform> {
    let there = CellFrame::root(cell).at_craft(at.pos, at.rot)?;
    Some(there.way_to_parent())
}
