//! The evidence for what goes in one send of a session with several active
//! cells: the datagrams (`cells_msg::datagrams`) and the choice of the rows
//! (`cells_rows`).

use std::collections::BTreeMap;
use std::sync::Arc;

use sim::determinism as pinned;
use sim::{
    CellFrame, CellId, Level, PortalSpec, SimId, SimRng, SimWorld, Snapshot, StepReason, TickInput,
    TickRate,
};

use super::{cells, epoch, portal, universe};
use crate::codec::{CellState, Pick, pack};
use crate::link::Link;
use crate::probes::Probes;
use crate::session::cells_msg::{
    CellChange, CellPiece, Cells, Crossing, Epochs, MAX_CELLS, MAX_GATES, ROOM, UniversePart,
    datagrams,
};
use crate::session::cells_rows::{
    CellRows, MAX_CREATURES, Skips, TooLarge, Wish, choose_rows, fits,
};
use crate::session::crossings::CrossingList;
use crate::session::msg::MAX_FRAGMENTS;
use crate::session::parts::Fragments;
use crate::session::server::est_entity_delta;
use crate::wire::frame;
use crate::{MAX_DATAGRAM, NetTime};

pub(super) fn probes(probes: &mut Probes) {
    largest_datagram(probes);
    random_sends(probes);
    hostile_pieces(probes);
    epochs(probes);
    limits_of_a_cell(probes);
    rows_of_many_sends(probes, 40, 31);
    rows_of_many_sends(probes, 4, 100);
    new_rows(probes);
}

// ---------------------------------------------------------------------------
// Datagrams.

/// The longest universe part: eight gates and as many crossings as fit, all
/// with the largest numbers.
fn longest_universe() -> UniversePart {
    let mut list = CrossingList::default();
    for at in 0..100 {
        let crossing = Crossing {
            tick: 1,
            source: CellId(u32::MAX),
            target: CellId(u32::MAX - 1),
            entity: SimId(u32::MAX - at),
            portal: Some(u32::MAX),
        };
        list.add(crossing, |_| true);
    }
    UniversePart {
        tick: u64::MAX,
        since_us: u64::MAX,
        every: u8::MAX,
        time_ms: u64::MAX,
        gates: (0..MAX_GATES as u32).map(|at| u32::MAX - 7 + at).collect(),
        crossings: list.run(u64::MAX),
    }
}

/// The packet in which a link sends `payload` while a long message waits.
fn packet(link: &mut Link, now: NetTime, payload: &[u8]) -> Option<Vec<u8>> {
    link.queue_unreliable(frame::CELLS, payload).ok()?;
    link.poll_transmit(now)
}

fn largest_datagram(probes: &mut Probes) {
    let universe = longest_universe();
    let listed = universe.crossings.entries.len();
    let mut link = Link::new(1, NetTime(0));
    let queued = link.send_reliable(&[7; 50_000]).is_ok();
    let noise = vec![9; 20_000];
    let (mut longest, mut packets, mut most_cells, mut refused) = (0, 0, 0, 0);
    // Changes of every length, so that a datagram is filled to its last byte.
    for len in 1..2 * ROOM {
        let changes: Vec<CellChange> = (0..MAX_CELLS)
            .map(|at| CellChange {
                cell: CellId(u32::MAX - at as u32),
                epoch: u16::MAX,
                bytes: &noise[..if at == 0 { len } else { len / 4 + 1 }],
            })
            .collect();
        for payload in datagrams(&universe, changes[0].cell, &changes).payloads {
            let pieces = Cells::read(&payload).map_or(0, |cells| cells.pieces.len());
            most_cells = most_cells.max(pieces);
            packets += 1;
            match packet(&mut link, NetTime(packets * 2_000), &payload) {
                Some(bytes) => longest = longest.max(bytes.len()),
                None => refused += 1,
            }
        }
    }
    probes.check(
        "cells: the longest datagram",
        "4 cells, 8 gates and a full list of crossings with the largest numbers stay within 1,120 bytes, and changes of every length are taken by the link",
        queued
            && refused == 0
            && longest == MAX_DATAGRAM
            && most_cells == MAX_CELLS
            && listed >= 8,
        format!(
            "{packets} packets, the longest has {longest} of {MAX_DATAGRAM} bytes, {most_cells} cells, {} gates, {listed} crossings, {refused} refused",
            universe.gates.len()
        ),
    );
}

