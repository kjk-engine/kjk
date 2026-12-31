//! Which cells of a universe each player is sent, and from which place the
//! player sees each of them.
//!
//! A host asks between two ticks. The answer is read from the universe and
//! changes nothing in it, so it is in no hash, no save and no recording.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collision::UNIT;
use sim_core::math::{dot, fmax, sub};
use sim_core::universe::{CellFrame, CellKind, FramePos, Portal};
use sim_core::{CellId, SimId};
use sim_world::contacts::{ContactLevel, MAX_CONTACTS};
use sim_world::craft::{AttachSlot, CraftBody, CraftState};
use vehicle_api::VehicleCatalog;

use crate::Instances;
use crate::anchor;
pub use crate::anchor::{Moving, moving_with};
use crate::input::Seat;
use crate::snapshot::{EntityState, Snapshot};
use crate::universe::Universe;
pub use crate::universe_band::goes_through;
use crate::universe_band::{Band, Combatant, Place, leads_on};
pub use crate::universe_near::near;
pub use crate::universe_ports::way_with_room;
pub use crate::universe_traveller::take_through;
use crate::universe_waits::with_locked;

/// The most cells that one player is sent.
pub const MAX_SEEN_CELLS: usize = 4;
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
    /// In space, a player is sent only what the sensors of the own craft know. A craft that they
    /// have not found is hidden from the player, with everybody in its seats, and the goods of a
    /// craft are hidden until they have scanned it. The player always knows the own squad. The
    /// sensors know nothing of another cell, and a player without a craft has none. Then only the
    /// crafts that are close enough to see are sent, without their goods.
    pub by_sensors: bool,
}

