//! Which cells of a universe each player is sent, and from which place the
//! player sees each of them.
//!
//! A host asks between two ticks. The answer is read from the universe and
//! changes nothing in it, so it is in no hash, no save and no recording.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use collision::UNIT;
use sim_core::math::{dot, fmax, sub};
use sim_core::universe::{CellFrame, CellKind, FramePos, Portal};
use sim_core::{CellId, SimId};
use sim_world::contacts::{ContactLevel, MAX_CONTACTS};
use sim_world::craft::{AttachSlot, CraftBody, CraftMissile, CraftState};
use vehicle_api::{Senses, SensorNumbers, VehicleCatalog};

use crate::Instances;
use crate::anchor;
pub use crate::anchor::{Moving, moving_with};
use crate::input::Seat;
use crate::script::factions::FactionLedger;
use crate::snapshot::{EntityState, Kind, Snapshot};
use crate::universe::Universe;
pub use crate::universe_band::goes_through;
use crate::universe_band::{Band, Combatant, Place, leads_on};
pub use crate::universe_near::near;
pub use crate::universe_ports::way_with_room;
pub use crate::universe_traveller::take_through;
use crate::universe_waits::with_locked;

/// The most cells that one player is sent.
pub const MAX_SEEN_CELLS: usize = sim_core::CELLS_OF_A_PLAYER as usize;
/// The most entities of one cell that are always sent to one player.
pub const MAX_ALWAYS: usize = 16;
/// How near a character is to a portal, in metres, when its player is sent the
/// cell behind it. A character that runs at 5 m/s needs 6 seconds for this way.
const PORTAL_M: f32 = 30.0;
/// The most crafts that are sent as they are because they can touch the player's craft, and in
/// how many seconds they could.
const MOST_TOUCHING: usize = 8;
const TOUCH_S: f32 = 0.5;
/// From this distance on, in metres, the place of a craft that a player only sees is sent less
/// often.
const FAR_M: f32 = 8_000.0;
/// A player sees a craft without any sensors from so many of its radii away.
const SEEN_RADII: f32 = 200.0;
/// A player is told of a craft that could be at the own craft within so many seconds. The clients
/// of two crafts that meet have to know both of them some time before.
const COMING_S: f32 = 1.5;
/// A player sees a shot or a missile that is so near, in metres, or that could be so near within
/// `COMING_S`.
const SHOT_SEEN_M: f32 = 1_000.0;

/// Why a player is sent a cell. A cell with an earlier reason goes first. Only
/// a cell for which the character waits goes before the windows, because the
/// character cannot go on without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Why {
    /// The character that the player plays is there.
    Body,
    /// The craft that carries the player's character is there or will be there
    /// soon, or the cell is the inside of that craft.
    Craft,
    /// The player sees it through a window.
    Window,
    /// It is behind an open portal near the character, or around a ship whose inside is behind one.
    Portal,
}

/// A craft that a player only sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drawn {
    pub id: SimId,
    /// It is so far away that its place is sent less often.
    pub is_far: bool,
}

/// What a player is sent of one cell.
#[derive(Debug, Clone, PartialEq)]
pub struct CellInterest {
    pub cell: CellId,
    pub why: Why,
    /// The place in the cell from which the player sees it: the craft, or else
    /// the character. What is nearer to it is sent first.
    pub eye: FramePos,
    /// The entities there whose changes are always sent, at most `MAX_ALWAYS`.
    /// The player's own body and craft are the first of them.
    pub always: Vec<SimId>,
    /// The crafts there that the player only sees, by rising number. Their places can be
    /// rounded, because the player's client does not move them ahead. All others are sent as they
    /// are.
    pub drawn: Vec<Drawn>,
    /// The player is sent only what the sensors know here (`AddedInterest::by_sensors`).
    pub by_sensors: bool,
    /// The character stands in a doorway to the cell, or has walked on behind
    /// it, or the player waits to change into it. Until the player's client has the
    /// cell, it cannot go there, so this cell is sent before others.
    pub waited_for: bool,
}

/// What a player is sent.
#[derive(Debug, Clone, PartialEq)]
pub struct SeatInterest {
    pub seat: Seat,
    /// The body that the player moves. There is none while the player watches.
    pub body: Option<SimId>,
    /// At most `MAX_SEEN_CELLS`. The first is the cell of the body.
    pub cells: Vec<CellInterest>,
    /// What the player may not know of, in every cell.
    pub hidden: Arc<BTreeSet<SimId>>,
    /// The crafts that carry goods of which the player may not know.
    pub sealed: Arc<BTreeSet<SimId>>,
    /// The crafts that no sensors have found and that the player knows all the same, because they
    /// or their shots are in sight. The host remembers them for a while (`Doors::knowing`).
    pub noticed: BTreeSet<SimId>,
}

