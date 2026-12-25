//! Entities that go from one cell to another, in a session with several
//! active cells.
//!
//! The snapshots of two cells can be lost one without the other. A client that
//! has only one of them sees an entity in both cells, or in none. The host
//! therefore lists the crossings that a client has not confirmed
//! (`CrossingList`), and every datagram has the oldest of them. The client
//! remembers them (`ClientCrossings`) and draws each entity once (`drawn`).
//!
//! - The client applies a crossing at tick `c` once it has snapshots of both
//!   cells from `c` on, and after the entity's crossings before it. When a
//!   cell has left the player's set, it does not wait for that cell.
//! - Until then the entity stays where the first cell had it last. Its row in
//!   the other cell is not used.
//! - After that the entity is in the first cell before `c` and in the other
//!   one from `c` on.
//! - An entity without a listed crossing can be in the snapshots of two cells
//!   when the list is too long for a datagram. It is then drawn from the newer
//!   snapshot, and with equal ticks in the cell that did not have it before.
//! - A snapshot can have an entity in an older state than the client has seen
//!   (`codec::CellState::waiting`). The entity is always drawn from the newest
//!   state seen (`codec::CellRebuilt::newest`), so it never goes back.

use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;

use sim::{CellId, SimId};

use super::cells_msg::{CROSSING_BYTES, Crossing, CrossingRun, MAX_CROSSINGS};
use crate::codec::{ClientRing, Held};
use crate::wire::varint_len;

/// The most crossings that a host lists for one client, and that a client
/// remembers. The oldest are left out beyond it.
pub const MAX_LISTED: usize = 1024;

/// The crossings that one client has not confirmed. They are numbered from 1
/// on for each connection.
#[derive(Debug, Default)]
pub struct CrossingList {
    /// Crossings that are not listed any more. The next number is one more
    /// than these and the listed ones.
    before: u64,
    listed: VecDeque<Crossing>,
}

impl CrossingList {
    /// Lists a crossing of the newest step. `seen` says whether the client
    /// has loaded a cell and may see the entity there. When that is true for
    /// only one of the two cells, nothing is listed: the entity appears or
    /// disappears with its row.
    pub fn add(&mut self, crossing: Crossing, seen: impl Fn(CellId) -> bool) {
        if !seen(crossing.source) || !seen(crossing.target) {
            return;
        }
        if self.listed.len() == MAX_LISTED {
            self.listed.pop_front();
            self.before += 1;
        }
        self.listed.push_back(crossing);
    }

    /// The client applied every crossing up to `number`.
    pub fn confirm(&mut self, number: u64) {
        while self.before < number && self.listed.pop_front().is_some() {
            self.before += 1;
        }
    }

    /// The listed crossings up to `tick`, the oldest first. The rows of their
    /// entities are always sent (`cells_rows::Wish::Always`).
    ///
    /// The host can have stepped on since the snapshot that it sends, so the
    /// list can have later crossings. The client must not know them yet. The
    /// snapshots of the datagram show the entity where it was before them.
    pub fn listed(&self, tick: u64) -> impl Iterator<Item = &Crossing> {
        (self.listed.iter()).take_while(move |crossing| crossing.tick <= tick)
    }

    /// The oldest crossings up to `tick`, as many as a datagram of `tick` can
    /// have.
    pub fn run(&self, tick: u64) -> CrossingRun {
        let first = self.before + 1;
        let mut bytes = Vec::new();
        let head = varint_len(first);
        let entries: Vec<Crossing> = (self.listed(tick).take(MAX_CROSSINGS))
            .take_while(|crossing| {
                crossing.put(tick, &mut bytes);
                head + bytes.len() <= CROSSING_BYTES
            })
            .copied()
            .collect();
        match entries.is_empty() {
            true => CrossingRun::default(),
            false => CrossingRun { first, entries },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// The snapshots of one of the cells are too old.
    Waits,
    Applied,
    /// The snapshots alone show where the entity is.
    Done,
}

/// The cells of the player's set with the snapshots that the client has.
pub type Cells<'a, R> = [(CellId, &'a ClientRing<R>)];

fn ring<'a, R>(cells: &Cells<'a, R>, cell: CellId) -> Option<&'a ClientRing<R>> {
    (cells.iter().find(|(id, _)| *id == cell)).map(|(_, ring)| *ring)
}

