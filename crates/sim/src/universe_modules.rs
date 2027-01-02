//! How players go from one module to another one while the universe runs on.
//!
//! A script calls `StartNewModule`, or players walk through a door or a trigger that leads out.
//! In KOTOR and TSL the host stops the world then and installs the next module
//! ([`crate::install`]). A universe with several cells does not have to stop. When its host
//! allows it ([`Universe::set_moves_players`]), the players wait where they are until the cell
//! of the module runs and until their clients have loaded it. Then they and their companions
//! change into it and stand where an install would put them. The scripts of the module hear of
//! them as they do after an install.
//!
//! Whoever waits stands still. When all players of a cell wait, its time stands still too, so
//! nobody is hurt behind a loading screen. The other cells play on.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::World;
use bevy_ecs::query::Allow;
use sim_core::math::{dot, sub};
use sim_core::universe::{CrossingEntry, ModuleTransition, TimeRule, TransitionRule};
use sim_core::{CellId, SimId};
use sim_world::universe_views::ActiveEntityEntry;
use sim_world::{Avatar, Away, Benched, Fighting, Id, Placed, Player};

use collision::UNIT;

use crate::cell_world::CellWorld;
use crate::components::ModComponentTables;
use crate::input::{Command, Seat};
use crate::install::{Arriving, members};
use crate::kept::KeepsQueries as _;
use crate::universe::Universe;
use crate::world::craft_mounts::Ride;
use crate::world::craft_seats;
use crate::world::scripts::Scripts;
use crate::world::{Module, SimWorld};

/// The number that a change to another module has in the place of a portal's.
pub const TO_A_MODULE: u32 = u32::MAX - 2;

/// What the universe knows of the players of a [`ModuleTransition`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Leavers {
    /// The seats that go, when they are only some of those in the cell.
    pub seats: Option<BTreeSet<Seat>>,
    /// The time of the simulation at which the cell of the module ran for them. They wait for
    /// their clients from then on.
    pub open_ms: Option<u64>,
}

/// The command `had` of somebody who stands still. The view stays as it is.
pub(crate) fn standing_still(had: &Command) -> Command {
    Command {
        angles: had.angles,
        weapon: had.weapon,
        reply: had.reply,
        ..Command::default()
    }
}

/// The bodies that players play in a cell.
fn players(world: &mut World) -> BTreeMap<Seat, SimId> {
    let mut all = world.kept::<(&Id, &Avatar)>();
    all.iter(world)
        .map(|(id, avatar)| (avatar.0, id.0))
        .collect()
}

/// Whom the seats in `movers` take along from a cell. `members` are the creatures of the
/// party, when the player who leads it goes.
struct Party {
    players: Vec<(Seat, SimId)>,
    /// The companions, and the own characters of players who play a companion.
    others: Vec<SimId>,
}

impl Party {
    fn of(world: &mut World, movers: &BTreeSet<Seat>, members: &[u32]) -> Party {
        let mut party = Party {
            players: Vec::new(),
            others: Vec::new(),
        };
        let mut all = world.kept_filtered::<(
            &Id,
            Option<&Avatar>,
            Option<&Benched>,
            Option<&Fighting>,
        ), Allow<Away>>();
        for (id, avatar, benched, fighting) in all.iter(world) {
            if let Some(avatar) = avatar {
                if movers.contains(&avatar.0) {
                    party.players.push((avatar.0, id.0));
                }
                continue;
            }
            let follows = fighting.is_some_and(|fighting| {
                let leader = fighting.0.mind.leader;
                leader.is_some_and(|leader| movers.contains(&leader))
                    || fighting.0.alive() && members.contains(&id.0.0)
            });
            if follows || benched.is_some_and(|benched| movers.contains(&benched.0)) {
                party.others.push(id.0);
            }
        }
        party
    }
}

impl Universe {
    /// Whether the universe itself brings players to another module.
    pub fn moves_players(&self) -> bool {
        self.moves_players
    }

    /// The host sets this before the first tick, when it can load the module that players go
    /// to beside the running game ([`Self::wanted_modules`]). Otherwise it stops the universe
    /// for it, or refuses it.
    pub fn set_moves_players(&mut self, on: bool) {
        self.moves_players = on;
    }

