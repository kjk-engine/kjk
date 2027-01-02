//! How a ship or a character goes from one universe of a server to another
//! ([`crate::handoff`]).
//!
//! Everything that goes is moved into a cell of its own first. This cell and the inside of
//! the ship are packed like stored cells, and with them what the campaign keeps of those
//! who go. In the other universe the cells come back under new numbers, and the ship flies
//! out of its cell into the one where it arrives. The inside of a ship can also be one or more
//! areas of the game (`crate::universe_insides`). An area keeps the number that the host has for
//! it, because the players' games load it by this number. Every ship, person and thing keeps its
//! number, because no two universes of a server give out the same one ([`IdShare`]).
//!
//! A ship that is on its way to another star system, or between space and an area, is in a
//! cell that is nowhere. It keeps such a cell in the other universe and goes on with its
//! journey there. So the players see nothing of the change but the jump.
//!
//! All of this happens between two ticks. A host that records the game records it too
//! (`RecordedCellLifecycle`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy_ecs::prelude::{Has, With, Without};
use bevy_ecs::query::Allow;
use bevy_ecs::world::World;
use collision::{UNIT, trig};
use script_ncs::vm::ObjectId;
use sim_core::universe::{CellFrame, FrameMotion, frame_and_parents};
use sim_core::{
    CellId, CellIds, CellKind, CraftPos, DetQuat, IdShare, LocalOwnerKey, SimId, UniverseMode,
};
use sim_world::craft::Attached;
use sim_world::travel::Travel;
use sim_world::{Absent, Avatar, Away, Benched, Clock, Fighting, Id, Object, Player};

use crate::cell_world::{CellSources, CellState, CellWorld};
use crate::fog;
use crate::handoff::{
    Areas, Arrival, Belongings, Handoff, HandoffId, HandoffMarks, HandoffRefused as Refused,
    add_explored,
};
use crate::input::Seat;
use crate::kept::KeepsQueries as _;
use crate::math;
use crate::party::bit;
use crate::script::actions::Action;
use crate::snapshot::Kind;
use crate::universe::{Universe, seam_engagement};
use crate::universe_riders::is_measured_from;
use crate::universe_space::FIRST_OWN_CELL;
use crate::universe_stash::StashedCellEntry;
use crate::world::craft_seats;
use crate::world::mod_factions;
use crate::world::scripts::Scripts;
use crate::world::{Level, WorldConfig, is_inside};

/// The cell that a new universe has before its first one.
const BEFORE: CellId = CellId(u32::MAX);

/// How a universe of a server begins ([`Universe::of_server`]).
pub struct Beginning {
    /// Which universe of the server it is.
    pub share: IdShare,
    /// The tick and the time in milliseconds that the server has come to.
    pub clock: (u64, u64),
    pub max_active_cells: u16,
    /// How many players can be in it. None of them has a character yet.
    pub seats: u8,
    /// The frame of its first cell.
    pub root: CellFrame,
    pub level: Level,
    pub config: WorldConfig,
    pub rules: Arc<rules::RuleBook>,
}

impl Universe {
    /// Which universe of its server this one is, and out of how many.
    pub fn share(&self) -> IdShare {
        self.id_allocator().share()
    }

    /// Makes this universe one of several of a server. A game that begins with characters
    /// can be the first one. It is refused when a number was given out that belongs to
    /// another universe.
    pub fn join_server(&mut self, share: IdShare) -> Result<(), Refused> {
        let joins = share.checked().is_some() && self.mode().is_multi_cell();
        match joins && self.keep_to_share(share) {
            true => Ok(()),
            false => Err(Refused::OtherUniverse),
        }
    }

    /// A new universe of a server without any players. They come from the other ones.
    pub fn of_server(begins: Beginning) -> Result<Self, String> {
        let config = WorldConfig {
            seats: 0,
            wanderers: 0,
            ..begins.config
        };
        let share = begins.share.checked().ok_or("there is no such universe")?;
        (begins.level.check_areas(begins.max_active_cells)).map_err(|why| why.to_string())?;
        // Nothing in the first cell can have a number of another universe, so the cell comes
        // to one that is there already.
        let nothing = begins.level.as_open_space();
        let nothing = CellWorld::new_with_rules(BEFORE, config, nothing, begins.rules)
            .map_err(|why| why.to_string())?;
        let mut new = Self::from_single_cell(nothing, config.seed);
        let mode = UniverseMode::multi_cell(begins.max_active_cells);
        (mode.and_then(|mode| new.set_mode(mode))).map_err(|why| why.to_string())?;
        new.begin_share(share);
        new.change_campaign(|campaign| {
            (campaign.clock.tick, campaign.clock.time_ms) = begins.clock;
            campaign.seats_held = begins.seats.min(crate::MAX_SEATS);
        });
        new.bring_up(begins.root.id, begins.root, begins.level, config)?;
        new.drop_cell(BEFORE);
        Ok(new)
    }

    /// Puts the clock on to that of the server, when this universe was behind because its
    /// process had stopped. What would have ended meanwhile ends at the next tick.
    pub fn catch_up(&mut self, tick: u64, time_ms: u64) {
        let clock = self.campaign().clock;
        if (clock.tick, clock.time_ms) < (tick, time_ms) {
            self.change_campaign(|campaign| {
                campaign.clock.tick = clock.tick.max(tick);
                campaign.clock.time_ms = clock.time_ms.max(time_ms);
            });
        }
    }

    /// What this universe remembers of its handoffs.
    pub fn handoffs(&self) -> &HandoffMarks {
        &self.space.handoffs
    }

    /// Whether this universe took the handoff in, turned it down or took it back.
    pub fn is_done(&self, id: HandoffId) -> bool {
        self.space.handoffs.is_done(id)
    }

    /// Whether this universe knows that it wrote the handoff `id`.
    pub fn wrote(&self, id: HandoffId) -> bool {
        self.space.handoffs.wrote(id)
    }

