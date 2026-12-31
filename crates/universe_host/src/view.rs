//! What a host needs to know of its universe after a tick, apart from the
//! snapshots. The worker thread reads it, because it has the universe.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use net::session::cells_msg::MAX_GATES;
use net::session::{places, ports};
use sim::interest::{AddedInterest, Doors, SeatInterest};
use sim::notice::Notice;
use sim::{
    BoundAreas, CellFrame, CellId, CellKind, CellWorld, Checkpoint, CraftAtPort, DeferredModEvent,
    FrameMotion, InGalaxy, InternId, Portal, Seat, SimId, Snapshot, Universe, frame_and_parents,
};

/// Whom a host asks about.
#[derive(Debug, Clone, Default)]
pub struct Asks {
    /// The seats with a player, by rising number.
    pub seats: Vec<Seat>,
    pub added: Arc<AddedInterest>,
    /// The cells of the players are wanted too. They are also read after every
    /// tick in which somebody went to another cell. With `AddedInterest::by_sensors` they are
    /// also read after every tick in which a new craft came.
    pub interest: bool,
    /// A copy of the universe is wanted, for a database.
    pub copy: bool,
}

/// A script sends players to another module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaving {
    /// Only the players in this cell go. None when all of them do.
    pub cell: Option<CellId>,
    pub module: String,
    pub waypoint: String,
    /// The seats that go, by rising number.
    pub movers: Vec<Seat>,
}

/// A universe after a tick.
#[derive(Debug, Clone, Default)]
pub struct UniverseView {
    /// The frames of the active cells.
    pub frames: BTreeMap<CellId, CellFrame>,
    /// The portals at rest (`Portal::at_rest`). It is the same list as before until a
    /// portal changes. Of a cell with more than [`MAX_GATES`] portals it has those that are
    /// closest to a player's character. The universe lets everybody through the others too.
    pub portals: Arc<[Portal]>,
    /// The active cells that the universe itself makes, stores and ends, each with
    /// the cell of the game that it is like (`Universe::living_cells`).
    pub living: BTreeMap<CellId, CellId>,
    /// Those of them that are like an area, because a ship took off from there. They are
    /// open space with the vehicles and the star systems of that area.
    pub over_areas: BTreeSet<CellId>,
    /// Those of them that are the room inside of a ship, each with the ship's record
    /// (`Universe::rooms`).
    pub rooms: BTreeMap<CellId, InternId>,
    /// The stored rooms, each with the ship's record and the cell of the game that it is like
    /// (`Universe::stored_rooms`). Players are told of a room before it is active again.
    pub stored_rooms: BTreeMap<CellId, (InternId, CellId)>,
    /// The areas that ships fly down to and that do not run (`Universe::wanted_sites`).
    ///
    /// Each has the name of its area ([`space_api::SiteDef::area`]).
    pub wanted_sites: Vec<(InternId, String)>,
    /// The modules that players wait for and that do not run (`Universe::wanted_modules`).
    pub wanted_modules: Vec<String>,
    /// The players who wait for `wanted_modules`. A module that only a ship needs for its inside
    /// has none.
    pub waiting: Vec<(String, Vec<Seat>)>,
    /// The ships that are on their way to a place of another universe of the server, each
    /// with the number of that universe (`Universe::bound_elsewhere`).
    pub departing: Vec<(SimId, u16)>,
    /// The ships with areas of the game inside that go to another universe of the server or
    /// charge their drive for it (`Universe::areas_bound_elsewhere`).
    pub bound_areas: Vec<BoundAreas>,
    /// The stored cells that are not in open space.
    pub stored_areas: BTreeSet<CellId>,
    /// The portals that each player's character can go through now.
    pub gates: BTreeMap<Seat, Vec<u32>>,
    /// Where the cells with a player's character are in the galaxy (`Universe::in_galaxy`). The
    /// room inside of a ship has the place of the cell in which the ship flies.
    /// They are read as often as the server tells them (`net::session::places::EVERY`).
    pub places: BTreeMap<CellId, InGalaxy>,
    /// The crafts at the ports of stations that lead into an area, for the players in each cell
    /// (`Universe::crafts_at_ports`). They are read as often as the server tells them
    /// (`net::session::ports::EVERY`).
    pub ports: BTreeMap<CellId, Vec<CraftAtPort>>,
    /// The cells of each player, when they were wanted.
    pub interest: Option<Vec<SeatInterest>>,
    /// The cells with the character of a seat, also of a seat without a player
    /// (`Universe::cells_with_characters`). When this is the room inside of a ship, the cell that
    /// the ship is in is one of them too. They are read with `interest`.
    pub inhabited: BTreeSet<CellId>,
    /// The seats with a player and without a character.
    pub without: Vec<Seat>,
    /// The seats with a player and with a character.
    pub seated: Vec<Seat>,
    /// Who holds the game, if anybody does.
    pub paused_by: Option<Seat>,
    /// The players whom the host has to bring to another module. There are none when the
    /// universe does that itself (`Universe::moves_players`).
    pub leaving: Vec<Leaving>,
    /// What the players of each cell are told of the tick.
    pub notices: Vec<(CellId, Seat, Notice)>,
    /// What happened in the tick, when the universe keeps its events
    /// (`Universe::keep_mod_events`).
    pub events: Vec<DeferredModEvent>,
    /// The copy, when it was wanted.
    pub copy: Option<Box<Checkpoint>>,
}

