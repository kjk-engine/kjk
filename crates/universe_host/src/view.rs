//! What a host needs to know of its universe after a tick, apart from the
//! snapshots. The worker thread reads it, because it has the universe.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use net::session::places;
use sim::interest::{AddedInterest, Doors, SeatInterest};
use sim::notice::Notice;
use sim::{
    CellFrame, CellId, CellKind, CellWorld, Checkpoint, DeferredModEvent, FrameMotion, InGalaxy,
    InternId, Portal, Seat, SimId, Snapshot, Universe, frame_and_parents,
};

/// Whom a host asks about.
#[derive(Debug, Clone, Default)]
pub struct Asks {
    /// The seats with a player, by rising number.
    pub seats: Vec<Seat>,
    pub added: Arc<AddedInterest>,
    /// The cells of the players are wanted too. They are also read after every
    /// tick in which somebody went to another cell.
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
    /// Every portal at rest (`Portal::at_rest`). It is the same list as before
    /// until a portal changes.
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
    /// The areas that ships fly down to and that do not run (`Universe::wanted_sites`).
    ///
    /// Each has the name of its area ([`space_api::SiteDef::area`]).
    pub wanted_sites: Vec<(InternId, String)>,
    /// The modules that players wait for and that do not run (`Universe::wanted_modules`).
    pub wanted_modules: Vec<String>,
    /// The ships that are on their way to a place of another universe of the server, each
    /// with the number of that universe (`Universe::bound_elsewhere`).
    pub departing: Vec<(SimId, u16)>,
    /// The portals that each player's character can go through now.
    pub gates: BTreeMap<Seat, Vec<u32>>,
    /// Where the cells with a player's character are in the galaxy (`Universe::in_galaxy`). The
    /// room inside of a ship has the place of the cell in which the ship flies.
    /// They are read as often as the server tells them (`net::session::places::EVERY`).
    pub places: BTreeMap<CellId, InGalaxy>,
    /// The cells of each player, when they were wanted.
    pub interest: Option<Vec<SeatInterest>>,
    /// The cells with the character of a seat, also of a seat without a player
    /// (`Universe::cells_with_characters`). They are read with `interest`.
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
    let outside = |cell: CellId| {
        let mut above = frame_and_parents(universe.frames(), cell);
        let ship = above.find_map(|frame| match frame.motion {
            FrameMotion::Anchored { cell, .. } => Some(cell),
            FrameMotion::Fixed => None,
        });
        ship.unwrap_or(cell)
    };
    (cells.into_iter())
        .filter_map(|cell| Some((cell, universe.in_galaxy(outside(cell))?)))
        .collect()
}

/// Reads views, one after the other.
#[derive(Debug, Default)]
pub struct Viewer {
    portals: Arc<[Portal]>,
}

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
        let departing = universe.bound_elsewhere();
        let interest = asks.interest || crossed;
        let inhabited = match interest {
            true => universe.cells_with_characters(),
            false => BTreeSet::new(),
        };
        let events = universe.take_mod_events();
        let copy = asks.copy.then(|| Box::new(universe.checkpoint()));
        let universe = &*universe;
        self.keep_portals(universe);
        let living = universe.living_cells();
        let is_area = |cell: &CellId| {
            let frame = universe.frames().get(cell);
            frame.is_some_and(|frame| frame.kind != CellKind::Space)
        };
        let doors = Doors::of(universe);
        let of_seat = |seat: &Seat| doors.interest(*seat, snapshots, &asks.added);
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
            living,
            wanted_sites,
            wanted_modules,
            departing,
            gates: (asks.seats.iter())
                .map(|seat| (*seat, doors.gates(*seat, snapshots)))
                .collect(),
            places: places(universe, snapshots, &asks.seats),
            interest: interest.then(|| asks.seats.iter().map(of_seat).collect()),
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

    /// Makes the list of portals again if one of them changed.
    fn keep_portals(&mut self, universe: &Universe) {
        let frames = universe.frames();
        // A portal of a cell without a frame leads nowhere yet.
        let at_rest = || (universe.portals().iter()).filter_map(|portal| portal.at_rest(frames));
        if !at_rest().eq(self.portals.iter().cloned()) {
            self.portals = at_rest().collect();
        }
    }
}