    /// Takes the ship or the character `lead` out of this universe, with everybody and
    /// everything aboard, for the universe `to` of the server. The caller keeps what it gets
    /// until the other universe has it, because this one does not have it any longer.
    ///
    /// The ships of a squad that make a jump with `lead` go along.
    pub fn hand_off(&mut self, lead: SimId, to: u16) -> Result<Handoff, Refused> {
        let share = self.share();
        if to >= share.of || to == share.nth {
            return Err(Refused::OtherUniverse);
        }
        let from = self.entity_cell(lead).ok_or(Refused::Gone(lead))?;
        let group = match self.space.journeys.lead(from) {
            Some(first) if first == lead => self.loose(from),
            Some(_) => return Err(Refused::Travels),
            None => vec![lead],
        };
        let travels = self.space.journeys.is_on_way(from);
        let mut all = Vec::new();
        for id in &group {
            all.extend(self.with_riders(*id, from));
        }
        let insides = self.insides_with_decks(&all);
        self.check_free((lead, travels), (from, &all), &insides)?;
        let (at, rot) = self.pose_of(lead, from).ok_or(Refused::Gone(lead))?;

        let players = self.own_characters();
        let carrier = self.carrier_beside(from).ok_or(Refused::NoRoom)?;
        let went = self.send(&group, from, carrier);
        let went: BTreeSet<SimId> = went.iter().map(|entry| entry.sim_id).collect();
        if !group.iter().all(|id| went.contains(id)) {
            let back: Vec<SimId> = group.into_iter().filter(|id| went.contains(id)).collect();
            self.send(&back, carrier, from);
            self.end_carrier(carrier);
            return Err(Refused::Bound);
        }
        self.merge_cells();
        let cells: Vec<CellId> = std::iter::once(carrier).chain(insides).collect();
        let packed = match self.pack(&cells) {
            Ok(packed) => packed,
            Err(why) => {
                self.send(&group, carrier, from);
                self.end_carrier(carrier);
                return Err(why);
            }
        };
        for cell in cells.iter().rev() {
            let ids = self.drop_cell(*cell);
            self.return_ids(&ids);
            if self.is_room(*cell) {
                self.space.end(*cell);
            }
        }
        let Packed {
            cells: entries,
            everybody,
            seats,
            floor,
        } = packed;
        let modules = self.areas_aboard(&entries);
        // The host is not asked any more for what has left.
        self.space.areas.retain(|own| !modules.contains(own));
        let areas = Areas { modules, floor };
        let mut kept = Belongings::default();
        self.change_campaign(|campaign| {
            kept = Belongings::take(campaign, &everybody, &seats, &players);
            kept.take_areas(campaign, &areas);
        });
        self.space.journeys.forget(&all);
        let clock = self.campaign().clock;
        Ok(Handoff {
            id: self.space.handoffs.number(to),
            tick: clock.tick,
            time_ms: clock.time_ms,
            lead,
            travels,
            left: Arrival {
                // Nobody else gets the number of the carrier, so a journey can go on in a
                // cell with this number when the ship comes back.
                cell: if travels { carrier } else { from },
                at,
                rot,
                seats: seats.iter().map(|seat| (*seat, *seat)).collect(),
                insides: cells[1..].to_vec(),
            },
            everybody: everybody.into_iter().collect(),
            cells: entries,
            kept,
            numbered: self.numbers_left(),
        })
    }

    /// Where the ship of `handoff` can come into this universe. The players keep the numbers
    /// of their seats when those are free here, and get others otherwise. The insides get new
    /// numbers, and so does the cell of a ship that is on its way. An inside that is an area of
    /// the game keeps its number, and a host that has another number for this area changes it. Any
    /// other ship or character would come to the cell and the place where it was, and the host changes these.
    pub fn arrival_of(&self, handoff: &Handoff) -> Result<Arrival, Refused> {
        let mut seats = BTreeMap::new();
        let mut taken = BTreeSet::new();
        for old in handoff.seats() {
            let all = std::iter::once(old).chain((0..self.campaign().seats_held).map(Seat));
            let is_free = |seat: &Seat| {
                seat.0 < self.campaign().seats_held
                    && self.seat_cell(*seat).is_none()
                    && !taken.contains(seat)
            };
            let new = all.into_iter().find(is_free).ok_or(Refused::Seat(old))?;
            taken.insert(new);
            seats.insert(old, new);
        }
        self.arrival_with(handoff, seats)
    }

    /// The same when the players get the seats `seats`, by those that they had. A seat can have
    /// the character of a player who is gone ([`Self::take_in`]).
    pub fn arrival_with(
        &self,
        handoff: &Handoff,
        seats: BTreeMap<Seat, Seat>,
    ) -> Result<Arrival, Refused> {
        let mut numbers = (self.space.next_number()..).map(CellId);
        let mut next = || numbers.next().ok_or(Refused::NoRoom);
        let areas = self.areas_aboard(&handoff.cells);
        Ok(Arrival {
            cell: match handoff.travels {
                true => next()?,
                false => handoff.left.cell,
            },
            at: handoff.left.at,
            rot: handoff.left.rot,
            seats,
            insides: (handoff.left.insides.iter().zip(handoff.insides()))
                .map(|(old, module)| match areas.contains(&small(module)) {
                    true => Ok(*old),
                    false => next(),
                })
                .collect::<Result<_, _>>()?,
        })
    }

    /// The cell whose level a ship on its way gets with nothing in it.
    fn like_for_travel(&self) -> Option<CellId> {
        let stands = |cell: &CellId| {
            let frame = self.frames().get(cell);
            frame.is_some_and(|frame| frame.motion == FrameMotion::Fixed)
        };
        let open = self.open_cells().first().copied();
        open.or_else(|| self.active_cell_ids().into_iter().find(stands))
    }