/// Where the cells with the characters of `seats` are in the galaxy, in a tick in which the
/// server tells it. The room inside of a ship is where the cell of the ship is.
fn places(
    universe: &Universe,
    snapshots: &BTreeMap<CellId, Arc<Snapshot>>,
    seats: &[Seat],
) -> BTreeMap<CellId, InGalaxy> {
    let is_told = |snapshot: &Arc<Snapshot>| snapshot.tick.is_multiple_of(places::EVERY);
    if !snapshots.values().next().is_some_and(is_told) {
        return BTreeMap::new();
    }
    let cells: BTreeSet<CellId> = (seats.iter())
        .filter_map(|seat| universe.seat_cell(*seat))
        .collect();
    // The room inside of a ship turns with it. The game knows how, so it is told the place of
    // the cell in which the ship flies. A ship can be inside of another one.
    let outside = |cell: CellId| cell_of_ship(universe, cell).unwrap_or(cell);
    (cells.into_iter())
        .filter_map(|cell| Some((cell, universe.in_galaxy(outside(cell))?)))
        .collect()
}

/// The cell in which the ship around `cell` is. `None` when `cell` is not inside of a ship.
fn cell_of_ship(universe: &Universe, cell: CellId) -> Option<CellId> {
    let mut above = frame_and_parents(universe.frames(), cell);
    above.find_map(|frame| match frame.motion {
        FrameMotion::Anchored { cell, .. } => Some(cell),
        FrameMotion::Fixed => None,
    })
}

/// The cells with the character of a seat, and those of the ships that these characters are in.
/// The room inside of a ship leads nowhere without the area that the ship stands in, and nobody
/// can sit down at the helm without the ship. So this area has to stay, also while nobody plays.
fn inhabited(universe: &mut Universe) -> BTreeSet<CellId> {
    let mut found = universe.cells_with_characters();
    let mut new: Vec<CellId> = found.iter().copied().collect();
    // A ship can be inside of another one.
    while let Some(cell) = new.pop() {
        new.extend(cell_of_ship(universe, cell).filter(|outside| found.insert(*outside)));
    }
    found
}

/// The numbers of the portals that the players are not told, because one of their cells has
/// more than [`MAX_GATES`]. Many ships with rooms can stand in one area, and each has a ramp.
/// The portals that are farthest from the characters of `seats` are left out. A character
/// counts on both sides of a portal, so whoever is in a ship knows the way out of it.
fn left_out(
    portals: &[Portal],
    snapshots: &BTreeMap<CellId, Arc<Snapshot>>,
    seats: &[Seat],
) -> BTreeSet<u32> {
    let mut left_out = BTreeSet::new();
    if portals.len() <= MAX_GATES {
        return left_out;
    }
    let far = |portal: &Portal| {
        let sides = [portal.spec.cell_a, portal.spec.cell_b].into_iter();
        let ways = sides.filter_map(|cell| Some((snapshots.get(&cell)?, portal.middle(cell)?)));
        let bodies = ways.flat_map(|(there, middle)| {
            let bodies = seats.iter().filter_map(|seat| there.body(*seat));
            bodies.filter_map(move |body| {
                let at = body.player.as_ref()?.origin;
                Some((0..3).map(|axis| (at[axis] - middle[axis]).powi(2)).sum())
            })
        });
        bodies.fold(f32::INFINITY, f32::min)
    };
    let mut of_cells: BTreeMap<CellId, Vec<(f32, u32)>> = BTreeMap::new();
    for portal in portals {
        let entry = (far(portal), portal.spec.id);
        for cell in [portal.spec.cell_a, portal.spec.cell_b] {
            of_cells.entry(cell).or_default().push(entry);
        }
    }
    for mut of_cell in of_cells.into_values() {
        of_cell.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        left_out.extend(of_cell.iter().skip(MAX_GATES).map(|(_, id)| *id));
    }
    left_out
}