/// What a host adds to the interest of its players. It is empty in KOTOR and
/// TSL, so their players are sent the same as without it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AddedInterest {
    /// The craft that each player looks from, when it is not the one that carries
    /// the player's character. The universe finds it only in a cell that runs. The
    /// host also names its cell in `windows` until it does.
    pub crafts: BTreeMap<Seat, SimId>,
    /// The cells that a player sees through windows, the most important first.
    pub windows: BTreeMap<Seat, Vec<CellId>>,
    /// More entities whose changes a player is always sent.
    pub always: BTreeMap<Seat, BTreeSet<SimId>>,
    /// The entities that a player may not know of. A player's own body cannot
    /// be hidden from that player.
    pub hidden: BTreeMap<Seat, Arc<BTreeSet<SimId>>>,
    /// In space, a player is sent only what the sensors of the own craft and of its friends know.
    /// The friends are the crafts of the own squad, and those with somebody of a group of the own
    /// crew. A craft that no sensors have found is hidden from the player, with everybody in its
    /// seats, its shots and its missiles. The goods of a craft are hidden until the sensors have
    /// scanned it. The player always knows the friends. The sensors know nothing of another cell,
    /// and a player without a craft has none. Then only the crafts that are close enough to see
    /// are sent, without their goods.
    pub by_sensors: bool,
}

/// A craft that is not joined to the player's own one.
struct Other {
    id: SimId,
    /// Its place in the list of the cell's crafts.
    nth: usize,
    /// How far the farthest part of it is from its middle.
    radius: f32,
    /// How far away it is.
    apart: f32,
    /// How far apart the outsides of the two crafts are.
    room: f32,
    /// How fast it moves, seen from the own craft.
    speed: f32,
}

impl Other {
    /// How far it is from touching the own craft within `seconds`. It can touch it when this is
    /// not above 0.
    fn gap(&self, seconds: f32) -> f32 {
        self.room - self.speed * seconds
    }
}

/// The crafts of one cell that are not joined to the player's own one and that nobody named.
struct Others<'a> {
    /// The first ones can touch the own craft first.
    list: Vec<Other>,
    /// How many of them can touch it, at most `MOST_TOUCHING`.
    touching: usize,
    /// The crafts of the cell that are not in `list`, by rising number.
    close: Vec<SimId>,
    there: &'a Snapshot,
    /// Where the own craft is, or else the eye, and how fast it moves.
    at: [f32; 3],
    velocity: [f32; 3],
    /// The own craft is in the cell.
    has_craft: bool,
}

/// The crafts of a cell, for the questions that every player there asks.
struct Fleet {
    /// The snapshot that it was made of.
    of: Arc<Snapshot>,
    /// Who sits in each craft. These characters are in the list of the crafts too, but they have
    /// no body there.
    aboard: BTreeMap<SimId, Vec<SimId>>,
    /// Those that are no missiles, by rising number.
    ships: Vec<Ship>,
    /// The places of the missiles in the list of the cell's crafts.
    missiles: Vec<usize>,
}

struct Ship {
    id: SimId,
    /// The leader of its squad.
    leader: Option<SimId>,
    /// The groups of the characters in its seats.
    groups: BTreeSet<u32>,
    has_goods: bool,
}

impl Fleet {
    fn of(of: &Arc<Snapshot>, factions: &FactionLedger) -> Self {
        let mut aboard: BTreeMap<SimId, Vec<SimId>> = BTreeMap::new();
        let mut missiles = Vec::new();
        for (nth, (id, craft)) in of.crafts.iter().enumerate() {
            match (&craft.body, craft.attached) {
                (None, Some(on)) => aboard.entry(on.parent).or_default().push(*id),
                (Some(_), _) if craft.missile.is_some() => missiles.push(nth),
                _ => {}
            }
        }
        let is_ship = |craft: &CraftState| craft.body.is_some() && craft.missile.is_none();
        let ships = of.crafts.iter().filter(|(_, craft)| is_ship(craft));
        let ship = |(id, craft): &(SimId, CraftState)| {
            let groups = aboard.get(id).into_iter().flatten();
            let groups = groups.map(|id| factions.group(id.0));
            Ship {
                id: *id,
                leader: leader_of(craft),
                groups: groups.filter(|group| *group != 0).collect(),
                has_goods: craft.has_goods(),
            }
        };
        Self {
            ships: ships.map(ship).collect(),
            of: of.clone(),
            aboard,
            missiles,
        }
    }

    fn ship(&self, id: SimId) -> Option<&Ship> {
        let at = self.ships.binary_search_by_key(&id, |ship| ship.id).ok()?;
        Some(&self.ships[at])
    }
}

/// What one player does not know of a cell.
#[derive(Default)]
struct NotKnown {
    hidden: BTreeSet<SimId>,
    /// The crafts whose goods nobody has scanned.
    goods: BTreeSet<SimId>,
    /// `SeatInterest::noticed`.
    noticed: BTreeSet<SimId>,
}

/// A craft whose list of contacts is full. Nobody knows whether it has found what is behind the
/// farthest one.
struct FullList {
    at: [f32; 3],
    farthest: f32,
    senses: Senses,
}

/// Who asks what the sensors know.
struct Asking<'a> {
    seat: Seat,
    /// The character of the player.
    who: Option<SimId>,
    /// The craft of the player, in whatever cell it is.
    own: Option<SimId>,
    /// The eye of the cell is where the player is.
    is_placed: bool,
    /// The cells that the player is sent.
    cells: &'a [CellId],
    snapshots: &'a Snapshots,
}

type Snapshots = BTreeMap<CellId, Arc<Snapshot>>;