fn random_sends(probes: &mut Probes) {
    const SENDS: u64 = 10_000;
    let mut rng = SimRng::new(64, 1);
    let noise: Vec<u8> = (0..60_000).map(|_| rng.next_u32() as u8).collect();
    let mut wrong: BTreeMap<&str, u32> = BTreeMap::new();
    let (mut payloads, mut cut, mut large) = (0, 0, 0);
    for _ in 0..SENDS {
        let universe = universe(&mut rng);
        let count = rng.below(MAX_CELLS as u32 + 1) as usize;
        let cells = cells(&mut rng, count);
        let changes: Vec<CellChange> = (cells.iter())
            .map(|cell| {
                // Most changes are short, and some need parts.
                let longest = [300, 1_500, 25_000][rng.below(3) as usize];
                let from = rng.below(30_000) as usize;
                CellChange {
                    cell: *cell,
                    epoch: epoch(&mut rng),
                    bytes: &noise[from..=from + rng.below(longest) as usize],
                }
            })
            .collect();
        let own = cells.first().map_or(CellId(0), |own| *own);
        let made = datagrams(&universe, own, &changes);
        payloads += made.payloads.len();
        large += made.large.len();
        let read: Option<Vec<Cells>> = (made.payloads.iter())
            .map(|payload| Cells::read(payload).ok())
            .collect();
        let Some(read) = read else {
            *wrong.entry("not read").or_default() += 1;
            continue;
        };
        let mut fault = |what, is: bool| *wrong.entry(what).or_default() += u32::from(is);
        fault("no datagram", read.is_empty());
        fault(
            "another universe",
            read.iter().any(|cells| cells.universe != universe),
        );
        let order: Vec<CellId> = (read.iter().flat_map(|cells| &cells.pieces))
            .map(|piece| piece.cell)
            .collect();
        fault(
            "the body's cell is not the first",
            !made.large.contains(&own) && order.first().is_some_and(|first| *first != own),
        );
        // A client can receive the datagrams in any order.
        let mut arrived: Vec<_> = read.iter().flat_map(|cells| &cells.pieces).collect();
        for at in (1..arrived.len()).rev() {
            arrived.swap(at, rng.below(at as u32 + 1) as usize);
        }
        let mut fragments: BTreeMap<CellId, Fragments> = BTreeMap::new();
        let mut joined = BTreeMap::new();
        for piece in arrived {
            cut += usize::from(piece.count > 1);
            let of_cell = fragments.entry(piece.cell).or_default();
            if let Ok(Some(whole)) = piece.join(universe.tick, of_cell) {
                joined.insert((piece.cell, piece.epoch), whole);
            }
        }
        for change in &changes {
            let whole = joined.remove(&(change.cell, change.epoch));
            let parts = made.large.contains(&change.cell);
            // Every datagram has less room than this for a change.
            let long = change.bytes.len() > MAX_FRAGMENTS * ROOM;
            fault(
                "another change",
                match &whole {
                    Some(whole) => parts || whole[..] != *change.bytes,
                    None => !parts,
                },
            );
            fault("too long for fragments", long && !parts);
        }
        fault("a change that was not sent", !joined.is_empty());
    }
    wrong.retain(|_, count| *count > 0);
    probes.check(
        "cells: 10,000 random sends",
        "every datagram has the universe part, the cell of the body goes first, and the changes of all cells are joined again in any order; what needs more than 16 fragments is left to the parts",
        wrong.is_empty() && cut > 0 && large > 0,
        format!("{payloads} datagrams, {cut} fragments, {large} changes for parts, wrong: {wrong:?}"),
    );
}

