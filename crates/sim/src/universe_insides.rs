//! The insides that ships get by themselves.
//!
//! The record of a ship can describe the room inside of it (`InsideRecord`). While such a
//! ship flies in open space and a player is aboard, the universe keeps a cell for this room,
//! so that the player can stand up and walk about. The cell follows the ship like every other
//! inside (`crate::anchor`). A ship or a station at which such a ship is docked has one too,
//! so that people can walk from one into the other.
//!
//! The room stays while the ship lands, because people leave the ship over its ramp. When no
//! player is aboard any more, the cell ends. If somebody or something is still in it, it is
//! stored instead, and the next player who comes aboard finds it as it was. A room that nobody
//! is in is also stored when another cell needs its place, and it comes back when a place is
//! free.
//!
//! This happens once a second together with everything else in open space
//! (`crate::universe_space`), and only in a universe whose space lives.

use std::collections::{BTreeMap, BTreeSet};

use sim_core::universe::{CellFrame, FrameMotion};
use sim_core::{CellId, CellKind, InternId, SimId};

use crate::universe::Universe;
use crate::world::{Level, WorldConfig};

/// A ship that needs its room.
#[derive(Debug, Clone, Copy)]
struct Needs {
    /// The cell that the ship is in.
    home: CellId,
    /// The record of the ship.
    class: InternId,
}

impl Universe {
    /// Whether the universe made `cell` as the inside of a ship.
    pub(crate) fn is_room(&self, cell: CellId) -> bool {
        self.space.rooms.contains_key(&cell)
    }

    /// The active insides that the universe made, each with the record of its ship.
    pub fn rooms(&self) -> BTreeMap<CellId, InternId> {
        let rooms = self.space.rooms.iter();
        rooms
            .filter(|(cell, _)| self.cell(**cell).is_some())
            .map(|(cell, class)| (*cell, *class))
            .collect()
    }

    /// The level of the room `cell`, when the game's level for this place is `level`. There
    /// is none when `cell` is no such room, or when the game has no such ship.
    pub(crate) fn room_level(&self, cell: CellId, level: &Level) -> Option<Level> {
        level.inside_of(*self.space.rooms.get(&cell)?)
    }

    /// Makes the insides of the ships that need one, and ends or stores those that nobody
    /// needs.
    pub(crate) fn live_in_ships(&mut self, now: u64) {
        let needed = self.ships_with_players();
        self.leave_rooms(&needed, now);
        let mut have = self.insides();
        for (ship, Needs { home, class }) in needed {
            let known = have.get(&ship).copied();
            if known.is_some_and(|room| self.cell(room).is_some() || !self.is_room(room)) {
                continue;
            }
            // A ship on the ground keeps its room, but it does not get one there.
            let flies = (self.frames().get(&home)).is_some_and(|frame| self.is_open(frame));
            if !flies || !self.has_place_for_a_room() {
                continue;
            }
            let like = self.space.like(home);
            let level = (self.open_level(home)).and_then(|level| level.inside_of(class));
            let Some(level) = level else { continue };
            let Some(room) = known.or_else(|| self.space.new_number()) else {
                return;
            };
            let frame = CellFrame {
                parent: Some(home),
                motion: FrameMotion::Anchored {
                    cell: home,
                    entity: ship,
                },
                ..CellFrame::root(room).of_kind(CellKind::Interior)
            };
            let config = WorldConfig::one_seat();
            if self.activate_cell(room, frame, level, config).is_ok() {
                self.space.note_like(room, like);
                self.space.rooms.insert(room, class);
                have.insert(ship, room);
            }
        }
        self.follow_anchors();
    }

    /// The active rooms that nobody is in.
    pub(crate) fn idle_rooms(&mut self) -> Vec<CellId> {
        let used = self.cells_with_characters();
        let rooms = self.rooms().into_keys();
        rooms.filter(|room| !used.contains(room)).collect()
    }

    /// Stores rooms that nobody is in until `more` other cells can be active. A ship cannot
    /// fly on, land or arrive without a cell, but its crew can wait for the room.
    pub(crate) fn make_places(&mut self, more: usize) {
        let most = usize::from(self.mode().max_active_cells());
        let over = (self.active_cell_ids().len() + more).saturating_sub(most);
        if over > 0 {
            for room in self.idle_rooms().into_iter().take(over) {
                // Without a place the other cell cannot be active, and its caller hears of it.
                let _ = self.demote_cell(room);
            }
        }
    }

    /// Whether one more room can be active. The other cells need places too, so the rooms
    /// have only a share of them, and one place stays free.
    fn has_place_for_a_room(&self) -> bool {
        let most = u64::from(self.mode().max_active_cells());
        let share = self.rules().space.insides.most_share;
        let [rooms, active] = [self.rooms().len(), self.active_cell_ids().len()];
        (rooms as u64 + 1) * 1_000 <= most * share && active as u64 + 1 < most
    }

    /// The ships with a room in their record that a player is aboard of, and those that such
    /// a ship is docked to or that are docked to it.
    fn ships_with_players(&mut self) -> BTreeMap<SimId, Needs> {
        let insides = self.insides();
        let homes = self.seat_cells();
        let mut crewed: BTreeSet<SimId> = BTreeSet::new();
        for (ship, room) in &insides {
            if homes.values().any(|home| home == room) {
                crewed.insert(*ship);
            }
        }
        let cells: BTreeSet<CellId> = homes.values().copied().collect();
        for cell in cells {
            if let Some(cell) = self.cell_mut(cell) {
                crewed.extend(crate::world::craft_seats::with_players(cell.peek()));
            }
        }
        if crewed.is_empty() {
            return BTreeMap::new();
        }
        for (_, pair) in self.joined_crafts() {
            for (one, other) in [(pair.craft, pair.parent), (pair.parent, pair.craft)] {
                if crewed.contains(&one) {
                    crewed.insert(other);
                }
            }
        }
        let needs = |ship: SimId| {
            let home = self.entity_cell(ship)?;
            let cell = self.cell_mut(home)?;
            let class = cell.craft_body(ship)?.class;
            let vehicle = cell.sim().level().vehicles().vehicle(class)?;
            vehicle.record.inside.as_ref()?;
            Some((ship, Needs { home, class }))
        };
        crewed.into_iter().filter_map(needs).collect()
    }

    /// Ends the rooms of ships that are not in `needed`. One that has something in it is
    /// stored after a while.
    fn leave_rooms(&mut self, needed: &BTreeMap<SimId, Needs>, now: u64) {
        let after = self.rules().space.cells.empty_after_ms;
        let homes: BTreeSet<CellId> = self.seat_cells().into_values().collect();
        let ships: BTreeMap<CellId, SimId> = (self.insides().into_iter())
            .map(|(ship, room)| (room, ship))
            .collect();
        for room in self.space.rooms.keys().copied().collect::<Vec<_>>() {
            let is_needed = ships
                .get(&room)
                .is_some_and(|ship| needed.contains_key(ship));
            if is_needed || homes.contains(&room) {
                self.space.unused.remove(&room);
                continue;
            }
            if !self.frames().contains_key(&room) {
                self.space.end(room);
                continue;
            }
            if self.cell(room).is_none() {
                continue;
            }
            let since = *self.space.unused.entry(room).or_insert(now);
            if self.loose(room).is_empty() {
                if !self.has_client(room) {
                    self.end_cell(room);
                }
            } else if now.saturating_sub(since) >= after && self.demote_cell(room).is_ok() {
                self.space.unused.remove(&room);
            }
        }
    }
}