    /// Brings in what another universe handed off, or takes back what this one handed off
    /// and the other one turned down. `level_for` makes the levels of the insides, by the
    /// numbers that they get here. It is not asked for those that the universe makes by itself.
    /// The answer is false when the handoff was done before, and then nothing happens. Nothing
    /// happens either when it is refused.
    ///
    /// A ship on its way can get a seat that has a character. The caller names such a seat only
    /// when its player is gone. This character is stored in a cell of its own, with everything
    /// that it has.
    pub fn take_in(
        &mut self,
        handoff: &Handoff,
        arrival: &Arrival,
        mut level_for: impl FnMut(CellId) -> Level,
    ) -> Result<bool, Refused> {
        let (id, own) = (handoff.id, self.share().nth);
        if id.to != own && id.from != own {
            return Err(Refused::OtherUniverse);
        }
        if self.is_done(id) {
            return Ok(false);
        }
        let areas = self.areas_aboard(&handoff.cells);
        if let Some(taken) = areas.iter().find(|area| self.has_area(area)) {
            return Err(Refused::AreaTaken(taken.clone()));
        }
        self.check_arrival(handoff, arrival)?;
        let damaged = |why: String| Refused::Damaged(why);
        // A ship that is on its way stays in the cell that brings it.
        let (carrier, like) = match handoff.travels {
            true => (arrival.cell, self.like_for_travel().ok_or(Refused::NoRoom)?),
            false => (
                self.space.new_number().ok_or(Refused::NoRoom)?,
                arrival.cell,
            ),
        };
        let numbers: Vec<CellId> = std::iter::once(carrier)
            .chain(arrival.insides.iter().copied())
            .collect();
        let nothing = (self.open_level(like)).ok_or(Refused::NotActive(like))?;
        let held = self.campaign().seats_held;
        let (mut worlds, mut rooms, mut maps) = (Vec::new(), Vec::new(), Vec::new());
        for (entry, new) in handoff.cells.iter().zip(&numbers) {
            let mut state = entry.decompress().map_err(|why| damaged(why.to_string()))?;
            rename(&mut state, (entry.cell_id, *new), &arrival.seats);
            state.snapshot.seats_held = held;
            if areas.contains(&small(&entry.module_name)) {
                let map = fog::of(&state.snapshot.explored, &entry.module_name);
                maps.extend(map.cloned());
            }
            let sources = CellSources {
                ids: CellIds::EMPTY,
                ..entry.sources
            };
            let level = if *new == carrier {
                nothing.clone()
            } else if is_inside(&entry.module_name) {
                let ship = nothing.ship_with_room(&entry.module_name);
                let room = ship.and_then(|ship| Some((ship, nothing.inside_of(ship)?)));
                let (ship, level) = room.ok_or_else(|| {
                    damaged("no ship here has a room like the one inside of this ship".to_string())
                })?;
                rooms.push((*new, ship));
                level
            } else {
                level_for(*new)
            };
            let scripts = self.campaign().scripts.clone();
            let cell = CellWorld::restore(*new, state, &sources, scripts, level, self.rules());
            worlds.push(cell.map_err(|why| damaged(why.to_string()))?);
        }
        let mut worlds = worlds.into_iter();
        let own = CellFrame::root(carrier).of_kind(CellKind::Space);
        let frame = match (handoff.travels, handoff.cells.first()) {
            // Only the way that the ship looks means something.
            (true, Some(old)) => CellFrame {
                origin_mm: old.frame.origin_mm,
                rot: old.frame.rot,
                ..own
            },
            _ => {
                let way = (pose(handoff.left.at, handoff.left.rot).inverse())
                    .then(pose(arrival.at, arrival.rot))
                    .ok_or(Refused::NoRoom)?;
                own.child_of(arrival.cell, way).ok_or(Refused::NoRoom)?
            }
        };
        let first = worlds.next().ok_or(Refused::NoRoom)?;
        self.make_way(arrival.seats.values().copied(), &numbers)?;
        self.insert_restored_cell(carrier, frame, first);
        let loose = self.loose(carrier);
        if !handoff.travels
            && !(loose.iter()).all(|id| self.can_go_with_riders(*id, carrier, arrival.cell))
        {
            self.end_carrier(carrier);
            return Err(Refused::NoRoom);
        }

        let here = self.own_characters();
        self.change_campaign(|campaign| {
            handoff.kept.put(campaign, &arrival.seats, &here);
            add_explored(&mut campaign.explored, &maps);
        });
        let insides = arrival.insides.iter().zip(&handoff.cells[1..]);
        let renamed: BTreeMap<CellId, CellId> = (insides.clone())
            .map(|(new, entry)| (entry.cell_id, *new))
            .collect();
        for (world, (new, entry)) in worlds.zip(insides) {
            let (parent, motion) = match entry.frame.motion {
                FrameMotion::Anchored { entity, .. } => {
                    let cell = carrier;
                    (cell, FrameMotion::Anchored { cell, entity })
                }
                // Another area of the ship is beside the first one (`Self::insides_with_decks`).
                FrameMotion::Fixed => {
                    let above = entry.frame.parent.and_then(|old| renamed.get(&old));
                    (above.copied().unwrap_or(carrier), FrameMotion::Fixed)
                }
            };
            let frame = CellFrame {
                id: *new,
                parent: Some(parent),
                motion,
                ..entry.frame
            };
            self.insert_restored_cell(*new, frame, world);
        }
        for area in areas {
            self.space.missing.remove(&area);
            // The host keeps the area from now on.
            self.space.areas.insert(area);
        }
        for new in &numbers {
            self.space.note_number(*new);
        }
        for (room, ship) in rooms {
            self.space.note_like(room, like);
            self.space.rooms.insert(room, ship);
        }
        if handoff.travels {
            let seats = arrival.seats.values().copied().collect();
            self.goes_on((carrier, handoff.lead), like, seats);
        } else {
            self.send(&loose, carrier, arrival.cell);
            self.end_carrier(carrier);
            self.stand_still(handoff.lead, arrival);
        }
        self.make_places(0);
        self.refill_leases();
        self.space.handoffs.finish(id);
        Ok(true)
    }

