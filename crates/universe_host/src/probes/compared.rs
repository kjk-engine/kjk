//! What a client rebuilt, compared with the worlds that the host stepped.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use net::codec::{CellRebuilt, CellState};
use net::session::cells_client::Past;
use sim::{CellId, Seat, SimId, Snapshot};

/// The worlds of one cell on the host.
#[derive(Default)]
pub struct World {
    pub past: Past,
    pub state: Option<CellState>,
    pub newest: Option<Arc<Snapshot>>,
}

/// The snapshots that a client rebuilt, and what was wrong in them.
pub struct Compared {
    /// What the player may not know of.
    pub hidden: BTreeSet<SimId>,
    /// One of so many snapshots is compared.
    every: u32,
    made: u32,
    pub compared: u32,
    /// In how many of them the change of a row waited, and the most ticks that
    /// a row was old.
    pub waited: u32,
    pub oldest: u64,
    pub faults: BTreeMap<String, u32>,
    /// The cells whose snapshots the client was sent.
    pub sent_cells: BTreeSet<CellId>,
}

impl Compared {
    pub fn new(every: u32) -> Compared {
        Compared {
            hidden: BTreeSet::new(),
            every,
            made: 0,
            compared: 0,
            waited: 0,
            oldest: 0,
            faults: BTreeMap::new(),
            sent_cells: BTreeSet::new(),
        }
    }

    pub fn fault(&mut self, what: &str) {
        *self.faults.entry(what.into()).or_default() += 1;
    }

    /// Compares a snapshot of `cell` with the host's world. `made` is None when
    /// the client does not have it any more. `classic` is the tick of the
    /// client's last snapshot in the classic form, and `seat` is its seat.
    pub fn look(
        &mut self,
        seat: Option<Seat>,
        cell: CellId,
        made: Option<&CellRebuilt>,
        past: &BTreeMap<CellId, World>,
        classic: Option<u64>,
    ) {
        self.sent_cells.insert(cell);
        let (Some(made), Some(world)) = (made, past.get(&cell)) else {
            return;
        };
        self.made += 1;
        if !self.made.is_multiple_of(self.every) {
            return;
        }
        self.compared += 1;
        let tick = made.state.tick;
        let since = (0..made.state.parts.entities.len()).map(|at| made.state.since(at));
        let age = tick - since.min().unwrap_or(tick);
        self.waited += u32::from(age > 0);
        self.oldest = self.oldest.max(age);
        // In the classic form a session with more than 4 seats does not say
        // which rows are old.
        let from = match world.newest.as_ref() {
            Some(newest) if newest.seats() > 4 => classic.map_or(0, |last| last + 1),
            _ => 0,
        };
        let hidden = &self.hidden;
        for what in world
            .past
            .faults(made, from, seat, |id| hidden.contains(&id))
        {
            self.fault(what);
        }
        if self.names_hidden(&made.snapshot) {
            self.fault("a hidden entity in the rest of a snapshot");
        }
    }

    /// Looks for hidden entities in a snapshot of the classic form.
    pub fn look_classic(&mut self, newest: &Snapshot) {
        self.compared += 1;
        if self.names_hidden(newest) {
            self.fault("a hidden entity in a snapshot of the classic form");
        }
    }

    /// Whether a hidden entity has a row in `snapshot`, or is named beside the
    /// rows. The rows of others can name it, for example as the one who struck
    /// them.
    fn names_hidden(&self, snapshot: &Snapshot) -> bool {
        if self.hidden.is_empty() {
            return false;
        }
        let mut rest = snapshot.clone();
        let mut rows = std::mem::take(&mut rest.entities).into_iter();
        if rows.any(|row| self.hidden.contains(&row.id)) {
            return true;
        }
        let text = format!("{rest:?}");
        self.hidden
            .iter()
            .any(|id| text.contains(&format!("{id:?}")))
    }
}