    /// The modules that players wait for and that no active cell has, by name. The host loads
    /// them, or it says no ([`Self::refuse_module`]). The areas inside of ships are among them
    /// while somebody is aboard, also when they run, so that the host does not store them
    /// (`crate::universe_insides`).
    pub fn wanted_modules(&self) -> Vec<String> {
        if !self.moves_players {
            return Vec::new();
        }
        let wanted: BTreeSet<String> = (self.module_transitions().iter())
            .filter(|waiting| self.area_of(&waiting.module).is_none())
            .map(|waiting| waiting.module.to_ascii_lowercase())
            .chain(self.space.areas.iter().cloned())
            .collect();
        wanted.into_iter().collect()
    }

    /// Lets nobody go to `module`, because the host cannot load it. Those who waited for it play
    /// on. A ship whose inside the module is has no inside then. The crews of the ships that want to
    /// land there are told of it. Returns whether there was somebody. A recording has it as `RecordedCellLifecycle::RefuseNamedModule`.
    pub fn refuse_module(&mut self, module: &str) -> bool {
        let is_it = |own: &str| own.eq_ignore_ascii_case(module);
        let had = self.space.areas.len();
        self.space.areas.retain(|own| !is_it(own));
        let is_inside = self.space.areas.len() < had;
        if is_inside {
            self.space.awaited.retain(|_, own| !is_it(own));
            self.space.missing.insert(module.to_ascii_lowercase());
        }
        let is_landing = self.refuse_site(module);
        self.drop_transitions(|asked| is_it(&asked.module)) || is_inside || is_landing
    }

    /// The cell of the module that the player in `seat` waits for.
    pub(crate) fn goes_to(&self, seat: Seat) -> Option<CellId> {
        if !self.moves_players {
            return None;
        }
        let waiting = self.module_transitions();
        let nth = (0..waiting.len()).find(|nth| self.movers_of(*nth).contains(&seat))?;
        self.area_of(&waiting[nth].module)
    }

    /// The players who wait for another module, and the cells that stand still because all of
    /// their players do.
    pub(crate) fn seats_on_their_way(&self) -> (BTreeSet<Seat>, BTreeSet<CellId>) {
        let waiting = self.module_transitions();
        if !self.moves_players || waiting.is_empty() {
            return Default::default();
        }
        let seats: BTreeSet<Seat> = (0..waiting.len())
            .flat_map(|nth| self.movers_of(nth))
            .collect();
        let stands_still = |cell: &CellId| {
            let mut there = self.seats().iter().filter(|(_, home)| *home == cell);
            let mut anybody = false;
            there.all(|(seat, _)| {
                anybody = true;
                seats.contains(seat)
            }) && anybody
        };
        let held = (self.frames().values())
            .filter(|frame| frame.time != TimeRule::Shared)
            .map(|frame| frame.id)
            .filter(stands_still)
            .collect();
        (seats, held)
    }

    /// The seats that go along with each player when `StartNewModule` moves groups. A player
    /// goes with those of the same group. A player without a group goes alone.
    pub(crate) fn groups_of(
        &self,
        entities: &BTreeMap<SimId, ActiveEntityEntry>,
    ) -> BTreeMap<Seat, BTreeSet<Seat>> {
        if self.transition_rule() != TransitionRule::CallersGroup {
            return BTreeMap::new();
        }
        let players = (entities.values()).filter_map(|entry| Some((entry.seat?, entry.id)));
        self.grouped(&players.collect())
    }

    fn grouped(&self, players: &BTreeMap<Seat, SimId>) -> BTreeMap<Seat, BTreeSet<Seat>> {
        let factions = &self.campaign().scripts.mods.factions;
        let group = |id: SimId| Some(factions.group(id.0)).filter(|group| *group != 0);
        let with = |seat: Seat, id: SimId| {
            let own = group(id);
            let others = players.iter().filter(|(_, other)| group(**other) == own);
            let mut with: BTreeSet<Seat> = (others.filter(|_| own.is_some()))
                .map(|(seat, _)| *seat)
                .collect();
            with.insert(seat);
            with
        };
        (players.iter())
            .map(|(seat, id)| (*seat, with(*seat, *id)))
            .collect()
    }