/// Pieces that do not belong together, as a hostile host can send them.
fn hostile_pieces(probes: &mut Probes) {
    const PIECES: u32 = 1_000_000;
    let mut rng = SimRng::new(69, 1);
    let mut fragments = Fragments::default();
    let (mut refused, mut joined, mut most) = (0, 0, 0);
    for _ in 0..PIECES {
        let count = 1 + rng.below(MAX_FRAGMENTS as u32) as usize;
        let piece = CellPiece {
            cell: CellId(1),
            epoch: 1,
            index: rng.below(count as u32) as usize,
            count,
            bytes: &[1; 8],
        };
        match piece.join(u64::from(rng.below(9)), &mut fragments) {
            Ok(Some(whole)) => joined += u32::from(whole.len() == 8 * count),
            Ok(None) => {}
            Err(_) => refused += 1,
        }
        most = most.max(fragments.len());
    }
    probes.check(
        "cells: pieces that do not belong together",
        "nothing panics, a client keeps the pieces of at most 4 ticks, and refuses a piece with another count than those before it",
        most == 4 && refused > 0 && joined > 0,
        format!("{PIECES} pieces, {refused} refused, {joined} changes joined, at most {most} ticks"),
    );
}

fn epochs(probes: &mut Probes) {
    let mut epochs = Epochs::default();
    let first: Vec<u16> = (0..3).map(|_| epochs.next_stay()).collect();
    let rest: Vec<u16> = (3..u32::from(u16::MAX) + 2)
        .map(|_| epochs.next_stay())
        .collect();
    let end = &rest[rest.len() - 3..];
    probes.check(
        "cells: the numbers of stays",
        "they start at 1, and after 65,535 comes 1 again and never 0",
        first == [1, 2, 3] && *end == [u16::MAX, 1, 2] && !rest.contains(&0),
        format!("first {first:?}, last {end:?}"),
    );
}

// ---------------------------------------------------------------------------
// Rows.

/// A cell whose world runs, for a host that has several.
pub(super) struct Running {
    pub id: CellId,
    pub world: SimWorld,
    pub frame: Arc<[u8]>,
    pub state: CellState,
}

impl Running {
    pub fn new(id: u32, wanderers: u32) -> Running {
        let mut setup = pinned::Setup::pinned().world;
        setup.seats = 1;
        setup.wanderers = wanderers;
        let mut world = SimWorld::new(setup, Level::arena())
            .unwrap_or_else(|error| panic!("the probe's world: {error}"));
        let id = CellId(id);
        let frame: Arc<[u8]> = sim::cell_frame_bytes(&CellFrame::at_mm(id, [0; 3])).into();
        let state = CellState::stepped(&world.snapshot(), frame.clone(), None);
        Running {
            id,
            world,
            frame,
            state,
        }
    }

    /// Steps the world to `tick`.
    pub fn step(&mut self, tick: u64, input: &TickInput) {
        let msec = TickRate::default().msec(tick);
        let snapshot = sim::step(&mut self.world, tick, input, msec, StepReason::Authority);
        self.state = CellState::stepped(&snapshot, self.frame.clone(), Some(&self.state));
    }

    /// Goes to `tick` without any other change.
    pub fn stand(&mut self, tick: u64) {
        let mut snapshot = self.world.snapshot();
        snapshot.tick = tick;
        self.state = CellState::stepped(&snapshot, self.frame.clone(), Some(&self.state));
    }

    /// Puts the world in the state of `snapshot`.
    pub fn restore(&mut self, snapshot: &Snapshot) {
        let restored = self.world.restore_from(snapshot, &Level::arena());
        restored.unwrap_or_else(|error| panic!("the probe's world: {error}"));
        self.state = CellState::stepped(snapshot, self.frame.clone(), None);
    }
}