/// The portals of each cell, and the crafts that have an inside. It is made once
/// for all players.
pub struct Doors<'a> {
    universe: &'a Universe,
    portals: BTreeMap<CellId, Vec<&'a Portal>>,
    /// The inside of each craft that has one.
    insides: BTreeMap<SimId, CellId>,
    /// The cells inside of crafts, each with its craft.
    decks: BTreeMap<CellId, SimId>,
    /// The crafts that each player knew a moment ago.
    lately: BTreeMap<Seat, BTreeSet<SimId>>,
    /// How well each craft can be found, once somebody asked.
    senses: RefCell<BTreeMap<SimId, Senses>>,
    /// The crafts of each cell, once somebody asked.
    fleets: RefCell<BTreeMap<CellId, Rc<Fleet>>>,
}

impl<'a> Doors<'a> {
    pub fn of(universe: &'a Universe) -> Self {
        let mut portals: BTreeMap<CellId, Vec<&Portal>> = BTreeMap::new();
        for portal in universe.portals() {
            for cell in BTreeSet::from([portal.spec.cell_a, portal.spec.cell_b]) {
                portals.entry(cell).or_default().push(portal);
            }
        }
        Self {
            universe,
            portals,
            insides: universe.insides(),
            decks: universe.decks(),
            lately: BTreeMap::new(),
            senses: RefCell::default(),
            fleets: RefCell::default(),
        }
    }

    /// Each player still knows the crafts in `lately`. The host puts those there that were in
    /// `SeatInterest::noticed` a moment ago, so a craft at the edge of the sight does not come and
    /// go.
    #[must_use]
    pub fn knowing(mut self, lately: BTreeMap<Seat, BTreeSet<SimId>>) -> Self {
        self.lately = lately;
        self
    }

    /// The craft that carries the character `body` of the cell `home`: the one in
    /// whose seat it sits, or the one whose inside the cell is.
    fn carrier(&self, body: SimId, home: CellId, snapshots: &Snapshots) -> Option<SimId> {
        let sits_in = self.sits_in(body, home, snapshots);
        sits_in.or_else(|| self.decks.get(&home).copied())
    }

    /// The craft of the cell `home` in whose seat the character `body` sits.
    fn sits_in(&self, body: SimId, home: CellId, snapshots: &Snapshots) -> Option<SimId> {
        let crafts = &snapshots.get(&home)?.crafts;
        let at = crafts.binary_search_by_key(&body, |(id, _)| *id).ok()?;
        let on = crafts[at].1.attached;
        on.filter(|on| !matches!(on.slot, AttachSlot::Remote(_)))
            .map(|on| on.parent)
    }

    /// The cell that a character is in after it stood up from a seat of `craft`. It is the
    /// inside of the craft. A craft without one, such as a boarding pod, lets its crew out
    /// into the craft that it is joined to.
    fn way_in(&self, craft: SimId, snapshots: &Snapshots) -> Option<CellId> {
        if let Some(own) = self.insides.get(&craft) {
            return Some(*own);
        }
        if let Some(area) = self.universe.area_at_port(craft) {
            return Some(area);
        }
        let home = self.universe.entity_cell(craft)?;
        let crafts = &snapshots.get(&home)?.crafts;
        let joined = crafts.iter().filter_map(|(id, state)| {
            let on = state.attached.filter(|on| on.slot.port().is_some())?;
            match (*id == craft, on.parent == craft) {
                (true, _) => Some(on.parent),
                (_, true) => Some(*id),
                _ => None,
            }
        });
        let mut insides = joined.filter_map(|other| self.insides.get(&other));
        insides.next().copied()
    }

    /// The portals that lead out of `cell`, each with the cell behind it.
    fn out_of(&self, cell: CellId) -> impl Iterator<Item = (&'a Portal, CellId)> {
        (self.portals.get(&cell).into_iter().flatten())
            .filter_map(move |portal| Some((*portal, portal.other_side(cell)?)))
    }

    /// The numbers of the portals through which the character of `seat` can go
    /// now. A closed portal is not one of them, and neither is one to a cell
    /// that the player's client has not loaded, when portals wait for clients.
    /// Neither is one at which an enemy keeps the character in its cell, nor one
    /// to a cell that moves with the character. The client moves its character
    /// ahead of the host, and asks `goes_through` where it goes.
    pub fn gates(&self, seat: Seat, snapshots: &Snapshots) -> Vec<u32> {
        let Some(cell) = self.universe.seat_cell(seat) else {
            return Vec::new();
        };
        let body = snapshots.get(&cell).and_then(|there| there.body(seat));
        // Who sits in a craft goes where the craft goes.
        if body.is_some_and(|body| self.sits_in(body.id, cell, snapshots).is_some()) {
            return Vec::new();
        }
        let mut gates: Vec<u32> = self
            .out_of(cell)
            .filter(|(portal, other)| portal.spec.open && self.universe.lets_through(seat, *other))
            .filter(|(portal, _)| portal.is_seamless())
            .filter(|(_, other)| self.can_enter(body, *other))
            .filter(|(portal, _)| !self.is_kept(seat, cell, portal, snapshots))
            .map(|(portal, _)| portal.spec.id)
            .collect();
        gates.sort_unstable();
        gates
    }

    /// Whether `cell` moves neither with `body` nor with somebody who is locked
    /// together with it.
    fn can_enter(&self, body: Option<&EntityState>, cell: CellId) -> bool {
        body.is_none_or(|body| {
            with_locked(body.id, body.fighter.as_ref())
                .all(|one| anchor::lets_in(self.universe.frames(), one, cell))
        })
    }

