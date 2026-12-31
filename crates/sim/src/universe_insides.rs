//! The insides that ships get by themselves.
//!
//! The record of a ship can describe the room inside of it (`InsideRecord`). While such a
//! ship flies in open space and a player is aboard, the universe keeps a cell for this room,
//! so that the player can stand up and walk about. The cell follows the ship like every other
//! inside (`crate::anchor`). A ship or a station at which such a ship is docked has one too,
//! so that people can walk from one into the other. A ship at a port that leads into an area has
//! one while a player is in this area, so that the player can go back aboard.
//!
//! The room stays while the ship lands, because people leave the ship over its ramp. When no
//! player is aboard any more, the cell ends. If somebody or something is still in it, it is
//! stored instead, and the next player who comes aboard finds it as it was. The room of a ship
//! that stands with its ramp down is stored too. It comes back when a player on foot comes near
//! the ship, because there is no way in over the ramp without it. A room that nobody is in is
//! also stored when another cell needs its place, and it comes back when a place is free.
//!
//! The record can name an area of the game instead of a room (`InsideArea`), such as `ebo_m12aa`
//! for the Ebon Hawk. The host loads this area like one that players go to
//! ([`Universe::wanted_modules`]), and then its cell follows the ship. It keeps its number, and
//! its own doors lead where they always do. The other areas of the ship follow it. Such a ship
//! has its area also on the ground while a player is near it, because people walk in over its
//! ramp. A game has each area once, so only one ship at a time has it. The others have no
//! inside until that ship is gone.
//!
//! This happens once a second together with everything else in open space
//! (`crate::universe_space`), and only in a universe whose space lives.

use std::collections::{BTreeMap, BTreeSet};

use sim_core::universe::{CellFrame, FrameMotion, MOST_FRAMES_ABOVE, frame_and_parents};
use sim_core::{CellId, CellKind, DetQuat, InternId, SimId};
use vehicle_api::records::{InsideArea, InsideRecord};

use crate::universe::Universe;
use crate::world::craft_docks::{Joined, ramps_down};
use crate::world::{Level, WorldConfig};

/// `frame` as that of a cell inside of a ship with the record `inside`. Its origin is at the
/// origin of its parent. How time passes in an area of the game stays as it is.
fn at_origin(frame: CellFrame, inside: &InsideRecord) -> CellFrame {
    CellFrame {
        kind: CellKind::Interior,
        motion: FrameMotion::Fixed,
        origin_mm: [0; 3],
        origin_um: [0; 3],
        rot: DetQuat::IDENTITY,
        gravity: inside.gravity_field(),
        forces: inside.feels_flight.then(Default::default),
        ..frame
    }
}

/// A ship that needs its room.
#[derive(Debug, Clone, Copy)]
struct Needs {
    /// The cell that the ship is in.
    home: CellId,
    /// The record of the ship.
    class: InternId,
    /// A player is in the room of the ship or in one of its seats.
    has_player: bool,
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