    /// The own character of each seat that has one, also when its player is gone.
    pub fn characters(&self) -> BTreeMap<Seat, SimId> {
        let own = self.own_characters().into_iter();
        own.map(|(seat, who)| (Seat(seat), SimId(who))).collect()
    }

    /// The own characters of all players in this universe by their seats.
    fn own_characters(&self) -> BTreeMap<u8, u32> {
        let cells = self.active_cell_ids().into_iter();
        let cells = cells.filter_map(|cell| self.cell(cell));
        let worlds: Vec<&World> = cells.map(|cell| &cell.sim().world).collect();
        mod_factions::own_characters(&worlds)
    }

    /// Changes what the campaign keeps, for a check.
    #[cfg(feature = "probes")]
    pub fn change_kept(&mut self, change: impl FnOnce(&mut crate::CampaignState)) {
        self.change_campaign(change);
    }

    /// This universe does not take the handoff `id`, now or later. The other one can take
    /// back what it handed off.
    pub fn turn_down(&mut self, id: HandoffId) {
        self.space.handoffs.finish(id);
    }

    /// Takes out what `handoff` has, because this universe was loaded from a save that is
    /// older than the handoff. Without this, everybody of them would be in two universes.
    /// The answer is the players who were aboard at the time of the save and who did not go
    /// with the handoff. They are where the ship was, and the host has to find a place for
    /// them. `level_for` makes the levels of stored cells.
    pub fn forget_handed_off(
        &mut self,
        handoff: &Handoff,
        mut level_for: impl FnMut(CellId) -> Level,
    ) -> Result<Vec<SimId>, String> {
        let id = handoff.id;
        if id.from != self.share().nth || self.wrote(id) {
            return Ok(Vec::new());
        }
        self.wake_all_with(&handoff.everybody, &mut level_for)?;
        let players = self.own_characters().into_values();
        let others = players.filter(|own| !handoff.everybody.contains(&SimId(*own)));
        let others: Vec<u32> = others.collect();
        let mut stranded = Vec::new();
        let mut insides = self.insides_with_decks(&handoff.everybody);
        // An area of the ship did not have to follow it yet at the time of the save.
        let modules = self.areas_aboard(&handoff.cells);
        let areas: Vec<CellId> = (self.cells_of(&modules))
            .filter(|area| !insides.contains(area))
            .collect();
        insides.extend(areas);
        let mut floor = BTreeSet::new();
        let mut lost = BTreeSet::new();
        for inside in &insides {
            let ship = self.cell_outside(*inside, &insides);
            for seat in self.seats_in(*inside) {
                let Some(id) = self.body_of(seat, *inside) else {
                    continue;
                };
                let stays = !handoff.everybody.contains(&id);
                if let Some(ship) = ship.filter(|_| stays) {
                    self.rehome_entity(id, *inside, ship);
                    stranded.push(id);
                }
            }
            // Whoever is still in an area was gone when the ship left.
            let state = match self.is_one_of(*inside, &modules) {
                true => self.state_of(*inside),
                false => None,
            };
            if let Some(state) = state {
                floor.extend(state.scripts.floor.keys().copied());
                lost.extend(state.snapshot.entities.iter().map(|one| one.id));
            }
        }
        for cell in self.active_cell_ids() {
            if insides.contains(&cell) {
                continue;
            }
            for id in &handoff.everybody {
                self.remove(*id, cell);
            }
        }
        for inside in insides {
            let ids = self.drop_cell(inside);
            self.return_ids(&ids);
            if self.is_room(inside) {
                self.space.end(inside);
            }
        }
        self.space.journeys.forget(&handoff.everybody);
        self.space.areas.retain(|own| !modules.contains(own));
        let areas = Areas { modules, floor };
        let mut everybody: BTreeSet<SimId> = handoff.everybody.iter().copied().collect();
        everybody.extend(lost);
        let seats: BTreeSet<Seat> = handoff.seats().collect();
        self.change_campaign(|campaign| {
            // The handoff says what of a group went along. It is taken while the groups are known.
            handoff.kept.take_things(campaign, &others);
            Belongings::take(campaign, &everybody, &seats, &BTreeMap::new())
                .take_areas(campaign, &areas);
        });
        self.skip_numbers(&handoff.numbered)?;
        self.space.handoffs.write(id);
        Ok(stranded)
    }

    /// Activates every stored cell that has one of `everybody` in it.
    fn wake_all_with(
        &mut self,
        everybody: &[SimId],
        level_for: &mut dyn FnMut(CellId) -> Level,
    ) -> Result<(), String> {
        let stored: Vec<CellId> = (self.stashed_cells().iter()).map(|(id, _)| *id).collect();
        for cell in stored {
            let Some(entry) = self.stored(cell) else {
                continue;
            };
            let state = entry.decompress().map_err(|why| why.to_string())?;
            let mut all = state.snapshot.entities.iter();
            if all.any(|entity| everybody.contains(&entity.id)) {
                let frame = entry.frame;
                let level = level_for(self.space.like(cell));
                let level = self.room_level(cell, &level).unwrap_or(level);
                self.bring_up(cell, frame, level, WorldConfig::one_seat())?;
            }
        }
        Ok(())
    }

    /// Takes `id` out of the cell `cell` for good, if it is there.
    fn remove(&mut self, id: SimId, cell: CellId) {
        if self.entity_cell(id) != Some(cell) {
            return;
        }
        if let Some(cell) = self.cell_mut(cell) {
            craft_seats::let_out(&mut cell.sim_mut().world, id);
        }
        if let Some(carrier) = self.carrier_beside(cell) {
            self.rehome_one(id, cell, carrier);
            self.end_carrier(carrier);
        }
    }

    fn seats_in(&mut self, cell: CellId) -> Vec<Seat> {
        let homes = self.seat_cells().into_iter();
        homes
            .filter(|(_, home)| *home == cell)
            .map(|(seat, _)| seat)
            .collect()
    }