/// The crossings that a client was told, by their numbers.
#[derive(Debug, Default)]
pub struct ClientCrossings {
    /// Every crossing up to this number is applied.
    confirmed: u64,
    /// The host lists no crossing up to this number any more.
    gone: u64,
    known: BTreeMap<u64, (Crossing, Step)>,
}

impl ClientCrossings {
    /// Remembers what a datagram listed.
    pub fn receive(&mut self, run: &CrossingRun) {
        for (number, crossing) in (run.first..).zip(&run.entries) {
            if number > self.confirmed {
                (self.known.entry(number)).or_insert((*crossing, Step::Waits));
            }
        }
        self.gone = self.gone.max(run.first.saturating_sub(1));
        while self.known.len() > MAX_LISTED
            && let Some((number, _)) = self.known.pop_first()
        {
            self.gone = self.gone.max(number);
        }
    }

    /// Applies what the snapshots in `cells` allow, after new ones came in or
    /// a cell left the set. `drawn` is the oldest tick that is still drawn.
    pub fn advance<R: Held>(&mut self, cells: &Cells<'_, R>, drawn: u64) {
        // For each entity whether a crossing waits, and the last crossing.
        let mut last: BTreeMap<SimId, (bool, u64)> = BTreeMap::new();
        for (crossing, step) in self.known.values_mut() {
            let entity = (last.entry(crossing.entity)).or_insert((false, crossing.tick));
            let reached = |cell| {
                ring(cells, cell).is_none_or(|ring| {
                    (ring.newest()).is_some_and(|newest| newest.tick() >= crossing.tick)
                })
            };
            if *step == Step::Waits {
                match !entity.0 && reached(crossing.source) && reached(crossing.target) {
                    true => *step = Step::Applied,
                    false => entity.0 = true,
                }
            }
            entity.1 = crossing.tick;
        }
        // An entity's crossings are done together, when the tick that is
        // drawn has passed a snapshot from after the last one in every cell.
        for (crossing, _) in self.known.values() {
            if let Some((waits, tick)) = last.get_mut(&crossing.entity) {
                *waits |= [crossing.source, crossing.target].iter().any(|cell| {
                    ring(cells, *cell).is_some_and(|ring| {
                        (ring.around(drawn).0).is_none_or(|held| held.tick() < *tick)
                    })
                });
            }
        }
        for (crossing, step) in self.known.values_mut() {
            if last.get(&crossing.entity).is_some_and(|(waits, _)| !waits) {
                *step = Step::Done;
            }
        }
        self.confirm();
        (self.known).retain(|number, (_, step)| *number > self.confirmed || *step != Step::Done);
    }

    /// Goes on from `confirmed` over the applied crossings, and over those
    /// that the host does not list any more.
    fn confirm(&mut self) {
        loop {
            let next = self.confirmed + 1;
            let known = self.known.range(next..).next();
            self.confirmed = match known {
                Some((number, (_, step))) if *number == next && *step != Step::Waits => next,
                Some((number, _)) if self.gone >= next && *number > next => {
                    self.gone.min(number - 1)
                }
                None if self.gone >= next => self.gone,
                _ => return,
            };
        }
    }

    /// The number that `CELL_COMMANDS` confirms.
    pub fn confirmed(&self) -> u64 {
        self.confirmed
    }

    /// The entities with crossings that `drawn` needs. One of them can be
    /// drawn although no snapshot around the drawn tick has it.
    pub fn entities(&self) -> impl Iterator<Item = SimId> {
        let needed = self.known.values().filter(|(_, step)| *step != Step::Done);
        needed.map(|(crossing, _)| crossing.entity)
    }

    /// Whether a crossing of `entity` waits for snapshots, so that the newest
    /// snapshots may have the entity in no cell.
    pub fn waits(&self, entity: SimId) -> bool {
        let mut known = self.known.values();
        known.any(|(crossing, step)| crossing.entity == entity && *step == Step::Waits)
    }

    /// The tick of the last known crossing of `entity` up to `tick`.
    pub fn last(&self, entity: SimId, tick: u64) -> Option<u64> {
        let known = self.known.values().map(|(crossing, _)| crossing);
        let of = known.filter(|crossing| crossing.entity == entity && crossing.tick <= tick);
        of.map(|crossing| crossing.tick).max()
    }