    /// The stored insides that the universe made, each with the record of its ship and the host's
    /// cell that it is like. A player can come near such a ship before its room is active again.
    pub fn stored_rooms(&self) -> BTreeMap<CellId, (InternId, CellId)> {
        let rooms = self.space.rooms.iter();
        rooms
            .filter(|(cell, _)| self.cell(**cell).is_none())
            .map(|(cell, class)| (*cell, (*class, self.space.like(*cell))))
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
        let joined = match needed.is_empty() {
            true => Vec::new(),
            false => self.joined_crafts(),
        };
        (self.space.awaited, self.space.areas) = Default::default();
        self.space.areas.extend(self.space.sought.iter().cloned());
        // Players who are aboard come first. The ships beside theirs get what is left.
        let mut needed: Vec<(SimId, Needs)> = needed.into_iter().collect();
        needed.sort_by_key(|(_, needs)| !needs.has_player);
        let crewed: BTreeSet<SimId> = (needed.iter())
            .filter_map(|(ship, needs)| needs.has_player.then_some(*ship))
            .collect();
        for (ship, needs) in needed {
            let Needs { home, class, .. } = needs;
            let Some(inside) = self.inside_of_ship(home, class) else {
                continue;
            };
            if let Some(area) = &inside.area {
                self.join_area((ship, home, class), (&inside, area), &joined);
                continue;
            }
            let known = have.get(&ship).copied();
            if known.is_some_and(|room| self.cell(room).is_some() || !self.is_room(room)) {
                continue;
            }
            // A ship on the ground keeps its room, but it does not get one there.
            let flies = (self.frames().get(&home)).is_some_and(|frame| self.is_open(frame));
            if !flies && known.is_none() {
                continue;
            }
            let has_place = self.has_place_for_a_room()
                || needs.has_player && self.takes_a_room(&crewed) && self.has_place_for_a_room();
            if !has_place {
                continue;
            }
            let like = self.space.like(home);
            let level = (self.open_level(home)).and_then(|level| level.inside_of(class));
            let Some(level) = level else { continue };
            let Some(room) = known.or_else(|| self.space.new_number()) else {
                break;
            };
            let frame = CellFrame {
                parent: Some(home),
                motion: FrameMotion::Anchored {
                    cell: home,
                    entity: ship,
                },
                ..at_origin(CellFrame::root(room).of_kind(CellKind::Interior), &inside)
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

    /// The inside of a ship with the record `class` in `home`.
    pub(crate) fn inside_of_ship(&self, home: CellId, class: InternId) -> Option<InsideRecord> {
        let vehicle = self.cell(home)?.sim().level().vehicles().vehicle(class)?;
        vehicle.record.inside.clone()
    }

    /// Lets the cell of `area` follow `ship`, which is in the cell `home` and has the record
    /// `class`. When the area does not run yet, the ship waits for it. `joined` are the crafts
    /// that are at a port.
    fn join_area(
        &mut self,
        (ship, home, class): (SimId, CellId, InternId),
        (record, area): (&InsideRecord, &InsideArea),
        joined: &[(CellId, Joined)],
    ) {
        let small = |module: &str| module.to_ascii_lowercase();
        let module = small(&area.module);
        let Some(inside) = self.area_of(&module) else {
            if self.moves_players() && !self.space.missing.contains(&module) {
                self.space.awaited.insert(ship, module.clone());
                self.space.areas.insert(module);
            }
            return;
        };
        if !self.lead_area((ship, home), inside, record) {
            return;
        }
        self.space.areas.insert(module);
        // The other areas of the ship are beside it only while somebody needs them.
        for module in &area.more {
            let deck = self
                .area_of(module)
                .and_then(|deck| self.frames().get(&deck));
            let joins = |deck: &CellFrame| deck.parent != Some(inside) && deck.id != home;
            if let Some(deck) = deck.copied().filter(joins) {
                let deck = CellFrame {
                    parent: Some(inside),
                    ..at_origin(deck, record)
                };
                if self.frames_above(&deck) <= MOST_FRAMES_ABOVE {
                    self.set_frame(deck);
                }
            }
        }
        for (_, pair) in joined {
            let ends = [(pair.craft, pair.port), (pair.parent, pair.parent_port)];
            for (_, port) in ends.iter().filter(|(craft, _)| *craft == ship) {
                let deck = (self.cell(home))
                    .and_then(|cell| cell.sim().level().vehicles().vehicle(class))
                    .and_then(|def| def.door_inside(&def.hardpoints[usize::from(port.number)].name))
                    .and_then(|door| door.module.as_deref())
                    .map(small);
                let missing = &self.space.missing;
                let deck = deck.filter(|deck| !missing.contains(deck));
                self.space.areas.extend(deck);
            }
        }
    }

    /// Lets the running area `inside` follow `ship`, whose inside has the record `record`. The
    /// answer is false when another ship has the area, when the ship is in it, or when the ship
    /// is in the inside of too many others.
    fn lead_area(
        &mut self,
        (ship, home): (SimId, CellId),
        inside: CellId,
        record: &InsideRecord,
    ) -> bool {
        let Some(frame) = self.frames().get(&inside).copied() else {
            return false;
        };
        if frame_and_parents(self.frames(), home).any(|above| above.id == inside) {
            return false;
        }
        let owner = match frame.motion {
            FrameMotion::Anchored { entity, .. } => Some(entity),
            FrameMotion::Fixed => None,
        };
        if owner != Some(ship) {
            if owner.is_some_and(|owner| self.entity_cell(owner).is_some()) {
                return false;
            }
            let there = CellFrame {
                parent: Some(home),
                motion: FrameMotion::Anchored {
                    cell: home,
                    entity: ship,
                },
                ..at_origin(frame, record)
            };
            if self.frames_above(&there) > MOST_FRAMES_ABOVE {
                return false;
            }
            self.set_frame(there);
        }
        true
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

    /// Stores a room that nobody is in and whose ship is none of `crewed`, so that a ship with a
    /// player can have a room. The answer is whether there was one.
    fn takes_a_room(&mut self, crewed: &BTreeSet<SimId>) -> bool {
        let ships: BTreeMap<CellId, SimId> = (self.insides().into_iter())
            .map(|(ship, room)| (room, ship))
            .collect();
        let is_spare = |room: &CellId| ships.get(room).is_none_or(|ship| !crewed.contains(ship));
        let spare = self.idle_rooms().into_iter().find(is_spare);
        spare.is_some_and(|room| self.demote_cell(room).is_ok())
    }

    /// Whether one more room can be active. The other cells need places too, so the rooms
    /// have only a share of them, and one place stays free.
    fn has_place_for_a_room(&self) -> bool {
        let most = u64::from(self.mode().max_active_cells());
        let share = self.rules().space.insides.most_share;
        let [rooms, active] = [self.rooms().len(), self.active_cell_ids().len()];
        (rooms as u64 + 1) * 1_000 <= most * share && active as u64 + 1 < most
    }

    /// Whether people can come back into `room` over the ramp of its ship. The ship stands with its
    /// ramp down, or it is stored together with the cell that it stands in.
    fn is_behind_a_ramp(&mut self, room: CellId) -> bool {
        let Some(frame) = self.frames().get(&room) else {
            return false;
        };
        let FrameMotion::Anchored { cell, entity } = frame.motion else {
            return false;
        };
        let is_known = self.frames().contains_key(&cell);
        match self.cell_mut(cell) {
            Some(home) => (ramps_down(home.peek()).iter()).any(|(ship, _)| *ship == entity),
            None => is_known,
        }
    }

    /// The ships with a room in their record that a player is aboard of, and those that such
    /// a ship is docked to or that are docked to it. The ships at a port that leads into an area
    /// with a player are among them too, and so are those with a ramp down before a player.
    fn ships_with_players(&mut self) -> BTreeMap<SimId, Needs> {
        let homes = self.seat_cells();
        let mut crewed: BTreeSet<SimId> = BTreeSet::new();
        for (deck, ship) in self.decks() {
            if homes.values().any(|home| *home == deck) {
                crewed.insert(ship);
            }
        }
        let cells: BTreeSet<CellId> = homes.values().copied().collect();
        let near_m = self.rules().space.insides.ramp_near_m;
        let mut have = self.insides();
        have.retain(|_, room| self.is_room(*room));
        for home in cells {
            let Some(cell) = self.cell_mut(home) else {
                continue;
            };
            crewed.extend(crate::world::craft_seats::with_players(cell.peek()));
            // People can walk into an area over the ramp of its ship, and into the room of a ship
            // that has one.
            let near = crate::world::craft_seats::near_players(cell.peek(), near_m);
            for (ship, _) in ramps_down(cell.peek()) {
                let class = cell.craft_body(ship).map(|body| body.class);
                let vehicles = cell.sim().level().vehicles();
                let vehicle = class.and_then(|class| vehicles.vehicle(class));
                let has_area = vehicle.is_some_and(|vehicle| vehicle.inside_area().is_some());
                if has_area || have.contains_key(&ship) && near.contains(&ship) {
                    crewed.insert(ship);
                }
            }
        }
        let with_players = crewed.clone();
        crewed.extend(self.story_ships_with(&homes));
        // Nobody goes aboard of a ship that an AI pilot flies.
        let docked: Vec<SimId> = (self.ships_before_players().into_iter())
            .map(|(ship, _)| ship)
            .filter(|ship| self.craft(*ship).is_some_and(|craft| craft.pilot.is_none()))
            .collect();
        if crewed.is_empty() && docked.is_empty() {
            return BTreeMap::new();
        }
        for (_, pair) in self.joined_crafts() {
            for (one, other) in [(pair.craft, pair.parent), (pair.parent, pair.craft)] {
                if crewed.contains(&one) {
                    crewed.insert(other);
                }
            }
        }
        // The rooms of the station are not on the way from the area to the ship.
        crewed.extend(docked);
        let needs = |ship: SimId| {
            let home = self.entity_cell(ship)?;
            let cell = self.cell_mut(home)?;
            let class = cell.craft_body(ship)?.class;
            let vehicle = cell.sim().level().vehicles().vehicle(class)?;
            vehicle.record.inside.as_ref()?;
            let has_player = with_players.contains(&ship);
            let needs = Needs {
                home,
                class,
                has_player,
            };
            Some((ship, needs))
        };
        crewed.into_iter().filter_map(needs).collect()
    }

    /// Ends the rooms of ships that are not in `needed`. One that has something in it, or that
    /// people can come back into over a ramp, is stored after a while.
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
            if self.loose(room).is_empty() && !self.is_behind_a_ramp(room) {
                if !self.has_client(room) {
                    self.end_cell(room);
                }
            } else if now.saturating_sub(since) >= after && self.demote_cell(room).is_ok() {
                self.space.unused.remove(&room);
            }
        }
    }
}