    fn body_of(&mut self, seat: Seat, cell: CellId) -> Option<SimId> {
        Some(craft_seats::person(self.cell_mut(cell)?.peek(), seat)?.id)
    }

    /// The insides of the ships among `crafts`. The other areas of a ship are among them, each
    /// behind the one that it is beside.
    fn insides_with_decks(&self, crafts: &[SimId]) -> Vec<CellId> {
        let insides = self.insides().into_iter();
        let mut found: Vec<CellId> = insides
            .filter(|(craft, _)| crafts.contains(craft))
            .map(|(_, inside)| inside)
            .collect();
        let mut next = 0;
        while let Some(above) = found.get(next).copied() {
            next += 1;
            let decks = self.frames().values().filter(|frame| {
                let is_deck =
                    frame.kind == CellKind::Interior && frame.motion == FrameMotion::Fixed;
                is_deck && frame.parent == Some(above) && !found.contains(&frame.id)
            });
            let decks: Vec<CellId> = decks.map(|frame| frame.id).collect();
            found.extend(decks);
        }
        found
    }

    /// Those of `cells` that are areas of the game, by their modules in small letters. The first
    /// one is the cell with the ships. The records of the ships say which areas are inside of
    /// them.
    fn areas_aboard(&self, cells: &[StashedCellEntry]) -> BTreeSet<String> {
        let mut areas = BTreeSet::new();
        let Some((ships, insides)) = cells.split_first() else {
            return areas;
        };
        let level = (self.active_cell_ids().first()).and_then(|cell| self.cell(*cell));
        let Some(level) = level.map(|cell| cell.sim().level()) else {
            return areas;
        };
        if insides.iter().all(|cell| is_inside(&cell.module_name)) {
            return areas;
        }
        let ships = ships.decompress().map(|state| state.snapshot.crafts);
        for (_, craft) in ships.unwrap_or_else(|_| Vec::new()) {
            let class = craft.body.map(|body| body.class);
            let ship = class.and_then(|class| level.vehicles().vehicle(class));
            if let Some(area) = ship.and_then(|ship| ship.inside_area()) {
                areas.extend(
                    std::iter::once(&area.module)
                        .chain(&area.more)
                        .map(|m| small(m)),
                );
            }
        }
        areas.retain(|area| {
            (insides.iter()).any(|cell| cell.module_name.eq_ignore_ascii_case(area))
        });
        areas
    }

    /// The active and the stored cells that have one of the `modules`.
    fn cells_of(&self, modules: &BTreeSet<String>) -> impl Iterator<Item = CellId> {
        let frames = self.frames().keys().copied();
        frames.filter(|cell| self.is_one_of(*cell, modules))
    }

    /// Whether the cell `cell` has one of the `modules`. A cell in open space can have the level of
    /// an area too, and it is none of them.
    fn is_one_of(&self, cell: CellId, modules: &BTreeSet<String>) -> bool {
        let frame = self.frames().get(&cell);
        !modules.is_empty()
            && frame.is_some_and(|frame| frame.kind != CellKind::Space)
            && (self.module_of(cell)).is_some_and(|module| modules.contains(&module))
    }

    /// What an active or a stored cell has.
    fn state_of(&mut self, cell: CellId) -> Option<CellState> {
        if let Some(cell) = self.cell_mut(cell) {
            return Some(cell.state());
        }
        self.stored(cell)?.decompress().ok()
    }

    /// The module of an active or a stored cell, in small letters.
    pub(crate) fn module_of(&self, cell: CellId) -> Option<String> {
        let active = self.cell(cell).map(|cell| small(cell.sim().level().name()));
        active.or_else(|| Some(small(&self.stored(cell)?.module_name)))
    }

    /// Whether the universe has the area `module`, also when it is stored.
    fn has_area(&self, module: &str) -> bool {
        let modules = BTreeSet::from([module.to_string()]);
        self.cells_of(&modules).next().is_some()
    }

    /// The active cell that is outside of `inside` and all the other `insides`. An area that is
    /// inside of no ship yet has the first cell of the universe outside.
    fn cell_outside(&self, inside: CellId, insides: &[CellId]) -> Option<CellId> {
        let is_outside = |cell: &CellId| !insides.contains(cell) && self.cell(*cell).is_some();
        let mut above = frame_and_parents(self.frames(), inside).map(|frame| frame.id);
        let above = above.find(&is_outside);
        above.or_else(|| self.active_cell_ids().into_iter().find(is_outside))
    }

    /// The ships whose insides are areas of the game and that go to another universe of the
    /// server. They charge their drive for it, or they are on their way there. So the host has some
    /// time to ask the other server whether it has these areas. When it does not, the host ends
    /// the journey ([`Self::interrupt_travel`]).
    pub fn areas_bound_elsewhere(&mut self) -> Vec<BoundAreas> {
        let mut bound = Vec::new();
        if self.space.elsewhere.is_empty() {
            return bound;
        }
        for (ship, inside) in self.insides() {
            if self.is_room(inside) {
                continue;
            }
            let Some(home) = self.entity_cell(ship) else {
                continue;
            };
            let lead = self.space.journeys.lead(home).unwrap_or(ship);
            let class = (self.cell_mut(home))
                .and_then(|cell| cell.craft_body(ship))
                .map(|body| body.class);
            let has_area = (class.and_then(|class| self.inside_of_ship(home, class)))
                .is_some_and(|inside| inside.area.is_some());
            let travel = self.craft(lead).and_then(|craft| craft.travel);
            let to = (travel.zip(self.sky(home)))
                .and_then(|(travel, sky)| self.heads_elsewhere(&travel, &sky));
            let Some(to) = to.filter(|_| has_area) else {
                continue;
            };
            let insides = self.insides_with_decks(&[ship]);
            bound.push(BoundAreas {
                lead,
                to,
                modules: insides
                    .iter()
                    .filter_map(|cell| self.module_of(*cell))
                    .collect(),
                crew: self.crew_of(home, ship),
            });
        }
        bound
    }