/// Reads views, one after the other.
#[derive(Debug, Default)]
pub struct Viewer {
    portals: Arc<[Portal]>,
    /// The crafts of the last tick, when the players are sent only what their sensors know.
    crafts: BTreeSet<SimId>,
    /// What was hidden from each player at the last reading.
    hidden: Vec<Arc<BTreeSet<SimId>>>,
    /// The crafts that each player knew without sensors, and when that was, in the time of the
    /// universe (`SeatInterest::noticed`).
    noticed: BTreeMap<Seat, BTreeMap<SimId, u64>>,
}

/// For so many milliseconds a player still knows a craft that was in sight and that no sensors
/// have found.
const REMEMBERED_MS: u64 = 3_000;

impl Viewer {
    /// Reads `universe`, whose active cells have these `snapshots`, and takes
    /// the notices of its cells. `crossed` says whether somebody went to another
    /// cell in the last tick.
    pub fn look(
        &mut self,
        universe: &mut Universe,
        snapshots: &BTreeMap<CellId, Arc<Snapshot>>,
        crossed: bool,
        asks: &Asks,
    ) -> UniverseView {
        let mut notices = Vec::new();
        for cell in snapshots.keys() {
            let told = universe.cell_mut(*cell).map(CellWorld::take_notices);
            let told = told.into_iter().flatten();
            notices.extend(told.map(|(seat, notice)| (*cell, seat, notice)));
        }
        let wanted_sites = universe.wanted_sites().into_iter();
        let wanted_sites = wanted_sites
            .filter_map(|site| Some((site, universe.area_of_site(site)?)))
            .collect();
        let wanted_modules = universe.wanted_modules();
        let waiting = match universe.moves_players() {
            true => universe.module_transitions().iter(),
            false => [].iter(),
        };
        let waiting = waiting.map(|asked| (asked.module.clone(), universe.movers(asked)));
        let waiting = waiting.collect();
        let departing = universe.bound_elsewhere();
        let bound_areas = universe.areas_bound_elsewhere();
        let stored_areas = (universe.stashed_cells().iter())
            .filter(|(_, stored)| stored.frame.kind != CellKind::Space)
            .map(|(cell, _)| *cell)
            .collect();
        // The table names what a player may not know. A craft that is not in it yet would be sent
        // to everybody until the next one.
        let has_new = asks.added.by_sensors && self.finds_new_craft(snapshots);
        let interest = asks.interest || crossed || has_new;
        let inhabited = match interest {
            true => inhabited(universe),
            false => BTreeSet::new(),
        };
        let tells = |snapshot: &Arc<Snapshot>| snapshot.tick.is_multiple_of(ports::EVERY);
        let ports = match snapshots.values().next().is_some_and(tells) {
            true => universe.crafts_at_ports(),
            false => BTreeMap::new(),
        };
        let events = universe.take_mod_events();
        let copy = asks.copy.then(|| Box::new(universe.checkpoint()));
        let universe = &*universe;
        self.keep_portals(universe, snapshots, &asks.seats);
        let living = universe.living_cells();
        let is_area = |cell: &CellId| {
            let frame = universe.frames().get(cell);
            frame.is_some_and(|frame| frame.kind != CellKind::Space)
        };
        let now_ms = universe.campaign().clock.time_ms;
        let doors = Doors::of(universe).knowing(self.known_lately(now_ms));
        let read = |seat: &Seat| doors.interest(*seat, snapshots, &asks.added);
        let interest = interest.then(|| asks.seats.iter().map(read).collect());
        let gates = (asks.seats.iter())
            .map(|seat| (*seat, self.told(doors.gates(*seat, snapshots))))
            .collect();
        let interest = interest.map(|read| self.remember(now_ms, read));
        let has_character = |seat: &Seat| universe.seat_cell(*seat).is_some();
        let (seated, without) = asks.seats.iter().copied().partition(has_character);
        UniverseView {
            frames: (snapshots.keys())
                .filter_map(|cell| Some((*cell, *universe.frames().get(cell)?)))
                .collect(),
            portals: self.portals.clone(),
            over_areas: (living.iter())
                .filter(|(_, like)| is_area(like))
                .map(|(cell, _)| *cell)
                .collect(),
            rooms: universe.rooms(),
            stored_rooms: universe.stored_rooms(),
            living,
            wanted_sites,
            wanted_modules,
            waiting,
            departing,
            bound_areas,
            stored_areas,
            gates,
            places: places(universe, snapshots, &asks.seats),
            ports,
            interest,
            inhabited,
            without,
            seated,
            paused_by: universe.campaign().paused_by,
            leaving: (universe.module_transitions().iter())
                .filter(|_| !universe.moves_players())
                .map(|transition| Leaving {
                    cell: transition.cell,
                    module: transition.module.clone(),
                    waypoint: transition.waypoint.clone(),
                    movers: universe.movers(transition),
                })
                .collect(),
            notices,
            events,
            copy,
        }
    }