    /// Whether an enemy at `portal` keeps the character of `seat` in `cell`.
    fn is_kept(&self, seat: Seat, cell: CellId, portal: &Portal, snapshots: &Snapshots) -> bool {
        if cell != portal.spec.band_owner() {
            return false;
        }
        let (Some(there), Some(world)) = (snapshots.get(&cell), self.universe.cell(cell)) else {
            return false;
        };
        let is_near = |body: &EntityState| {
            let at = body.player.as_ref().map(|player| player.origin);
            at.is_some_and(|at| portal.in_seam_band(cell, at))
        };
        let Some(own) = there.body(seat).filter(|body| is_near(body)) else {
            return false;
        };
        let level = world.sim().level().clone();
        let instances = Instances::in_snapshot(&level, there);
        let combatant = |entity| Combatant::of_entity(there, &instances, entity);
        let place = Place {
            doors: level.states_in(there),
            reputation: Arc::clone(&there.standing),
            level,
        };
        let now_ms = self.universe.campaign().clock.time_ms;
        let fighters = there.entities.iter().filter_map(combatant);
        Band::of(portal, self.universe.frames(), place, fighters, now_ms)
            .zip(combatant(own))
            .is_some_and(|(band, own)| band.enemy_keeps(own))
    }

    /// What `seat` is sent after a tick with these `snapshots`.
    pub fn interest(
        &self,
        seat: Seat,
        snapshots: &Snapshots,
        added: &AddedInterest,
    ) -> SeatInterest {
        let frames = self.universe.frames();
        let place = |id: SimId| {
            let cell = self.universe.entity_cell(id)?;
            Some((cell, snapshots.get(&cell)?.get(id)?.position))
        };
        let home = (self.universe.seat_cell(seat)).unwrap_or_else(|| self.universe.primary_cell());
        let body = snapshots.get(&home).and_then(|cell| cell.body(seat));
        let from = eye(frames, home, body.map(|body| body.position));

        let mut set = Set::default();
        set.add(home, Why::Body, from);
        let craft =
            (added.crafts.get(&seat).copied()).or_else(|| self.carrier(body?.id, home, snapshots));
        if let Some((cell, at)) = craft.and_then(place) {
            let from = eye(frames, cell, Some(at));
            set.add(cell, Why::Craft, from);
            set.see_from(from);
        }
        // Who stands up from the seat is inside at once. A craft without an inside has a port, and
        // the player looks through it.
        if let Some((craft, inside)) =
            craft.and_then(|craft| Some((craft, self.way_in(craft, snapshots)?)))
        {
            let looks_in = || {
                let port = self.universe.port_behind(craft);
                port.or_else(|| from.seen_from(frames, inside))
            };
            let there = match self.insides.contains_key(&craft) {
                true => None,
                false => looks_in(),
            };
            set.add(inside, Why::Craft, eye(frames, inside, there));
        }
        // A player who waits for a seat stands right before the craft.
        let wished = self.universe.craft_of_wish(seat);
        for cell in self.universe.coming_cells(seat) {
            let there = from.seen_from(frames, cell).or_else(|| {
                let (home, at) = wished.and_then(place)?;
                (home == cell).then_some(at)
            });
            set.add(cell, Why::Craft, eye(frames, cell, there));
        }
        let at = body.map(|body| body.position);
        let near = at.map_or_else(Vec::new, |at| self.nearest_open(home, at));
        let level = self.universe.cell(home).map(|cell| cell.sim().level());
        let (waits, others): (Vec<_>, Vec<_>) = near.into_iter().partition(|(portal, other)| {
            let there = at.map(|at| at.map(units)).zip(level);
            there.is_some_and(|(at, level)| leads_on(portal, frames, level, home, at).is_some())
                && self.can_enter(body, *other)
        });
        let add_near = |set: &mut Set, near: &[(&Portal, CellId)]| {
            for (portal, other) in near {
                let through = portal.own_way(home).map(|way| way.apply_metres(from.at));
                let there = through
                    .or_else(|| from.seen_from(frames, *other))
                    .or_else(|| Some(portal.middle(*other)?.map(|units| units * UNIT)));
                set.add(*other, Why::Portal, eye(frames, *other, there));
            }
        };
        add_near(&mut set, &waits);
        for cell in added.windows.get(&seat).into_iter().flatten() {
            set.add(
                *cell,
                Why::Window,
                eye(frames, *cell, from.seen_from(frames, *cell)),
            );
        }
        add_near(&mut set, &others);
        // The inside of a ship has windows, and whoever goes in there is in a craft at once.
        let behind = waits.iter().chain(&others);
        let ships: Vec<(SimId, (CellId, [f32; 3]))> = behind
            .filter_map(|(_, other)| self.decks.get(other))
            .filter_map(|ship| Some((*ship, place(*ship)?)))
            .filter(|(_, (cell, _))| *cell != home)
            .collect();
        for (_, (cell, at)) in &ships {
            set.add(*cell, Why::Portal, eye(frames, *cell, Some(*at)));
        }
        for has in &mut set.0 {
            has.waited_for = waits.iter().any(|(_, other)| *other == has.cell)
                || self.universe.goes_to(seat) == Some(has.cell);
        }

        let own = body.map(|body| body.id);
        let wished = wished.filter(|_| added.by_sensors);
        let more = added.always.get(&seat).into_iter().flatten().copied();
        let more = more.chain(wished);
        for id in own.into_iter().chain(craft).chain(more) {
            // The body can be in its cell's snapshot and not in the index yet.
            let cell = match Some(id) == own {
                true => Some(home),
                false => self.universe.entity_cell(id),
            };
            set.always(cell, id);
        }
        // A player outside of the ship sees through its windows what its crew sees.
        let craft = craft.or_else(|| ships.first().map(|(ship, _)| *ship));
        let mut hidden = (added.hidden.get(&seat)).map_or_else(Arc::default, Arc::clone);
        if own.is_some_and(|own| hidden.contains(&own)) {
            Arc::make_mut(&mut hidden).retain(|id| Some(*id) != own);
        }
        let (mut sealed, mut noticed) = (BTreeSet::new(), BTreeSet::new());
        let mut not_found: BTreeSet<SimId> = BTreeSet::new();
        let cells: Vec<CellId> = set.0.iter().map(|has| has.cell).collect();
        let waits_in = wished.and_then(|craft| self.universe.entity_cell(craft));
        for has in &mut set.0 {
            let is_few = |there: &Arc<Snapshot>| there.crafts.len() <= MOST_TOUCHING;
            let is_few = snapshots.get(&has.cell).is_none_or(is_few);
            if is_few && !added.by_sensors {
                continue;
            }
            let Some(others) = self.others(has, craft, snapshots) else {
                continue;
            };
            if !is_few {
                has.drawn = only_seen(&others);
            }
            if !added.by_sensors {
                continue;
            }
            let asking = Asking {
                seat,
                who: own,
                own: craft,
                // Without a place, `eye` is only the middle of the cell.
                is_placed: has.why == Why::Portal
                    || waits_in == Some(has.cell)
                    || own.is_some() && from.seen_from(frames, has.cell).is_some(),
                cells: &cells,
                snapshots,
            };
            has.by_sensors = true;
            let mut unknown = self.not_known(has.cell, &asking, &others);
            // Both are by rising number.
            let mut left_out = unknown.hidden.iter().peekable();
            has.drawn.retain(|other| {
                while left_out.next_if(|id| **id < other.id).is_some() {}
                left_out.peek() != Some(&&other.id)
            });
            not_found.append(&mut unknown.hidden);
            sealed.extend(unknown.goods);
            noticed.extend(unknown.noticed);
        }
        // A craft can be in one cell and its shot in the sight of another one.
        for id in &noticed {
            not_found.remove(id);
        }
        if hidden.is_empty() {
            hidden = Arc::new(not_found);
        } else if !not_found.is_empty() {
            Arc::make_mut(&mut hidden).extend(not_found);
        }
        SeatInterest {
            seat,
            body: own,
            cells: set.0,
            hidden,
            sealed: Arc::new(sealed),
            noticed,
        }
    }