    /// Whether `lead` and all who go with it can go. They are in the cell `from`. `travels`
    /// says that `lead` is on its way.
    fn check_free(
        &mut self,
        (lead, travels): (SimId, bool),
        (from, all): (CellId, &[SimId]),
        insides: &[CellId],
    ) -> Result<(), Refused> {
        if self.is_attached(lead, from) || is_measured_from(self.frames(), from, all) {
            return Err(Refused::Bound);
        }
        let is_one = |cell: &CellId| insides.contains(cell);
        let mut ends = (self.portals().iter()).flat_map(|p| [p.spec.cell_a, p.spec.cell_b]);
        let mut others = self.frames().values().filter(|frame| !is_one(&frame.id));
        let depends = others.any(|frame| {
            let anchor = match frame.motion {
                FrameMotion::Anchored { cell, .. } => Some(cell),
                FrameMotion::Fixed => None,
            };
            frame.parent.as_ref().is_some_and(is_one) || anchor.as_ref().is_some_and(is_one)
        });
        if depends || ends.any(|cell| is_one(&cell)) {
            return Err(Refused::Doorway);
        }
        if let Some(cell) = self.cell_mut(from) {
            check_at_rest(cell.peek(), Some(all), travels.then_some(lead))?;
        }
        for inside in insides {
            if let Some(cell) = self.cell_mut(*inside) {
                check_at_rest(cell.peek(), None, None)?;
            }
        }
        // They wait for another area here, and they do not go along then.
        let (leaving, _) = self.seats_on_their_way();
        let homes = self.seat_cells();
        let is_aboard = |seat: &Seat| homes.get(seat).is_some_and(is_one);
        let mut asked = self.module_transitions().iter();
        if leaving.iter().any(is_aboard)
            || asked.any(|asked| asked.cell.as_ref().is_some_and(is_one))
        {
            return Err(Refused::Busy);
        }
        Ok(())
    }

    /// Whether everything is there that the handoff needs to arrive.
    fn check_arrival(&mut self, handoff: &Handoff, arrival: &Arrival) -> Result<(), Refused> {
        // Two handoffs of the same ship never have the same tick, so their ticks tell which
        // was the first. One that goes nowhere because it could not be stored is no handoff,
        // so it can come back at once.
        let (tick, left) = (self.campaign().clock.tick, handoff.tick);
        if tick < left || (tick == left && handoff.id.to == self.share().nth) {
            return Err(Refused::Early);
        }
        let insides = &arrival.insides;
        let mut new: Vec<CellId> = insides.clone();
        match handoff.travels {
            true => new.push(arrival.cell),
            false if self.cell(arrival.cell).is_none() => {
                return Err(Refused::NotActive(arrival.cell));
            }
            false => {}
        }
        let mut taken = BTreeSet::new();
        for seat in handoff.seats() {
            let new = *arrival.seats.get(&seat).ok_or(Refused::Seat(seat))?;
            let is_held = new.0 < self.campaign().seats_held;
            let is_free = self.seat_cell(new).is_none()
                || (handoff.travels && self.character_of(new).is_some());
            if !is_held || !is_free || !taken.insert(new) {
                return Err(Refused::Seat(new));
            }
        }
        let most = usize::from(self.mode().max_active_cells());
        // Rooms that nobody is in give up their places.
        let stay = self.active_cell_ids().len() - self.idle_rooms().len();
        let fits = stay + new.len() <= most;
        let is_right = insides.len() + 1 == handoff.cells.len()
            && (!handoff.travels || arrival.cell.0 >= FIRST_OWN_CELL);
        let count = new.len();
        new.sort_unstable();
        new.dedup();
        let is_new = |cell: &CellId| !self.frames().contains_key(cell);
        match fits && is_right && new.len() == count && new.iter().all(is_new) {
            true => Ok(()),
            false => Err(Refused::NoRoom),
        }
    }

    /// The own character of `seat` and its cell. There is none while the seat plays somebody
    /// else.
    fn character_of(&mut self, seat: Seat) -> Option<(SimId, CellId)> {
        let home = self.seat_cell(seat)?;
        let world = self.cell_mut(home)?.peek();
        let mut all = world.kept_filtered::<
            (&Id, Option<&Avatar>, Option<&Absent>),
            (With<Player>, Without<Object>, Allow<Away>),
        >();
        let own = all.iter(world).find(|(_, avatar, absent)| {
            let own = avatar.map(|avatar| avatar.0);
            own.or(absent.map(|absent| absent.seat)) == Some(seat)
        });
        Some((own?.0.0, home))
    }

    /// Stores the characters of those of the `seats` that have one, each in a cell of its own.
    /// Their players are gone, and somebody else can have the seats then. What a character has
    /// stays in the campaign, as for everybody in a stored cell. `numbers` are the cells of the
    /// ship that comes. They have their numbers already.
    ///
    /// Either all of these characters are stored or none of them. The cells for them are made
    /// before anybody moves, because that is what can fail.
    ///
    /// As many characters are kept as the universe has seats. When there are more, the ones that
    /// were stored first are gone for good. Otherwise players who come and leave could fill the
    /// universe with them. The things of a character's group or of the party stay, also when nobody
    /// is in that group any more. The next player who joins the group gets them.
    fn make_way(
        &mut self,
        seats: impl Iterator<Item = Seat>,
        numbers: &[CellId],
    ) -> Result<(), Refused> {
        let seats: Vec<Seat> = seats
            .filter(|seat| self.seat_cell(*seat).is_some())
            .collect();
        if seats.is_empty() {
            return Ok(());
        }
        let next = self.space.next_number();
        for new in numbers {
            self.space.note_number(*new);
        }
        let mut carriers = Vec::new();
        let made = seats.iter().try_for_each(|seat| {
            let (_, home) = self.character_of(*seat).ok_or(Refused::Seat(*seat))?;
            carriers.push(self.carrier_beside(home).ok_or(Refused::NoRoom)?);
            Ok(())
        });
        let mut moved = Vec::new();
        let entries: Result<Vec<_>, Refused> = made.and_then(|()| {
            let each = seats.iter().zip(&carriers);
            each.map(|(seat, carrier)| self.carry_out(*seat, *carrier, &mut moved))
                .collect()
        });
        if entries.is_err() {
            for (id, home, carrier) in moved {
                self.rehome_one(id, carrier, home);
            }
        }
        for carrier in carriers {
            self.end_carrier(carrier);
        }
        let entries = entries.inspect_err(|_| self.space.begin_again_at(next))?;
        for entry in entries {
            self.keep_stored(entry);
        }
        self.change_campaign(|campaign| {
            Arc::make_mut(&mut campaign.personas).retain(|own| !seats.contains(&own.seat));
        });
        let most = usize::from(self.campaign().seats_held);
        let stored = self.stored_characters();
        let over = stored.len().saturating_sub(most);
        for (cell, everybody) in &stored[..over] {
            self.drop_cell(*cell);
            self.change_campaign(|campaign| {
                Belongings::take(campaign, everybody, &BTreeSet::new(), &BTreeMap::new());
            });
        }
        Ok(())
    }