    /// The player whom the script that called `StartNewModule` in the cell `from` is about. The
    /// script can belong to the player's character or to a companion, or to somebody who talks
    /// to the player. Otherwise it is the player closest to the object with the script.
    pub(crate) fn script_caller(&mut self, from: CellId) -> Option<Seat> {
        let world = self.cell_mut(from)?.peek();
        let pending = world.resource::<Module>().pending.as_ref();
        let via = pending.map(|exit| exit.via);
        let players = players(world);
        let first = players.keys().next().copied();
        // The host can ask for the script, for example from the console.
        let Some(via) = via else {
            return first;
        };
        let seat_of = |id: u32| {
            let mut all = players.iter();
            all.find(|(_, own)| own.0 == id).map(|(seat, _)| *seat)
        };
        if let Some(seat) = seat_of(via.0) {
            return Some(seat);
        }
        let mut fighters = world.kept::<(&Id, &Fighting)>();
        let follows = (fighters.iter(world))
            .find(|(id, _)| id.0 == via)
            .and_then(|(_, fighting)| fighting.0.mind.leader);
        if let Some(leader) = follows.filter(|leader| players.contains_key(leader)) {
            return Some(leader);
        }
        let talks = &world.resource::<Scripts>().state.talk.conversations;
        let talk = (talks.iter()).find(|talk| [talk.owner.0, talk.speaker.0].contains(&via.0));
        let talks_to =
            talk.and_then(|talk| seat_of(talk.listener.0).or_else(|| seat_of(talk.pc.0)));
        if talks_to.is_some() {
            return talks_to;
        }
        let mut places = world.kept::<(&Id, Option<&Player>, Option<&Placed>)>();
        let places: BTreeMap<SimId, [f32; 3]> = (places.iter(world))
            .filter_map(|(id, player, placed)| {
                let walks = player.map(|player| player.0.origin.map(|units| units * UNIT));
                Some((id.0, walks.or_else(|| placed.map(|placed| placed.0))?))
            })
            .collect();
        let away = |id: &SimId| {
            let (one, other) = (places.get(&via)?, places.get(id)?);
            let apart = sub(*one, *other);
            Some(dot(apart, apart))
        };
        let nearest = (players.iter())
            .filter_map(|(seat, id)| Some((away(id)?, *seat)))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        nearest.map(|(_, seat)| seat).or(first)
    }

    /// Notes that somebody in the cell `from` leaves for `module`. The request is of the player
    /// `caller`. The first request of a group of players wins.
    pub(crate) fn ask_for_module(
        &mut self,
        from: CellId,
        caller: Option<Seat>,
        module: String,
        waypoint: String,
    ) {
        let (cell, seats) = match self.transition_rule() {
            TransitionRule::Everybody => (None, None),
            TransitionRule::CallersCell => (Some(from), None),
            TransitionRule::CallersGroup => (Some(from), Some(self.group_in(from, caller))),
        };
        if seats.as_ref().is_some_and(BTreeSet::is_empty) {
            return;
        }
        let mut waiting = self.module_transitions().iter().zip(&self.leavers);
        // Canonical `(CellId, seq)` tie-break (`M4-14`): first intent wins!
        let has_asked = waiting.any(|(waiting, own)| match (&own.seats, &seats) {
            (Some(had), Some(new)) => !had.is_disjoint(new),
            _ => waiting.cell == cell,
        });
        if has_asked {
            return;
        }
        let transition = ModuleTransition {
            cell,
            module,
            waypoint,
        };
        let leavers = Leavers {
            seats,
            open_ms: None,
        };
        self.add_transition(transition, leavers);
    }