    /// Those of `gates` whose portals the players know.
    fn told(&self, mut gates: Vec<u32>) -> Vec<u32> {
        gates.retain(|gate| self.portals.iter().any(|portal| portal.spec.id == *gate));
        gates
    }

    /// The crafts that each player knew without sensors a moment ago.
    fn known_lately(&mut self, now_ms: u64) -> BTreeMap<Seat, BTreeSet<SimId>> {
        for crafts in self.noticed.values_mut() {
            crafts.retain(|_, at_ms| now_ms.saturating_sub(*at_ms) <= REMEMBERED_MS);
        }
        self.noticed.retain(|_, crafts| !crafts.is_empty());
        let of_seat = |(seat, crafts): (&Seat, &BTreeMap<SimId, u64>)| {
            (*seat, crafts.keys().copied().collect())
        };
        self.noticed.iter().map(of_seat).collect()
    }

    /// Keeps what the next readings need of this one. Players who may not know of the same
    /// entities get the same list of them, so the server leaves these out only once.
    fn remember(&mut self, now_ms: u64, mut read: Vec<SeatInterest>) -> Vec<SeatInterest> {
        let mut lists: Vec<Arc<BTreeSet<SimId>>> = Vec::new();
        for of_seat in &mut read {
            for list in [&mut of_seat.hidden, &mut of_seat.sealed] {
                match lists.iter().find(|known| *known == list) {
                    Some(known) => *list = known.clone(),
                    None => lists.push(list.clone()),
                }
            }
            if !of_seat.noticed.is_empty() {
                let noticed = self.noticed.entry(of_seat.seat).or_default();
                noticed.extend(of_seat.noticed.iter().map(|id| (*id, now_ms)));
            }
        }
        let hidden = read.iter().map(|of_seat| of_seat.hidden.clone());
        self.hidden = hidden.collect();
        self.hidden.dedup_by(|a, b| Arc::ptr_eq(a, b));
        read
    }

    /// Whether a craft, or somebody in a seat of one, is there that was not there in the last
    /// tick. A new missile counts only when somebody does not know the craft that fired it.
    fn finds_new_craft(&mut self, snapshots: &BTreeMap<CellId, Arc<Snapshot>>) -> bool {
        let crafts = snapshots.values().flat_map(|there| &there.crafts);
        let crafts = crafts.filter(|(_, craft)| {
            let missile = craft.missile.as_ref();
            let is_unknown = |id: SimId| self.hidden.iter().any(|hidden| hidden.contains(&id));
            missile.is_none_or(|missile| is_unknown(missile.shooter))
        });
        let now: BTreeSet<SimId> = crafts.map(|(id, _)| *id).collect();
        let has_new = !now.is_subset(&self.crafts);
        self.crafts = now;
        has_new
    }

    /// Makes the list of portals again if one of them changed.
    fn keep_portals(
        &mut self,
        universe: &Universe,
        snapshots: &BTreeMap<CellId, Arc<Snapshot>>,
        seats: &[Seat],
    ) {
        let frames = universe.frames();
        let left_out = left_out(universe.portals(), snapshots, seats);
        // A portal of a cell without a frame leads nowhere yet.
        let at_rest = || {
            (universe.portals().iter())
                .filter(|portal| !left_out.contains(&portal.spec.id))
                .filter_map(|portal| portal.at_rest(frames))
        };
        if !at_rest().eq(self.portals.iter().cloned()) {
            self.portals = at_rest().collect();
        }
    }
}