fn limits_of_a_cell(probes: &mut Probes) {
    let mut rng = SimRng::new(65, 1);
    let portals: Vec<PortalSpec> = (0..=MAX_GATES).map(|_| portal(&mut rng)).collect();
    let snapshot_of = |creatures: usize| {
        let mut snapshot = Running::new(1, 4).world.snapshot();
        let sheet = snapshot
            .entities
            .iter()
            .find(|entity| entity.sheet.is_some());
        let creature = *sheet.expect("a creature with a sheet");
        snapshot.entities = (0..creatures as u32)
            .map(|at| {
                let mut creature = creature;
                creature.id = SimId(u32::MAX - at);
                creature
            })
            .collect();
        snapshot
    };
    let (full, over) = (snapshot_of(MAX_CREATURES), snapshot_of(MAX_CREATURES + 1));
    let found = [
        fits(&portals[..MAX_GATES], &full),
        fits(&portals, &full),
        fits(&portals[..MAX_GATES], &over),
    ];
    probes.check(
        "cells: what one cell can have",
        "a cell with 8 portals and 200 creatures is taken, one with 9 portals or with 201 creatures is refused",
        found
            == [
                Ok(()),
                Err(TooLarge::Portals(MAX_GATES + 1)),
                Err(TooLarge::Creatures(MAX_CREATURES + 1)),
            ],
        format!("{found:?}"),
    );
}

/// How a row is wished in the row probes, by its number. Every tenth is
/// hidden, and one of `listed` others has a listed crossing.
fn wish(id: SimId, listed: u32) -> Wish {
    match id.0 {
        id if id % 10 == 7 => Wish::Hidden,
        id if id % listed == 1 => Wish::Always,
        id => Wish::Near((id * 7_919 % 1_000) as f32),
    }
}

/// The rows of three cells with 100 creatures each over 600 sends. The
/// client confirms each send after two others, and every tenth is lost. One
/// of `listed` rows has a listed crossing. No change may wait for more than
/// `patience` sends.
fn rows_of_many_sends(probes: &mut Probes, listed: u32, patience: u64) {
    const SENDS: u64 = 600;
    const LIMITS: [usize; 3] = [900, 300, 300];
    let mut rng = SimRng::new(66, 1);
    let mut cells: Vec<Running> = (1..=3).map(|id| Running::new(id, 100)).collect();
    let mut bases: Vec<Option<CellState>> = vec![None; 3];
    let mut skips: Vec<Skips> = vec![Skips::new(); 3];
    let mut sent: Vec<Vec<CellState>> = Vec::new();
    let mut wrong: BTreeMap<&str, u32> = BTreeMap::new();
    // The sends since the client's row was last equal to the host's.
    let mut old: BTreeMap<(usize, SimId), u64> = BTreeMap::new();
    let (mut always, mut waited, mut longest_wait, mut most) = (0, 0, 0, [0; 3]);
    for send in 1..=SENDS {
        for cell in &mut cells {
            for tick in cell.state.tick + 1..=cell.state.tick + 4 {
                cell.step(tick, &TickInput::default());
            }
        }
        let mut rows: Vec<CellRows> = (cells.iter().zip(&bases).zip(&mut skips))
            .map(|((cell, base), skips)| CellRows {
                now: &cell.state,
                base: base.as_ref(),
                wishes: (cell.state.parts.entities.iter())
                    .map(|row| wish(row.id, listed))
                    .collect(),
                skips,
            })
            .collect();
        let chosen = choose_rows(&mut rows);
        let mut views = Vec::new();
        for (at, picks) in chosen.iter().enumerate() {
            let (now, base) = (&cells[at].state, bases[at].as_ref());
            let view = now.view(base, picks);
            let mut fault = |what, is: bool| *wrong.entry(what).or_default() += u32::from(is);
            let had: BTreeMap<SimId, &sim::EntityPart> = (base.iter())
                .flat_map(|base| &base.parts.entities)
                .map(|row| (row.id, row))
                .collect();
            let here: BTreeMap<SimId, usize> = (view.parts.entities.iter().enumerate())
                .map(|(at, row)| (row.id, at))
                .collect();
            let (mut bytes, mut near) = (0, 0);
            for (place, row) in now.parts.entities.iter().enumerate() {
                let new = here
                    .get(&row.id)
                    .is_some_and(|&at| view.same_row(at, now, place));
                let changed = had.get(&row.id).filter(|had| ***had != *row);
                let estimate = changed.map_or(0, |had| est_entity_delta(had, row));
                match wish(row.id, listed) {
                    Wish::Hidden => fault("a hidden row was sent", here.contains_key(&row.id)),
                    Wish::Always => {
                        always += 1;
                        fault("a row that must go waited", !new);
                        bytes += estimate;
                    }
                    Wish::Near(_) if new => {
                        near += usize::from(changed.is_some());
                        bytes += estimate;
                        old.insert((at, row.id), send);
                    }
                    Wish::Near(_) => {
                        waited += 1;
                        let since = old.get(&(at, row.id)).copied().unwrap_or(0);
                        longest_wait = longest_wait.max(send - since);
                    }
                }
            }
            if base.is_some() && near > 1 {
                fault("more than the limit", bytes > LIMITS[at]);
                most[at] = most[at].max(bytes);
            }
            views.push(view);
        }
        sent.push(views);
        // The client confirms what was sent two sends ago.
        if let Some(confirmed) = sent.len().checked_sub(3)
            && rng.below(10) > 0
        {
            bases = sent[confirmed].iter().cloned().map(Some).collect();
        }
    }
    wrong.retain(|_, count| *count > 0);
    let creatures = cells[0].state.parts.entities.len();
    probes.check(
        &format!("cells: rows when one of {listed} has a listed crossing"),
        "in 600 sends of 3 cells with 100 creatures each, rows of listed crossings always go, hidden rows never, the others stay within 900 and 300 bytes, and every change goes in the end",
        wrong.is_empty() && always > 0 && waited > 0 && longest_wait <= patience,
        format!(
            "{creatures} rows in a cell, {always} rows that must go, {waited} that waited, the longest for {longest_wait} sends, at most {most:?} bytes, wrong: {wrong:?}"
        ),
    );
}