    /// The crossings of `entity` in their order, and whether each is applied.
    fn of(&self, entity: SimId) -> Vec<(Crossing, bool)> {
        (self.known.values())
            .filter(|(crossing, step)| crossing.entity == entity && *step != Step::Done)
            .map(|(crossing, step)| (*crossing, *step == Step::Applied))
            .collect()
    }
}

/// Where the client takes an entity from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drawn {
    pub cell: CellId,
    /// The snapshot that has the entity's place. `codec::CellRebuilt::newest`
    /// returns the place and the tick at which the entity was there.
    pub tick: u64,
    /// The next snapshot of the same cell that shows a newer state of the
    /// entity, to blend with. Without one the entity stays at its place.
    pub next: Option<u64>,
}

/// Where `entity` is drawn from at `tick`, or `None` when it is in no cell of
/// the player's set. `state` returns the tick of the state that a snapshot
/// shows of the entity, or `None` when the snapshot does not have it. For the
/// snapshots of a cell this is the tick of `codec::CellRebuilt::newest`.
pub fn drawn<R: Held>(
    entity: SimId,
    tick: u64,
    crossings: &ClientCrossings,
    cells: &Cells<'_, R>,
    state: impl Fn(&R, SimId) -> Option<u64>,
) -> Option<Drawn> {
    let state = |held: &R| state(held, entity);
    let crossings = crossings.of(entity);
    // The entity is between two of its crossings: after the last one that is
    // applied and not later than `tick`, and before the next.
    let mut passed = (crossings.iter())
        .take_while(|(crossing, applied)| *applied && crossing.tick <= tick)
        .count();
    loop {
        let until = crossings.get(passed).map(|(next, _)| next.tick);
        let last = passed.checked_sub(1).map(|at| crossings[at].0);
        let ticks = last.map_or(0, |last| last.tick)..until.unwrap_or(u64::MAX);
        let found = claim(ticks.clone(), tick, cells, state);
        // The entity came to a cell that left the set, or it is gone from it.
        // Otherwise it went on before a snapshot of the cell arrived, and it
        // stays where it was before.
        let last = match last {
            Some(last) if found.is_none() => last,
            _ => return found,
        };
        let (before, after) = ring(cells, last.target)?.around(ticks.start);
        if [before, after]
            .into_iter()
            .flatten()
            .any(|held| ticks.contains(&held.tick()))
        {
            return None;
        }
        passed -= 1;
    }
}

/// The cell that has the entity at `tick` by its snapshots of `ticks`: the
/// one with the newest snapshot up to `tick`. A cell without such a snapshot
/// has the entity where its next one shows it, if no other cell has it.
fn claim<R: Held>(
    ticks: Range<u64>,
    tick: u64,
    cells: &Cells<'_, R>,
    state: impl Fn(&R) -> Option<u64>,
) -> Option<Drawn> {
    let at = tick.min(ticks.end.saturating_sub(1));
    let mut best: Option<((bool, u64, bool, CellId), Drawn)> = None;
    for (cell, ring) in cells {
        let before = (ring.around(at).0).filter(|held| ticks.contains(&held.tick()));
        let mut later = (ring.after(at))
            .take_while(|held| ticks.contains(&held.tick()))
            .map_while(|held| Some((held.tick(), state(held)?)));
        let shown = match before {
            Some(before) => state(before).map(|shown| {
                let newer = later.find(|(_, newer)| *newer > shown);
                (before.tick(), newer.map(|(tick, _)| tick))
            }),
            None => later.next().map(|(after, _)| (after, None)),
        };
        let Some((from, next)) = shown else {
            continue;
        };
        let came = (from.checked_sub(1)).and_then(|earlier| ring.around(earlier).0);
        let order = match before {
            Some(_) => from,
            None => u64::MAX - from,
        };
        let key = (
            before.is_some(),
            order,
            came.is_none_or(|came| state(came).is_none()),
            *cell,
        );
        if best.is_none_or(|(other, _)| key > other) {
            let drawn = Drawn {
                cell: *cell,
                tick: from,
                next,
            };
            best = Some((key, drawn));
        }
    }
    best.map(|(_, drawn)| drawn)
}