    /// Brings the character of `seat` into the empty cell `carrier`. The answer is that cell as it
    /// is stored. Whoever moved is added to `moved`, with the old cell and the new one.
    fn carry_out(
        &mut self,
        seat: Seat,
        carrier: CellId,
        moved: &mut Vec<(SimId, CellId, CellId)>,
    ) -> Result<StashedCellEntry, Refused> {
        let (id, home) = self.character_of(seat).ok_or(Refused::Seat(seat))?;
        if let Some(cell) = self.cell_mut(home) {
            craft_seats::rise(&mut cell.sim_mut().world, id);
        }
        if !self.rehome_one(id, home, carrier) {
            return Err(Refused::Seat(seat));
        }
        moved.push((id, home, carrier));
        self.merge_cells();
        let entry = self.pack(&[carrier])?.cells.pop();
        Ok(StashedCellEntry {
            frame: nowhere(carrier),
            ..entry.ok_or(Refused::Seat(seat))?
        })
    }

    /// The cells of [`Self::make_way`] with those in them, the first one in front.
    fn stored_characters(&self) -> Vec<(CellId, BTreeSet<SimId>)> {
        let entries = self.stashed_cells().iter();
        let alone = entries.filter(|(cell, entry)| entry.frame == nowhere(**cell));
        let mut stored: Vec<(CellId, BTreeSet<SimId>)> = alone
            .filter_map(|(cell, entry)| {
                let all = entry.decompress().ok()?.snapshot.entities;
                let is_one = |kind: &Kind| matches!(kind, Kind::Avatar(_));
                let are_all = !all.is_empty() && all.iter().all(|one| is_one(&one.kind));
                are_all.then(|| (*cell, all.iter().map(|one| one.id).collect()))
            })
            .collect();
        stored.sort_unstable_by_key(|(cell, _)| *cell);
        stored
    }

    /// Where `lead` is in the cell `cell`, and how it is turned.
    fn pose_of(&mut self, lead: SimId, cell: CellId) -> Option<(CraftPos, DetQuat)> {
        let world = self.cell_mut(cell)?;
        if let Some(body) = (world.sim_mut().craft(lead)).and_then(|craft| craft.body) {
            return Some((body.body.pos, body.body.rot));
        }
        let entity = world.entity(lead)?;
        let yaw = entity.player.map_or(0.0, |player| player.view[1]);
        Some((
            CraftPos::from_metres(entity.position.map(f64::from))?,
            upright(yaw),
        ))
    }

    /// An empty cell that lies exactly where the cell `from` is.
    fn carrier_beside(&mut self, from: CellId) -> Option<CellId> {
        let frame = *self.frames().get(&from)?;
        let level = self.cell(from)?.sim().level().as_open_space();
        let id = self.space.new_number()?;
        let frame = CellFrame {
            id,
            kind: CellKind::Space,
            motion: FrameMotion::Fixed,
            rebase_count: 0,
            moved_steps: [0; 3],
            ..frame
        };
        (self.bring_up(id, frame, level, WorldConfig::one_seat())).ok()?;
        Some(id)
    }

    fn end_carrier(&mut self, carrier: CellId) {
        let ids = self.drop_cell(carrier);
        self.return_ids(&ids);
    }

    fn pack(&mut self, cells: &[CellId]) -> Result<Packed, Refused> {
        let mut packed = Packed::default();
        for cell in cells {
            let mut entry = match self.stored(*cell) {
                Some(entry) => entry.clone(),
                None => self.packed(*cell).map_err(Refused::Damaged)?,
            };
            let damaged = |why: String| Refused::Damaged(why);
            let state = entry.decompress().map_err(|why| damaged(why.to_string()))?;
            packed.floor.extend(state.scripts.floor.keys().copied());
            for entity in &state.snapshot.entities {
                packed.everybody.insert(entity.id);
                if let Kind::Avatar(seat) = entity.kind {
                    packed.seats.insert(seat);
                }
            }
            entry.frame = (self.frames().get(cell).copied()).unwrap_or(entry.frame);
            entry.sources.ids = CellIds::EMPTY;
            packed.cells.push(entry);
        }
        Ok(packed)
    }

    /// A character stands still where it arrives. A ship keeps its speed.
    fn stand_still(&mut self, lead: SimId, arrival: &Arrival) {
        let Some(cell) = self.cell_mut(arrival.cell) else {
            return;
        };
        if cell
            .entity(lead)
            .is_some_and(|entity| entity.player.is_some())
        {
            let origin = math::scale(arrival.at.metres_f32(), 1.0 / UNIT);
            craft_seats::put_down(&mut cell.sim_mut().world, lead, origin);
        }
    }
}

/// The frame of a stored character. No ship comes close to it, so it never comes back by itself.
fn nowhere(cell: CellId) -> CellFrame {
    CellFrame::root(cell).of_kind(CellKind::Space)
}