    /// The seats in the group of `caller` in the cell `from`. The snapshot of the cell names
    /// that player from now on.
    fn group_in(&mut self, from: CellId, caller: Option<Seat>) -> BTreeSet<Seat> {
        let (Some(caller), Some(cell)) = (caller, self.cell_mut(from)) else {
            return BTreeSet::new();
        };
        let players = players(cell.peek());
        let is_named = |cell: &CellWorld| {
            let pending = &cell.sim().world.resource::<Module>().pending;
            pending.as_ref().is_none_or(|exit| exit.seat == caller)
        };
        if !is_named(&*cell)
            && let Some(exit) = &mut cell.sim_mut().world.resource_mut::<Module>().pending
        {
            exit.seat = caller;
        }
        (self.grouped(&players).remove(&caller)).unwrap_or_else(BTreeSet::new)
    }

    /// Notes who leaves through a door or a trigger that leads to another module. A cell alone
    /// shows it in its snapshot, and its host installs the module.
    fn note_exits(&mut self) {
        for cell in self.active_cell_ids() {
            let exit = (self.cell(cell))
                .and_then(|cell| cell.sim().world.resource::<Module>().pending.clone());
            if let Some(exit) = exit {
                self.ask_for_module(cell, Some(exit.seat), exit.module, exit.tag);
            }
        }
    }

    /// Ends the conversations, the trades and the pazaak matches of the groups that wait for
    /// another module. The others in their cells go on. Returns whether anything ended.
    pub(crate) fn end_what_groups_do(&mut self) -> bool {
        let groups: Vec<BTreeSet<Seat>> = (0..self.leavers.len())
            .filter(|nth| self.leavers[*nth].seats.is_some())
            .map(|nth| self.movers_of(nth).into_iter().collect())
            .collect();
        let mut anything = false;
        for seats in groups {
            let homes: BTreeSet<CellId> = (seats.iter())
                .filter_map(|seat| self.seat_cell(*seat))
                .collect();
            for home in homes {
                let Some(cell) = self.cell_mut(home) else {
                    continue;
                };
                let party = Party::of(cell.peek(), &seats, &[]);
                let bodies = (party.players.iter().map(|(_, id)| *id)).chain(party.others);
                let bodies: BTreeSet<SimId> = bodies.collect();
                anything |= end_what_they_do(cell, &bodies);
            }
        }
        anything
    }

    /// Brings the players to the modules that they wait for, as soon as the cell of the module
    /// runs and all of their clients have it. The answer is who changed the cell.
    pub(crate) fn change_modules(&mut self) -> Vec<CrossingEntry> {
        let mut went = Vec::new();
        if !self.moves_players {
            return went;
        }
        self.note_exits();
        let now_ms = self.campaign().clock.time_ms;
        let most_ms = self.rules().space.cells.area_wait_ms;
        let mut nth = 0;
        while nth < self.module_transitions().len() {
            let movers = self.movers_of(nth);
            if movers.is_empty() {
                self.end_transition(nth);
                continue;
            }
            let Some(to) = self.area_of(&self.module_transitions()[nth].module) else {
                nth += 1;
                continue;
            };
            let open_ms = *self.leavers[nth].open_ms.get_or_insert(now_ms);
            let waits = self.waits.on
                && !(movers.iter()).all(|seat| self.waits.ready.contains(&(*seat, to)));
            if waits && now_ms.saturating_sub(open_ms) < most_ms {
                nth += 1;
                continue;
            }
            let transition = self.end_transition(nth);
            went.extend(self.move_players(&movers, to, &transition.waypoint));
        }
        if let Some(home) = self.seat_cell(Seat(0)) {
            // What concerns nobody's cell in particular is done where the first player is.
            self.set_primary_cell(home);
        }
        went
    }

