//! What a host needs to know of its universe after a tick, apart from the
//! snapshots. The worker thread reads it, because it has the universe.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sim::interest::{AddedInterest, Doors, SeatInterest};
use sim::notice::Notice;
use sim::{CellFrame, CellId, CellWorld, Portal, Seat, Snapshot, Universe};

/// Whom a host asks about.
#[derive(Debug, Clone, Default)]
pub struct Asks {
    /// The seats with a player, by rising number.
    pub seats: Vec<Seat>,
    pub added: Arc<AddedInterest>,
    /// The cells of the players are wanted too. They are also read after every
    /// tick in which somebody went to another cell.
    pub interest: bool,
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
    /// The portals that each player's character can go through now.
    pub gates: BTreeMap<Seat, Vec<u32>>,
    /// The cells of each player, when they were wanted.
    pub interest: Option<Vec<SeatInterest>>,
    /// The cells with the character of a seat, also of a seat without a player
    /// (`Universe::cells_with_characters`). They are read with `interest`.
    pub inhabited: BTreeSet<CellId>,
    /// Who holds the game, if anybody does.
    pub paused_by: Option<Seat>,
    pub leaving: Vec<Leaving>,
    /// What the players of each cell are told of the tick.
    pub notices: Vec<(CellId, Seat, Notice)>,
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
        let interest = asks.interest || crossed;
        let inhabited = match interest {
            true => universe.cells_with_characters(),
            false => BTreeSet::new(),
        };
        let universe = &*universe;
        self.keep_portals(universe);
        let doors = Doors::of(universe);
        let of_seat = |seat: &Seat| doors.interest(*seat, snapshots, &asks.added);
        UniverseView {
            frames: (snapshots.keys())
                .filter_map(|cell| Some((*cell, *universe.frames().get(cell)?)))
                .collect(),
            portals: self.portals.clone(),
            gates: (asks.seats.iter())
                .map(|seat| (*seat, doors.gates(*seat, snapshots)))
                .collect(),
            interest: interest.then(|| asks.seats.iter().map(of_seat).collect()),
            inhabited,
            paused_by: universe.campaign().paused_by,
            leaving: (universe.module_transitions().iter())
                .map(|transition| Leaving {
                    cell: transition.cell,
                    module: transition.module.clone(),
                    waypoint: transition.waypoint.clone(),
                    movers: universe.movers(transition),
                })
                .collect(),
            notices,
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