#[derive(Default)]
struct Packed {
    cells: Vec<StashedCellEntry>,
    everybody: BTreeSet<SimId>,
    seats: BTreeSet<Seat>,
    /// The items on the floors.
    floor: BTreeSet<u32>,
}

/// A ship that goes to another universe with areas of the game inside
/// ([`Universe::areas_bound_elsewhere`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundAreas {
    /// The ship, or the one that it follows on its journey.
    pub lead: SimId,
    /// The universe that it goes to.
    pub to: u16,
    /// The modules of the areas, in small letters.
    pub modules: BTreeSet<String>,
    /// The players on board.
    pub crew: BTreeSet<Seat>,
}

/// The name of a module in small letters.
fn small(module: &str) -> String {
    module.to_ascii_lowercase()
}

/// The way from the axes of a body at `at` to those of the cell that it is in.
fn pose(at: CraftPos, rot: DetQuat) -> sim_core::RigidXform {
    let frame = CellFrame::root(CellId::ROOT).at_craft(at, rot);
    frame.map_or(sim_core::RigidXform::IDENTITY, |frame| {
        frame.way_to_parent()
    })
}

/// The rotation of somebody who looks to `yaw`, in degrees.
pub fn upright(yaw: f32) -> DetQuat {
    let (sin, cos) = trig::sin_cos_deg(yaw * 0.5);
    DetQuat::about([0.0, 0.0, 1.0], f64::from(sin), f64::from(cos))
}

/// Whether those of `who` in the cell can go now. Without `who`, everybody in it goes. The
/// ship `lead` can be on its way.
fn check_at_rest(
    world: &mut World,
    who: Option<&[SimId]>,
    lead: Option<SimId>,
) -> Result<(), Refused> {
    let goes = |id: SimId| who.is_none_or(|who| who.contains(&id));
    let now = world.resource::<Clock>().time_ms;
    let mut all = world.kept_filtered::<(
        &Id,
        Option<&Attached>,
        Option<&Fighting>,
        Option<&Travel>,
        Has<Benched>,
        Has<Away>,
    ), Allow<Away>>();
    let mut ids = Vec::new();
    for (id, on, fighting, travels, is_benched, is_away) in all.iter(world) {
        if !goes(id.0) {
            continue;
        }
        ids.push(id.0);
        if on.is_some_and(|on| on.slot.port().is_some()) {
            return Err(Refused::Bound);
        }
        let is_on_way =
            lead == Some(id.0) && matches!(travels, Some(Travel::Jump(_) | Travel::Descent(_)));
        if travels.is_some() && !is_on_way {
            return Err(Refused::Travels);
        }
        if is_benched || is_away || fighting.is_some_and(|one| one.0.mind.driver.is_some()) {
            return Err(Refused::PlaysCompanion);
        }
        if fighting.is_some_and(|one| seam_engagement(&one.0, now)) {
            return Err(Refused::Busy);
        }
    }
    let state = &world.resource::<Scripts>().state;
    let is_busy = ids.iter().any(|id| {
        let body = ObjectId(id.0);
        state.talk.holding(body).is_some()
            || state.plays_pazaak(body)
            || state.trades.contains_key(&id.0)
    });
    let is_busy = is_busy
        || (state.mods.trades.values()).any(|held| ids.iter().any(|id| held.trade.concerns(*id)));
    match is_busy {
        true => Err(Refused::Busy),
        false => Ok(()),
    }
}

/// Makes `state`, which was the cell `old`, the cell `new` of another universe. The players
/// get the seats that `seats` says. Scripts of cells that did not come along do not go on.
fn rename(state: &mut CellState, (old, new): (CellId, CellId), seats: &BTreeMap<Seat, Seat>) {
    let seat_of = |seat: Seat| seats.get(&seat).copied().unwrap_or(seat);
    for entity in &mut state.snapshot.entities {
        if let Kind::Avatar(seat) = &mut entity.kind {
            *seat = seat_of(*seat);
        }
        // Companions follow the same player as before, and a chest stays open for the same one.
        if let Some(leader) = (entity.fighter.as_mut()).and_then(|own| own.mind.leader.as_mut()) {
            *leader = seat_of(*leader);
        }
        if let Some(object) = entity.object.as_mut().filter(|object| object.tenants != 0) {
            let had = (0..crate::MAX_SEATS).filter(|seat| object.tenants & bit(Seat(*seat)) != 0);
            object.tenants = had.fold(0, |all, seat| all | bit(seat_of(Seat(seat))));
        }
    }
    for absent in &mut state.snapshot.absent {
        absent.seat = seat_of(absent.seat);
    }
    state.snapshot.absent.sort_by_key(|absent| absent.seat);
    if let Some(place) = &mut state.snapshot.place {
        place.cell = new;
    }
    let scripts = &mut state.scripts;
    let is_own = |origin: &mut CellId| {
        let is_own = *origin == old;
        *origin = new;
        is_own
    };
    scripts
        .pending
        .retain_mut(|one| is_own(&mut one.origin_cell));
    scripts
        .delayed
        .retain_mut(|one| is_own(&mut one.origin_cell));
    for queue in scripts.actions.values_mut() {
        queue.retain_mut(|one| match &mut one.action {
            Action::Code { origin_cell, .. } => is_own(origin_cell),
            _ => true,
        });
    }
    scripts.actions.retain(|_, queue| !queue.is_empty());
    scripts.location_cells.fill(new);
    scripts.locals = std::mem::take(&mut scripts.locals)
        .into_iter()
        .map(|((owner, kind, nth), value)| {
            let owner = match owner {
                LocalOwnerKey::CellArea(cell) if cell == old => LocalOwnerKey::CellArea(new),
                other => other,
            };
            ((owner, kind, nth), value)
        })
        .collect();
    scripts.skill_uses = std::mem::take(&mut scripts.skill_uses)
        .into_iter()
        .map(|(seat, used)| (seat_of(Seat(seat)).0, used))
        .collect();
}