    /// The crafts of `cell` in `snapshots`.
    fn fleet(&self, cell: CellId, snapshots: &Snapshots) -> Option<Rc<Fleet>> {
        let there = snapshots.get(&cell)?;
        let mut fleets = self.fleets.borrow_mut();
        if let Some(fleet) = fleets.get(&cell).filter(|had| Arc::ptr_eq(&had.of, there)) {
            return Some(fleet.clone());
        }
        let factions = &self.universe.campaign().scripts.mods.factions;
        let fleet = Rc::new(Fleet::of(there, factions));
        fleets.insert(cell, fleet.clone());
        Some(fleet)
    }

    /// The groups of the character `who` and of everybody in the seats and in the rooms of the
    /// craft `own`. A crew sees the same.
    fn groups_of_crew(
        &self,
        who: Option<SimId>,
        own: Option<SimId>,
        snapshots: &Snapshots,
    ) -> BTreeSet<u32> {
        let factions = &self.universe.campaign().scripts.mods.factions;
        let mut crew: Vec<SimId> = who.into_iter().collect();
        let mut groups = BTreeSet::new();
        if let Some(own) = own {
            let around = self.universe.entity_cell(own);
            let around = around.and_then(|cell| self.fleet(cell, snapshots));
            if let Some(ship) = around.as_ref().and_then(|fleet| fleet.ship(own)) {
                groups.clone_from(&ship.groups);
            }
            let rooms = (self.insides.get(&own)).and_then(|cell| snapshots.get(cell));
            let inside = rooms.into_iter().flat_map(|there| &there.entities);
            let inside = inside.filter(|entity| matches!(entity.kind, Kind::Avatar(_)));
            crew.extend(inside.map(|entity| entity.id));
        }
        let more = crew.iter().map(|id| factions.group(id.0));
        groups.extend(more.filter(|group| *group != 0));
        groups
    }

    /// How far the sensors of the craft `id` of `cell` reach now, and how well it can be found.
    fn senses_of(&self, cell: CellId, id: SimId, craft: &CraftState) -> Option<Senses> {
        if let Some(known) = self.senses.borrow().get(&id) {
            return Some(*known);
        }
        let catalog = self.universe.cell(cell)?.sim().level().vehicles();
        let rules = crate::part_rules(&self.universe.rules());
        let vehicle = catalog.vehicle(craft.body.as_ref()?.class)?;
        let systems = craft.systems.as_ref();
        let supply = systems.map(|systems| catalog.supply(systems, &rules));
        let senses = catalog.senses(vehicle, systems.zip(supply.as_ref()), &rules);
        self.senses.borrow_mut().insert(id, senses);
        Some(senses)
    }

