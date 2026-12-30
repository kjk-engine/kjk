//! The doorways between the insides of two crafts that are docked.
//!
//! A doorway is a portal that nobody adds by hand. It is there as long as the two
//! crafts are joined at their ports and the insides of both are known cells. It
//! follows from the crafts alone, so a loaded game and a host that has just
//! started make the same one.
//!
//! The rooms of two ships meet at their ports, so people see and fight through the
//! doorway. An area of the game that is the inside of a ship is not where the port is.
//! People then come out at a door of the area (`crate::universe_ports`).

use std::collections::{BTreeMap, BTreeSet};

use sim_core::universe::{CellFrame, CellKind, FrameMotion, Portal, RigidXform, frame_and_parents};
use sim_core::{CellId, SimId};
use sim_world::craft::RigidState;

use crate::universe::Universe;
use crate::universe_ports::way_between;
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
    /// those of crafts that have parted and those that a mod has shut. A port of a station can
    /// lead into an area.
    pub(crate) fn dock_doors(&mut self, joined: &[(CellId, Joined)]) {
        let insides = self.insides();
        let had_none = !self.portals().iter().any(is_doorway);
        let gates = self.gates(joined);
        let is_shut = |held| {
            let mut all = joined.iter();
            all.any(|(_, pair)| pair.craft == held && pair.is_shut)
        };
        self.tell_of_shut_ports(&gates, &insides);
        let gate_doors = self.gate_doors(&gates, &insides, is_shut);
        if insides.len() < 2 && had_none && gate_doors.is_empty() {
            return;
        }
        let mut wanted = gate_doors;
        for (home, pair) in joined.iter().filter(|(_, pair)| !pair.is_shut) {
            if gates.iter().any(|gate| gate.held == pair.craft) {
                continue;
            }
            let ends = (insides.get(&pair.craft)).zip(insides.get(&pair.parent));
            let Some((&craft, &parent)) = ends else {
                continue;
            };
            let one = self.end_inside((*home, pair.craft), craft, &pair.port);
            let other = self.end_inside((*home, pair.parent), parent, &pair.parent_port);
            wanted.extend(
                (one.zip(other)).and_then(|(one, other)| way_between(pair.craft, [one, other])),
            );
        }
        self.replace_portals(wanted, is_doorway);
    }

    /// The ships that people leave through their insides, also those that still wait for the area
    /// inside of them.
    pub(crate) fn ships_with_insides(&self) -> BTreeSet<SimId> {
        let waiting = self.space.awaited.keys().copied();
        self.insides().into_keys().chain(waiting).collect()
    }

    /// The cells inside of ships that a player walks about in, each with its ship.
    pub(crate) fn decks_walked_in(&self) -> BTreeMap<CellId, SimId> {
        let decks = self.decks();
        (self.seats().values())
            .filter_map(|home| Some((*home, *decks.get(home)?)))
            .collect()
    }

    /// The cells inside of ships, each with its ship. A ship whose inside is an area of the
    /// game can have several of them.
    pub(crate) fn decks(&self) -> BTreeMap<CellId, SimId> {
        let ship = |deck: &CellFrame| {
            (frame_and_parents(self.frames(), deck.id))
                .take_while(|frame| frame.kind == CellKind::Interior)
                .find_map(|frame| Some(inside(frame)?.0))
        };
        (self.frames().values())
            .filter_map(|frame| Some((frame.id, ship(frame)?)))
            .collect()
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

/// The way from the axes of the doorway `at` to those of the cell `cell`. The doorway is seen
/// from that cell.
pub(crate) fn way_in(cell: CellId, at: &RigidState) -> Option<RigidXform> {
    let there = CellFrame::root(cell).at_craft(at.pos, at.rot)?;
    Some(there.way_to_parent())
}