    /// Moves the players in `seats` with their companions into the cell `to`. They arrive at the
    /// door or the waypoint `waypoint`.
    fn move_players(&mut self, seats: &[Seat], to: CellId, waypoint: &str) -> Vec<CrossingEntry> {
        let movers: BTreeSet<Seat> = seats.iter().copied().collect();
        let is_other = |(seat, home): (&Seat, &CellId)| *home == to && !movers.contains(seat);
        let is_first = !self.seats().iter().any(is_other);
        let table: Vec<u32> = match movers.contains(&Seat(0)) {
            true => (members(&self.campaign().scripts.party).into_iter())
                .map(|(id, _)| id)
                .collect(),
            false => Vec::new(),
        };
        let mut arriving = Arriving {
            is_first,
            ..Arriving::default()
        };
        let mut went = Vec::new();
        // Those who are in `to` already come first. After the others have come, they would be
        // found there once more.
        let mut cells = self.active_cell_ids();
        cells.sort_by_key(|cell| *cell != to);
        for from in cells {
            let Some(cell) = self.cell_mut(from) else {
                continue;
            };
            let party = Party::of(cell.peek(), &movers, &table);
            if party.players.is_empty() && party.others.is_empty() {
                continue;
            }
            let mut bodies: BTreeSet<SimId> = (party.players.iter().map(|(_, id)| *id))
                .chain(party.others.iter().copied())
                .collect();
            let world = &mut cell.sim_mut().world;
            // The creatures that they ride come along. Whoever else sits on one gets off.
            let rides = Ride::all(world, &bodies);
            for id in &bodies {
                craft_seats::let_out(world, *id);
            }
            for ride in &rides {
                craft_seats::empty(world, ride.mount);
                bodies.insert(ride.mount);
            }
            let mut tables = world.resource_mut::<ModComponentTables>();
            tables.drop_area_rows_of(&bodies);
            cell.sim_mut().forget_visitors(&movers);
            for id in bodies {
                if from == to {
                    continue;
                }
                if self.rehome_entity(id, from, to) {
                    went.push(CrossingEntry {
                        target_cell: to,
                        source_cell: from,
                        sim_id: id,
                        portal_id: TO_A_MODULE,
                    });
                }
            }
            arriving.players.extend(party.players);
            arriving.companions.extend(party.others);
            arriving.rides.extend(rides);
        }
        arriving.players.sort_unstable();
        // The companions stand in the order of the party table.
        let place = |id: &SimId| {
            table
                .iter()
                .position(|of| *of == id.0)
                .unwrap_or(table.len())
        };
        arriving.companions.sort_by_key(|id| (place(id), *id));
        if let Some(cell) = self.cell_mut(to) {
            cell.sim_mut().receive(waypoint, &arriving);
        }
        went
    }
}

/// Ends the conversations, the trades and the pazaak matches of `bodies` in `cell`. Returns
/// whether there were any.
fn end_what_they_do(cell: &mut CellWorld, bodies: &BTreeSet<SimId>) -> bool {
    let is_one = |id: u32| bodies.contains(&SimId(id));
    let talks = |talk: &crate::script::dialogue::Conversation| {
        (talk.joined.iter())
            .chain([&talk.listener, &talk.pc, &talk.asker])
            .any(|id| is_one(id.0))
    };
    let state = &cell.sim().world.resource::<Scripts>().state;
    let is_busy = state.talk.conversations.iter().any(talks)
        || (state.trades.keys().chain(state.quotes.keys())).any(|id| is_one(*id))
        || state.pazaak.iter().any(|table| is_one(table.player));
    if !is_busy {
        return false;
    }
    let world = &mut cell.sim_mut().world;
    let state = &mut world.resource_mut::<Scripts>().into_inner().state;
    state.talk.conversations.retain(|talk| !talks(talk));
    state.trades.retain(|id, _| !is_one(*id));
    state.quotes.retain(|id, _| !is_one(*id));
    let (own, others) = std::mem::take(&mut state.pazaak)
        .into_iter()
        .partition(|table| is_one(table.player));
    state.pazaak = own;
    state.leave_matches();
    state.pazaak = others;
    let mut hold = world.resource_mut::<sim_world::ConversationHold>();
    hold.speakers.retain(|id| !bodies.contains(id));
    true
}

impl SimWorld {
    /// The players in `seats` leave the area. When they come back into a trigger or a doorway
    /// that leads out, they enter it anew.
    fn forget_visitors(&mut self, seats: &BTreeSet<Seat>) {
        let bits = (seats.iter()).fold(0, |bits, seat| bits | crate::party::bit(*seat));
        let mut objects = self.world.kept::<&mut sim_world::Object>();
        for mut object in objects.iter_mut(&mut self.world) {
            if object.state.tenants & bits != 0 {
                object.state.tenants &= !bits;
            }
        }
    }
}