    /// What the sensors of the own craft and of its friends do not know of `cell`
    /// (`AddedInterest::by_sensors`): the crafts that they have not found, with everybody in their
    /// seats, and the crafts whose goods they have not scanned. `others` are the crafts there.
    ///
    /// The player knows some crafts without sensors:
    ///
    /// - the friends, and a craft that is joined to the own one or that its crew aims at,
    /// - a craft that is near enough to see,
    /// - a craft that could be at the own one within `COMING_S`,
    /// - a craft whose shot or missile is in sight, or whose missile flies to the own craft or to a
    ///   friend,
    /// - the craft of the order to the helm, because the player's computer also steers by it,
    /// - a craft of `Doors::knowing`.
    ///
    /// Their goods can still be hidden. A shot or a missile is known with the craft that fired it.
    /// A missile is also known when the sensors have found it.
    ///
    /// The list of a craft has room for `MAX_CONTACTS` crafts, the nearest ones. When it is
    /// full, nobody knows whether the sensors have found a craft behind the farthest one in the
    /// list. The player is sent it if the sensors reach so far.
    fn not_known(&self, cell: CellId, asking: &Asking<'_>, others: &Others<'_>) -> NotKnown {
        let mut not = NotKnown::default();
        let snapshots = asking.snapshots;
        // The squad and the order of the own craft are known in every cell.
        let flies_in = asking.own.and_then(|own| self.universe.entity_cell(own));
        let ship = asking.own.zip(flies_in);
        let ship = ship.and_then(|(own, cell)| craft_of(snapshots.get(&cell)?, own));
        let of_own = ship.and_then(leader_of).or(asking.own);
        let steers_by = ship.and_then(|ship| ship.helm?.target());
        let own = asking.own.filter(|_| flies_in == Some(cell));
        let world = self.universe.cell(cell);
        let Some((world, fleet)) = world.zip(self.fleet(cell, snapshots)) else {
            return not;
        };
        let vehicles = world.sim().level().vehicles();
        let there = others.there;
        let groups = self.groups_of_crew(asking.who, asking.own, snapshots);
        let is_friend = |ship: &Ship| {
            let is_in_squad = of_own.is_some() && [Some(ship.id), ship.leader].contains(&of_own);
            Some(ship.id) == own || is_in_squad || !ship.groups.is_disjoint(&groups)
        };
        let friends = fleet.ships.iter().filter(|ship| is_friend(ship));
        let friends: BTreeSet<SimId> = friends.map(|ship| ship.id).collect();
        let (mut found, mut scanned) = (BTreeSet::new(), BTreeSet::new());
        let mut full: Vec<FullList> = Vec::new();
        for friend in &friends {
            let list = there.contacts.of(*friend);
            for contact in list {
                found.insert(contact.craft);
                if contact.level == ContactLevel::Scanned {
                    scanned.insert(contact.craft);
                }
            }
            if list.len() == MAX_CONTACTS {
                full.extend(self.full_list(cell, *friend, there));
            }
        }
        let numbers = crate::sensor_numbers(&self.universe.rules());
        let is_past_a_list = |id: SimId, craft: &CraftState| {
            let Some(body) = craft.body.as_ref().filter(|_| !full.is_empty()) else {
                return false;
            };
            let at = body.body.pos.metres_f32();
            let Some(senses) = self.senses_of(cell, id, craft) else {
                return false;
            };
            full.iter().any(|list| {
                let apart = length(sub(at, list.at));
                apart > list.farthest && apart <= reach_m(vehicles, [list.senses, senses], &numbers)
            })
        };
        let lately = self.lately.get(&asking.seat);
        let was_known = |id: SimId| lately.is_some_and(|lately| lately.contains(&id));
        let is_placed = asking.is_placed || others.has_craft;
        let is_near = |at: [f32; 3], velocity: [f32; 3]| {
            let comes = length(sub(velocity, others.velocity)) * COMING_S;
            is_placed && length(sub(at, others.at)) <= SHOT_SEEN_M + comes
        };

        let seal = |not: &mut NotKnown, id: SimId| {
            let has_goods = fleet.ship(id).is_some_and(|ship| ship.has_goods);
            if has_goods && !scanned.contains(&id) && !friends.contains(&id) {
                not.goods.insert(id);
            }
        };
        // The player sees a craft that is joined to the own one or that a gunner aims at. The
        // sensors still have to scan its goods.
        for id in &others.close {
            seal(&mut not, *id);
        }
        // One that flies to the own craft is close.
        let missiles: Vec<(SimId, &CraftMissile, bool)> = (fleet.missiles.iter())
            .filter_map(|nth| {
                let (id, craft) = &there.crafts[*nth];
                let (missile, body) = (craft.missile.as_ref()?, craft.body.as_ref()?);
                let is_seen = others.close.binary_search(id).is_ok()
                    || is_near(body.body.pos.metres_f32(), body.body.vel)
                    || (missile.target).is_some_and(|to| friends.contains(&to));
                Some((*id, missile, is_seen))
            })
            .collect();
        let mut hidden = Vec::new();
        for (at, other) in others.list.iter().enumerate() {
            let id = other.id;
            if friends.contains(&id) || fleet.ship(id).is_none() {
                continue;
            }
            let is_seen = at < others.touching
                || is_placed
                    && (other.apart <= other.radius * SEEN_RADII || other.gap(COMING_S) <= 0.0)
                || steers_by == Some(id)
                || is_past_a_list(id, &there.crafts[other.nth].1);
            let is_found = found.contains(&id);
            if is_found || is_seen || was_known(id) {
                seal(&mut not, id);
                if is_seen && !is_found {
                    not.noticed.insert(id);
                }
            } else {
                hidden.push(id);
            }
        }
        not.hidden = hidden.into_iter().collect();
        self.find_by_shots((asking.cells, is_near), &found, &missiles, there, &mut not);
        for (ship, crew) in &fleet.aboard {
            if not.hidden.contains(ship) {
                not.hidden.extend(crew);
            }
        }
        // Their shots gave these away. The sensors have not scanned them.
        for id in &not.noticed.clone() {
            seal(&mut not, *id);
        }
        not
    }