/// Two cells of which the client has no row, beside the body's cell.
fn new_rows(probes: &mut Probes) {
    let mut cells: Vec<Running> = (1..=3).map(|id| Running::new(id, 60)).collect();
    let bases: Vec<CellState> = cells
        .iter()
        .map(|cell| cell.state.view(None, &[]))
        .collect();
    for cell in &mut cells {
        cell.step(cell.state.tick + 1, &TickInput::default());
    }
    let distance = |cell: usize, at: usize| ((at * 31 + cell * 17) % 101) as f32;
    let mut skips = vec![Skips::new(); 3];
    let mut rows: Vec<CellRows> = (cells.iter().zip(&bases).zip(&mut skips))
        .enumerate()
        .map(|(index, ((cell, base), skips))| CellRows {
            now: &cell.state,
            base: Some(base),
            wishes: (0..cell.state.parts.entities.len())
                .map(|at| Wish::Near(distance(index, at)))
                .collect(),
            skips,
        })
        .collect();
    let chosen = choose_rows(&mut rows);
    let all = |cell: usize| cells[cell].state.parts.entities.len();
    let own_whole = chosen[0].len() == all(0);
    let (mut bytes, mut furthest_sent, mut nearest_left) = (0, 0f32, f32::MAX);
    for (cell, picks) in chosen.iter().enumerate().skip(1) {
        for at in 0..all(cell) {
            if picks.contains(&Pick::Now(at)) {
                let row = &cells[cell].state.parts.entities[at];
                bytes += pack(&[&row.hot[..], &row.cold, &row.mods].concat()).len();
                furthest_sent = furthest_sent.max(distance(cell, at));
            } else {
                nearest_left = nearest_left.min(distance(cell, at));
            }
        }
    }
    let sent = [chosen[1].len(), chosen[2].len()];
    probes.check(
        "cells: new rows",
        "the cell of the body sends all of them, and the other cells together the nearest ones with at most 2,000 bytes",
        own_whole
            && bytes > 1_000
            && bytes <= 2_000
            && sent.iter().all(|sent| *sent > 0)
            && furthest_sent <= nearest_left,
        format!(
            "{} of {} in the body's cell, {sent:?} in the others with {bytes} bytes, up to the distance {furthest_sent}, and the nearest that waits is at {nearest_left}",
            chosen[0].len(),
            all(0)
        ),
    );
}
