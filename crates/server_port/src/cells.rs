//! Which areas of a world with ports run. The first area, where the players begin, always runs.
//! The other ports only run while somebody is there or flies down to them.

use std::collections::{BTreeMap, BTreeSet};

use net::session::cells_msg::CellPlace;
use net::session::server::CellAbout;
use sim::combat::Sheet;
use sim::{CellFrame, CellId, Level, NewCharacter, Seat, WorldConfig};
use sim_core::InternId;
use universe_host::host::{CellChange, Cells, NewCell, Used};

/// The cell of the area where the players begin. The ports of the planets have the numbers after
/// it. The universe makes the cells in space.
pub const FIRST: CellId = CellId(0);
/// The ports are so far apart in the coordinates of the universe, in millimetres.
const PORTS_APART_MM: i64 = 100_000_000;
/// A port in which nobody is ends after so many ticks.
const UNUSED: u64 = 1_250;
/// A port that could not run is tried again after so many ticks.
const TRIES_AFTER: u64 = 125;

/// The cells of a world with ports, for its host.
pub struct PortCells<B> {
    /// The name of the first area.
    first: String,
    /// Where the player in a seat begins in the first area, in which direction the character
    /// looks, and what it is.
    begins: B,
    /// The ports of the other planets, each with the record of its landing places.
    others: BTreeMap<CellId, (InternId, Level)>,
    /// Ships fly down to these.
    wanted: BTreeSet<CellId>,
    /// Since when nobody is in a port that runs.
    unused: BTreeMap<CellId, u64>,
    /// When a port could not run.
    failed: BTreeMap<CellId, u64>,
    tick: u64,
}

/// The port with the number `cell` in a world whose other ports are `others`. The first area is
/// not one of them.
pub fn other(others: &[(InternId, Level)], cell: CellId) -> Option<&(InternId, Level)> {
    others.get((cell.0 as usize).checked_sub(1)?)
}

impl<B> PortCells<B>
where
    B: Fn(Seat) -> ([f32; 3], f32, Sheet) + Send,
{
    /// The cells of a world whose players begin in the area `first`. `others` are the ports of
    /// all planets with the records of their landing places. The first area can be one of them.
    pub fn new(first: &str, others: &[(InternId, Level)], begins: B) -> Self {
        let others = (1..).map(CellId).zip(others.iter().cloned());
        Self {
            first: first.to_string(),
            begins,
            others: others
                .filter(|(_, (_, level))| level.name() != first)
                .collect(),
            wanted: BTreeSet::new(),
            unused: BTreeMap::new(),
            failed: BTreeMap::new(),
            tick: 0,
        }
    }
}

impl<B> PortCells<B> {
    fn new_cell(&self, cell: CellId) -> Option<CellChange> {
        let (_, level) = self.others.get(&cell)?;
        Some(CellChange::Activate(Box::new(NewCell {
            cell,
            frame: CellFrame::at_mm(cell, [i64::from(cell.0) * PORTS_APART_MM, 0, 0]),
            level: level.clone(),
            config: WorldConfig::one_seat(),
            digest: level.id().digest,
        })))
    }
}

impl<B> Cells for PortCells<B>
where
    B: Fn(Seat) -> ([f32; 3], f32, Sheet) + Send,
{
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        let other = self.others.get(&cell);
        let name = other.map_or(self.first.as_str(), |(_, level)| level.name());
        Some(CellAbout {
            place: CellPlace::Record(name.to_string()),
            level: None,
        })
    }

    fn choose(
        &mut self,
        tick: u64,
        used: &BTreeMap<CellId, Used>,
        active: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        self.tick = tick;
        let mut needed = std::mem::take(&mut self.wanted);
        needed.extend(used.keys().filter(|cell| self.others.contains_key(cell)));
        (self.failed).retain(|_, failed| tick - *failed < TRIES_AFTER);
        let new = needed.difference(active);
        let new = new.filter(|cell| !self.failed.contains_key(cell));
        let mut changes: Vec<CellChange> = new.filter_map(|cell| self.new_cell(*cell)).collect();
        (self.unused).retain(|cell, _| active.contains(cell) && !needed.contains(cell));
        for cell in active.difference(&needed) {
            if !self.others.contains_key(cell) {
                continue;
            }
            let since = *self.unused.entry(*cell).or_insert(tick);
            if tick - since >= UNUSED {
                changes.push(CellChange::Store(*cell));
            }
        }
        changes
    }

    fn sites_wanted(&mut self, sites: &[(InternId, String)]) {
        let wanted = self
            .others
            .iter()
            .filter(|(_, (site, _))| sites.iter().any(|(wanted, _)| wanted == site));
        self.wanted = wanted.map(|(cell, _)| *cell).collect();
    }

    fn new_character(&mut self, seat: Seat, active: &BTreeSet<CellId>) -> Option<NewCharacter> {
        let (at, yaw, sheet) = active.contains(&FIRST).then(|| (self.begins)(seat))?;
        Some(NewCharacter {
            cell: FIRST,
            at,
            yaw,
            sheet,
        })
    }

    // The host says it too (`HostEvent::Failed`).
    fn failed(&mut self, cell: CellId, _: &str) {
        self.failed.insert(cell, self.tick);
    }
}