    /// Whoever fired a shot or a missile that is in sight is not hidden any more. The missiles of
    /// the crafts that stay hidden are hidden too. A craft that is in none of `cells` counts as
    /// hidden while nothing that it fired is in sight. `missiles` have the number of each missile,
    /// and whether it is in sight.
    fn find_by_shots(
        &self,
        (cells, is_near): (&[CellId], impl Fn([f32; 3], [f32; 3]) -> bool),
        found: &BTreeSet<SimId>,
        missiles: &[(SimId, &CraftMissile, bool)],
        there: &Snapshot,
        not: &mut NotKnown,
    ) {
        let is_away = |id: SimId| craft_of(there, id).is_none();
        let is_gone = |id: SimId| {
            is_away(id) && (self.universe.entity_cell(id)).is_none_or(|cell| !cells.contains(&cell))
        };
        let (mut in_sight, mut gone) = (BTreeSet::new(), BTreeSet::new());
        for shot in &there.shots {
            if !is_away(shot.shooter) && !not.hidden.contains(&shot.shooter) {
                continue;
            }
            if is_gone(shot.shooter) {
                gone.insert(shot.shooter);
            }
            let at = shot.at(there.time_ms).map(|at| at.metres_f32());
            if at.is_some_and(|at| is_near(at, shot.vel)) {
                in_sight.insert(shot.shooter);
            }
        }
        for (_, missile, is_seen) in missiles {
            if is_gone(missile.shooter) {
                gone.insert(missile.shooter);
            }
            if *is_seen {
                in_sight.insert(missile.shooter);
            }
        }
        for id in &in_sight {
            if not.hidden.remove(id) || is_away(*id) {
                not.noticed.insert(*id);
            }
        }
        not.hidden.extend(gone.difference(&in_sight));
        for (id, missile, is_seen) in missiles {
            let is_unknown = not.hidden.contains(&missile.shooter) || is_away(missile.shooter);
            if !is_seen && !found.contains(id) && is_unknown {
                not.hidden.insert(*id);
            }
        }
    }

    /// The craft `id`, whose list of contacts is full.
    fn full_list(&self, cell: CellId, id: SimId, there: &Snapshot) -> Option<FullList> {
        let craft = craft_of(there, id)?;
        let place = |craft: &CraftState| Some(craft.body.as_ref()?.body.pos.metres_f32());
        let at = place(craft)?;
        let contacts = there.contacts.of(id).iter();
        let ways = contacts.filter_map(|contact| place(craft_of(there, contact.craft)?));
        Some(FullList {
            at,
            farthest: ways.map(|other| length(sub(other, at))).fold(0.0, fmax),
            senses: self.senses_of(cell, id, craft)?,
        })
    }

    /// The crafts of a cell in space, whose own craft is `own`. The own craft is none of them, nor
    /// what it is joined to, what its crew aims at, or what `always` names. There are none for a
    /// cell of another kind.
    fn others<'s>(
        &self,
        has: &CellInterest,
        own: Option<SimId>,
        snapshots: &'s Snapshots,
    ) -> Option<Others<'s>> {
        let there = snapshots.get(&has.cell)?;
        let level = self.universe.cell(has.cell)?.sim().level();
        // The level of an own cell does not always say what kind of cell it makes. An area where
        // ships fight is a piece of space only for its level.
        let frame = self.universe.frames().get(&has.cell);
        let is_space = frame.is_some_and(|frame| frame.kind == CellKind::Space)
            || level.kind() == CellKind::Space;
        if !is_space {
            return None;
        }
        let ship = own.and_then(|own| craft_of(there, own));
        let body = ship.and_then(|ship| ship.body);
        let radius = |of: &CraftBody| radius_of(level.vehicles(), of);
        let mut exact: BTreeSet<SimId> = has.always.iter().copied().chain(own).collect();
        if let Some(ship) = ship {
            exact.extend(ship.attached.map(|on| on.parent));
            exact.extend(ship.tow.map(|tow| tow.craft));
            exact.extend(body.and_then(|body| body.contact.craft()));
            exact.extend(ship.pilot.and_then(|pilot| pilot.target));
            let seats = ship.seats.iter().flat_map(|seats| &seats.0);
            exact.extend(seats.filter_map(|seat| seat.lock));
        }
        let (at, velocity) = body.map_or((has.eye.at, [0.0; 3]), |body| {
            (body.body.pos.metres_f32(), body.body.vel)
        });
        let own_radius = body.as_ref().and_then(radius).unwrap_or(0.0);
        let (mut others, mut close) = (Vec::<Other>::new(), Vec::new());
        for (nth, (id, craft)) in there.crafts.iter().enumerate() {
            let Some(other) = &craft.body else { continue };
            let is_joined = craft.attached.is_some_and(|on| Some(on.parent) == own)
                || craft.tow.is_some_and(|tow| Some(tow.craft) == own)
                || own.is_some() && other.contact.craft() == own
                || (craft.missile.as_ref()).is_some_and(|missile| {
                    own.is_some() && (missile.target == own || Some(missile.shooter) == own)
                });
            if is_joined || exact.contains(id) {
                close.push(*id);
                continue;
            }
            let size = radius(other).unwrap_or(0.0);
            let apart = length(sub(other.body.pos.metres_f32(), at));
            others.push(Other {
                id: *id,
                nth,
                radius: size,
                apart,
                room: apart - own_radius - size,
                speed: length(sub(other.body.vel, velocity)),
            });
        }
        let order = |a: &Other, b: &Other| a.gap(TOUCH_S).total_cmp(&b.gap(TOUCH_S));
        others.sort_unstable_by(|a, b| order(a, b).then(a.id.cmp(&b.id)));
        let touching = (others.iter().take(MOST_TOUCHING))
            .take_while(|other| body.is_some() && other.gap(TOUCH_S) <= 0.0)
            .count();
        Some(Others {
            list: others,
            touching,
            close,
            there,
            at,
            velocity,
            has_craft: body.is_some(),
        })
    }

    /// The open portals of `cell` within `PORTAL_M` metres of `at`, the nearest
    /// first.
    fn nearest_open(&self, cell: CellId, at: [f32; 3]) -> Vec<(&'a Portal, CellId)> {
        let at = at.map(units);
        let mut near: Vec<_> = self
            .out_of(cell)
            .filter(|(portal, _)| portal.spec.open)
            .filter_map(|(portal, other)| {
                let metres = portal.distance(cell, at)? * UNIT;
                (metres <= PORTAL_M).then_some((metres, portal, other))
            })
            .collect();
        near.sort_by(|a, b| (a.0.total_cmp(&b.0)).then_with(|| a.1.spec.id.cmp(&b.1.spec.id)));
        near.into_iter()
            .map(|(_, portal, other)| (portal, other))
            .collect()
    }
}