/// The crafts of one cell that are not joined to the player's own one and that nobody named.
struct Others<'a> {
    /// How far each of them is from touching the own craft within `TOUCH_S`, and how far away it
    /// is. The first ones can touch it first.
    list: Vec<(f32, SimId, f32)>,
    /// How many of them can touch it, at most `MOST_TOUCHING`.
    touching: usize,
    there: &'a Snapshot,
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
        }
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
        for has in &mut set.0 {
            has.drawn = self.only_seen(has, craft, snapshots);
        }
        let mut hidden = (added.hidden.get(&seat)).map_or_else(Arc::default, Arc::clone);
        if own.is_some_and(|own| hidden.contains(&own)) {
            Arc::make_mut(&mut hidden).retain(|id| Some(*id) != own);
        }
        let mut sealed = BTreeSet::new();
        if added.by_sensors {
            let waits_in = wished.and_then(|craft| self.universe.entity_cell(craft));
            for has in &mut set.0 {
                // Without a place, `eye` is only the middle of the cell.
                let is_placed = has.why == Why::Portal
                    || waits_in == Some(has.cell)
                    || own.is_some() && from.seen_from(frames, has.cell).is_some();
                let (unknown, goods) = self.not_known(has, own, (craft, is_placed), snapshots);
                has.drawn.retain(|other| !unknown.contains(&other.id));
                if !unknown.is_empty() {
                    Arc::make_mut(&mut hidden).extend(unknown);
                }
                sealed.extend(goods);
            }
        }
        SeatInterest {
            seat,
            body: own,
            cells: set.0,
            hidden,
            sealed: Arc::new(sealed),
        }
    }

    /// What the sensors of the craft `own` do not know of the cell `has`: the crafts that they
    /// have not found, with everybody in their seats, and the crafts whose goods they have not
    /// scanned. The player sees a craft close by without sensors, and always knows a missile, a
    /// craft that is about to touch the own one, a craft of the own squad, and a craft with
    /// somebody of the group of the character `who`. The player's computer also steers by the order
    /// to the helm, so the player knows the craft of that order. Its goods can still be hidden.
    /// When `own` is not in this cell, no sensors know anything of it. `is_placed` says whether the
    /// eye of `has` is where the player is.
    ///
    /// The list of the sensors has room for `MAX_CONTACTS` crafts, the nearest ones. When it is
    /// full, nobody knows whether they have found a craft behind the farthest one in the list, and
    /// the player is sent it.
    fn not_known(
        &self,
        has: &CellInterest,
        who: Option<SimId>,
        (own, is_placed): (Option<SimId>, bool),
        snapshots: &Snapshots,
    ) -> (BTreeSet<SimId>, BTreeSet<SimId>) {
        let (mut unknown, mut goods) = (BTreeSet::new(), BTreeSet::new());
        // The squad and the order of the own craft are known in every cell.
        let flies_in = own.and_then(|own| self.universe.entity_cell(own));
        let ship = (own.zip(flies_in)).and_then(|(own, cell)| craft_of(snapshots.get(&cell)?, own));
        let leader = |craft: &CraftState| craft.pilot?.wing.map(|wing| wing.leader);
        let of_own = ship.and_then(leader).or(own);
        let steers_by = ship.and_then(|ship| ship.helm?.target());
        let own = own.filter(|_| flies_in == Some(has.cell));
        let (Some(others), Some(world)) = (
            self.others(has, own, snapshots),
            self.universe.cell(has.cell),
        ) else {
            return (unknown, goods);
        };
        let vehicles = world.sim().level().vehicles();
        let there = others.there;
        let factions = &self.universe.campaign().scripts.mods.factions;
        let group = who.map_or(0, |who| factions.group(who.0));
        // A character in a seat is in the list of the crafts too, but it has no body there.
        let mut aboard: BTreeMap<SimId, Vec<SimId>> = BTreeMap::new();
        for (id, one) in there.crafts.iter().filter(|(_, one)| one.body.is_none()) {
            if let Some(on) = one.attached {
                aboard.entry(on.parent).or_default().push(*id);
            }
        }
        let found = own.map_or(&[][..], |own| there.contacts.of(own));
        let is_found = |id: SimId| found.iter().any(|contact| contact.craft == id);
        let farthest = match found.len() < MAX_CONTACTS {
            true => f32::INFINITY,
            false => (others.list.iter())
                .filter(|(_, id, _)| is_found(*id))
                .map(|(.., apart)| *apart)
                .fold(0.0, fmax),
        };
        let is_scanned = |id: SimId| {
            let contact = own.and_then(|own| there.contacts.between(own, id));
            contact.is_some_and(|contact| contact.level == ContactLevel::Scanned)
        };
        let is_known = |id: SimId, craft: &CraftState, crew: &[SimId]| {
            let is_in_squad = of_own.is_some() && [Some(id), leader(craft)].contains(&of_own);
            craft.missile.is_some()
                || is_in_squad
                || group != 0 && crew.iter().any(|id| factions.group(id.0) == group)
        };
        let crew_of = |id: &SimId| aboard.get(id).map_or(&[][..], Vec::as_slice);
        // The player sees a craft that is joined to the own one or that a gunner aims at. The
        // sensors still have to scan its goods.
        let listed: BTreeSet<SimId> = others.list.iter().map(|(_, id, _)| *id).collect();
        for (id, craft) in there.crafts.iter().filter(|(_, one)| one.body.is_some()) {
            let is_named = Some(*id) != own && !listed.contains(id);
            let is_known = || is_scanned(*id) || is_known(*id, craft, crew_of(id));
            if is_named && craft.has_goods() && !is_known() {
                goods.insert(*id);
            }
        }
        for (at, (_, id, apart)) in others.list.iter().enumerate() {
            let Some(craft) = craft_of(there, *id) else {
                continue;
            };
            let crew = crew_of(id);
            if is_known(*id, craft, crew) {
                continue;
            }
            let radius = (craft.body.as_ref())
                .and_then(|body| radius_of(vehicles, body))
                .unwrap_or(0.0);
            let is_seen = at < others.touching
                || is_placed && *apart <= radius * SEEN_RADII
                || *apart > farthest
                || steers_by == Some(*id);
            if !is_found(*id) && !is_seen {
                unknown.insert(*id);
                unknown.extend(crew);
            } else if !is_scanned(*id) && craft.has_goods() {
                goods.insert(*id);
            }
        }
        (unknown, goods)
    }

    /// The crafts of a cell in space that a player only sees, whose own craft is `own`. The own
    /// craft is none of them, nor what it is joined to, what its crew aims at, what `always`
    /// names, nor the `MOST_TOUCHING` crafts that can touch it first.
    fn only_seen(
        &self,
        has: &CellInterest,
        own: Option<SimId>,
        snapshots: &Snapshots,
    ) -> Vec<Drawn> {
        let few = |there: &Arc<Snapshot>| there.crafts.len() <= MOST_TOUCHING;
        if snapshots.get(&has.cell).is_none_or(few) {
            return Vec::new();
        }
        let Some(others) = self.others(has, own, snapshots) else {
            return Vec::new();
        };
        let mut drawn: Vec<Drawn> = (others.list[others.touching..].iter())
            .map(|(_, id, apart)| Drawn {
                id: *id,
                is_far: *apart > FAR_M,
            })
            .collect();
        drawn.sort_unstable_by_key(|craft| craft.id);
        drawn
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
        let mut others: Vec<(f32, SimId, f32)> = Vec::new();
        for (id, craft) in &there.crafts {
            let Some(other) = &craft.body else { continue };
            let is_joined = craft.attached.is_some_and(|on| Some(on.parent) == own)
                || craft.tow.is_some_and(|tow| Some(tow.craft) == own)
                || own.is_some() && other.contact.craft() == own
                || (craft.missile.as_ref()).is_some_and(|missile| {
                    own.is_some() && (missile.target == own || Some(missile.shooter) == own)
                });
            if is_joined || exact.contains(id) {
                continue;
            }
            let way = sub(other.body.pos.metres_f32(), at);
            let apart = dot(way, way).sqrt();
            let speed = sub(other.body.vel, velocity);
            let comes = dot(speed, speed).sqrt() * TOUCH_S;
            let gap = apart - own_radius - radius(other).unwrap_or(0.0) - comes;
            others.push((gap, *id, apart));
        }
        others.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let touching = (others.iter().take(MOST_TOUCHING))
            .take_while(|(gap, ..)| body.is_some() && *gap <= 0.0)
            .count();
        Some(Others {
            list: others,
            touching,
            there,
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