/// The crafts of `others` that a player only sees, by rising number. Those that can touch the own
/// craft first are none of them.
fn only_seen(others: &Others<'_>) -> Vec<Drawn> {
    let mut drawn: Vec<Drawn> = (others.list[others.touching..].iter())
        .map(|other| Drawn {
            id: other.id,
            is_far: other.apart > FAR_M,
        })
        .collect();
    drawn.sort_unstable_by_key(|craft| craft.id);
    drawn
}

fn length(way: [f32; 3]) -> f32 {
    dot(way, way).sqrt()
}

/// How far a craft can find another one at all, with what mods add to it.
fn reach_m(vehicles: &VehicleCatalog, senses: [Senses; 2], numbers: &SensorNumbers) -> f32 {
    vehicles.sensors().reach_m(senses, numbers) * vehicles.sensor_changes().reach()
}

fn leader_of(craft: &CraftState) -> Option<SimId> {
    craft.pilot?.wing.map(|wing| wing.leader)
}

fn craft_of(there: &Snapshot, id: SimId) -> Option<&CraftState> {
    let at = there.crafts.binary_search_by_key(&id, |(id, _)| *id).ok()?;
    Some(&there.crafts[at].1)
}

/// How far the farthest part of a craft is from its middle, in metres.
fn radius_of(vehicles: &VehicleCatalog, of: &CraftBody) -> Option<f32> {
    let (low, high) = vehicles.vehicle(of.class)?.bounds;
    let far = [0, 1, 2].map(|axis| fmax(-low[axis], high[axis]));
    Some(dot(far, far).sqrt())
}

/// The cells of one player while they are put together.
#[derive(Default)]
struct Set(Vec<CellInterest>);

impl Set {
    /// Adds `cell`, unless it is there already or there is no room for it.
    fn add(&mut self, cell: CellId, why: Why, eye: FramePos) {
        if self.0.len() < MAX_SEEN_CELLS && self.0.iter().all(|has| has.cell != cell) {
            self.0.push(CellInterest {
                cell,
                why,
                eye,
                always: Vec::new(),
                drawn: Vec::new(),
                by_sensors: false,
                waited_for: false,
            });
        }
    }

    /// The player sees the cell of `eye` from there. A pilot whose character is
    /// in the same cell as the craft sees it from the craft.
    fn see_from(&mut self, eye: FramePos) {
        for has in self.0.iter_mut().filter(|has| has.cell == eye.cell) {
            has.eye = eye;
        }
    }

    fn always(&mut self, cell: Option<CellId>, id: SimId) {
        let there = self.0.iter_mut().find(|has| Some(has.cell) == cell);
        if let Some(there) = there
            && there.always.len() < MAX_ALWAYS
            && !there.always.contains(&id)
        {
            there.always.push(id);
        }
    }
}

/// A length in metres as sim units.
fn units(metres: f32) -> f32 {
    metres / UNIT
}

/// `at` as a place of `cell`, or the cell's origin when the place is unknown.
/// The cell has no frame when it is not active yet.
fn eye(frames: &BTreeMap<CellId, CellFrame>, cell: CellId, at: Option<[f32; 3]>) -> FramePos {
    FramePos {
        cell,
        moved_steps: frames.get(&cell).map_or([0; 3], |frame| frame.moved_steps),
        at: at.unwrap_or([0.0; 3]),
    }
}
