//! The evidence for what goes in one send of a session with several active
//! cells: the datagrams (`cells_msg::datagrams`) and the choice of the rows
//! (`cells_rows`).

use std::collections::BTreeMap;
use std::sync::Arc;

use sim::determinism as pinned;
use sim::{
    CellFrame, CellId, Level, Portal, SimId, SimRng, SimWorld, Snapshot, StepReason, TickInput,
    TickRate, Visitor, Visitors,
};

use super::viewer::{Found, Lane, Past, send};
use super::{cells, epoch, portal, universe};
use crate::codec::{CellState, MAX_SENT_VISITORS, Pick, pack};
use crate::link::{Link, Stats};
use crate::probes::Probes;
use crate::session::cells_msg::{
    CellActivate, CellChange, CellJoin, CellPiece, Cells, Crossing, Epochs, MAX_CELLS, MAX_GATES,
    ROOM, UniversePart, datagrams,
};
use crate::session::cells_rows::{
    CellRows, Estimates, MAX_CREATURES, MAX_STATE_AGE, OWN_BYTES, OwnLimit, Skips, TooLarge, Wish,
    choose_rows, fits,
};
use crate::session::crossings::CrossingList;
use crate::session::msg::{MAX_FRAGMENTS, Message};
use crate::session::server::est_entity_delta;
use crate::wire::frame;
use crate::{MAX_DATAGRAM, NetTime};

pub(super) fn probes(probes: &mut Probes) {
    largest_datagram(probes);
    random_sends(probes);
    hostile_pieces(probes);
    late_pieces(probes);
    portals_in_any_order(probes);
    epochs(probes);
    limits_of_a_cell(probes);
    rows_of_many_sends(probes, 40, 125);
    rows_of_many_sends(probes, 4, MAX_STATE_AGE);
    new_rows(probes);
    limits_of_a_link(probes);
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
        let mut joins: BTreeMap<CellId, CellJoin> = BTreeMap::new();
        let mut joined = BTreeMap::new();
        for piece in arrived {
            cut += usize::from(piece.count > 1);
            let join = (joins.entry(piece.cell)).or_insert_with(|| CellJoin::new(piece.epoch));
            if let Ok(Some(whole)) = join.take(universe.tick, piece) {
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
    let mut join = CellJoin::new(1);
    let (mut refused, mut joined, mut most) = (0, 0, 0);
    for at in 0..PIECES {
        let count = 1 + rng.below(MAX_FRAGMENTS as u32) as usize;
        let piece = CellPiece {
            cell: CellId(1),
            epoch: 1,
            index: rng.below(count as u32) as usize,
            count,
            bytes: &[1; 8],
        };
        match join.take(u64::from(at / 100 + rng.below(9)), &piece) {
            Ok(Some(whole)) => joined += u32::from(whole.len() == 8 * count),
            Ok(None) => {}
            Err(_) => refused += 1,
        }
        most = most.max(join.joining());
    }
    probes.check(
        "cells: pieces that do not belong together",
        "nothing panics, a client keeps the pieces of at most 4 ticks, and refuses a piece with another count than those before it",
        most == 4 && refused > 0 && joined > 0,
        format!("{PIECES} pieces, {refused} refused, {joined} changes joined, at most {most} ticks"),
    );
}

/// Fragments of an earlier stay and of finished ticks come between those of
/// four ticks that a client joins.
fn late_pieces(probes: &mut Probes) {
    let mut join = CellJoin::new(2);
    let mut take = |tick, epoch, index, count| {
        let piece = CellPiece {
            cell: CellId(1),
            epoch,
            index,
            count,
            bytes: &[index as u8; 3],
        };
        let whole = join.take(tick, &piece);
        whole.map(|whole| whole.map(|whole| whole.to_vec()))
    };
    let whole = Ok(Some(vec![0, 0, 0, 1, 1, 1]));
    let mut found = vec![
        ("the first half", take(20, 2, 0, 2) == Ok(None)),
        ("the second half", take(20, 2, 1, 2) == whole),
        ("one piece", take(24, 2, 0, 1) == Ok(Some(vec![0; 3]))),
        ("the same piece", take(24, 2, 0, 1) == Ok(None)),
        ("a late piece", take(22, 2, 0, 1) == Ok(Some(vec![0; 3]))),
        ("a piece of another stay", take(28, 1, 0, 1) == Ok(None)),
    ];
    // Four ticks wait for their second half.
    let waiting = [28, 32, 36, 40];
    found.extend(waiting.map(|tick| ("a tick that waits", take(tick, 2, 0, 2) == Ok(None))));
    // None of these may take the place of one of them.
    for (tick, epoch) in [(20, 2), (24, 2), (16, 2), (44, 1), (48, 1)] {
        found.push(("a late fragment", take(tick, epoch, 0, 2) == Ok(None)));
    }
    found.extend(waiting.map(|tick| ("the rest of a tick", take(tick, 2, 1, 2) == whole)));
    let wrong: Vec<&str> = (found.iter())
        .filter(|(_, right)| !right)
        .map(|(what, _)| *what)
        .collect();
    probes.check(
        "cells: pieces of finished ticks and of an earlier stay",
        "they are dropped, and the four ticks that a client joins are all joined",
        wrong.is_empty(),
        format!("{} pieces, wrong: {wrong:?}", found.len()),
    );
}

/// Gates and portals that the host has in any order.
fn portals_in_any_order(probes: &mut Probes) {
    let mut rng = SimRng::new(70, 1);
    let universe = UniversePart {
        gates: vec![5, 3, 900, 1],
        ..UniversePart::default()
    };
    let mut bytes = Vec::new();
    universe.put(&mut bytes);
    let gates = Cells::read(&bytes).map(|cells| cells.universe.gates);
    let mut portals: Vec<Portal> = (0..4).map(|_| portal(&mut rng)).collect();
    portals.sort_by_key(|portal| std::cmp::Reverse(portal.spec.id));
    let told = CellActivate {
        cell: CellId(1),
        epoch: 1,
        adopt: false,
        tick: 0,
        frame: CellFrame::at_mm(CellId(1), [0; 3]),
        portals: portals.clone(),
        level: None,
    };
    let read = Message::CellActivate(Box::new(told)).to_bytes();
    portals.reverse();
    let same = matches!(Message::decode(&read), Ok(Message::CellActivate(told)) if told.portals == portals);
    probes.check(
        "cells: gates and portals in any order",
        "a client reads the gates 5, 3, 900 and 1 by rising number, and the portals of an activation too",
        gates == Ok(vec![1, 3, 5, 900]) && same,
        format!("gates {gates:?}, portals by rising number: {same}"),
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
    let portals: Vec<Portal> = (0..=MAX_GATES).map(|_| portal(&mut rng)).collect();
    let snapshot_of = |creatures: usize| {
        let mut snapshot = Running::new(1, 4).world.snapshot();
        let fighter = snapshot
            .entities
            .iter()
            .find(|entity| entity.fighter.is_some());
        // The sheet of most creatures is in the module's data only.
        let mut creature = *fighter.expect("a creature that can fight");
        creature.sheet = None;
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
    let visitors_of = |count: usize| Visitors {
        here: vec![
            Visitor {
                number: 0,
                who: None,
                facts: None,
            };
            count
        ],
        away: Vec::new(),
    };
    let most = visitors_of(MAX_SENT_VISITORS);
    let too_many = visitors_of(MAX_SENT_VISITORS + 1);
    let found = [
        fits(&portals[..MAX_GATES], &most, Some(&full)),
        fits(&portals, &most, Some(&full)),
        fits(&portals[..MAX_GATES], &most, Some(&over)),
        fits(&portals[..MAX_GATES], &too_many, Some(&full)),
        fits(&portals[..MAX_GATES], &most, None),
        fits(&portals, &most, None),
        fits(&portals[..MAX_GATES], &too_many, None),
    ];
    let portals = Err(TooLarge::Portals(MAX_GATES + 1));
    let visitors = Err(TooLarge::Visitors(MAX_SENT_VISITORS + 1));
    probes.check(
        "cells: what one cell can have",
        "a cell with 8 portals, 200 creatures and 256 visitors is taken, one with 9 portals, 201 creatures or 257 visitors is refused, and a cell that runs already only for its portals and visitors",
        found
            == [
                Ok(()),
                portals,
                Err(TooLarge::Creatures(MAX_CREATURES + 1)),
                visitors,
                Ok(()),
                portals,
                visitors,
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
/// client confirms each send after two others, and every tenth confirmation
/// is lost. One of `listed` rows has a listed crossing. No state that a player
/// is shown may be older than `oldest` ticks.
fn rows_of_many_sends(probes: &mut Probes, listed: u32, oldest: u64) {
    const SENDS: usize = 600;
    const LIMITS: [usize; 3] = [900, 300, 300];
    let mut rng = SimRng::new(66, 1);
    let mut cells: Vec<Running> = (1..=3).map(|id| Running::new(id, 100)).collect();
    let mut pasts: [Past; 3] = Default::default();
    let mut lanes = [1, 2, 3].map(Lane::new);
    let mut sent: Vec<u64> = Vec::new();
    let mut base: Option<u64> = None;
    let mut wrong: BTreeMap<&str, u32> = BTreeMap::new();
    let (mut always, mut most) = (0, [0; 3]);
    for _ in 0..SENDS {
        for (cell, past) in cells.iter_mut().zip(&mut pasts) {
            for tick in cell.state.tick + 1..=cell.state.tick + 4 {
                cell.step(tick, &TickInput::default());
            }
            past.add(cell.state.clone(), cell.world.snapshot());
        }
        let now: Vec<_> = cells.iter().map(|cell| (&cell.state, base)).collect();
        let made = send(&mut lanes, &now, |_, id| wish(id, listed));
        for (at, (bytes, picks)) in made.iter().enumerate() {
            let now = &cells[at].state;
            let base = base.and_then(|tick| lanes[at].views.get(&tick));
            let mut fault = |what, is: bool| *wrong.entry(what).or_default() += u32::from(is);
            let known = base.map_or(&[][..], |base| &base.parts.entities);
            let ids = now.parts.entities.iter().map(|row| row.id);
            let (mut bytes_sent, mut near, mut old) = (0, 0, false);
            for (place, had) in sim::places(known, ids).enumerate() {
                let row = &now.parts.entities[place];
                let new = picks.contains(&Pick::Now(place));
                let changed = had.filter(|had| known[*had] != *row);
                let estimate = changed.map_or(0, |had| est_entity_delta(&known[had], row));
                bytes_sent += if new { estimate } else { 0 };
                match wish(row.id, listed) {
                    Wish::Always => {
                        always += 1;
                        fault("a row that must go waited", !new);
                    }
                    Wish::Near(_) if new => near += usize::from(changed.is_some()),
                    _ => {}
                }
                // Such a row goes even when there is no room.
                old |= (base.zip(changed))
                    .is_some_and(|(base, had)| now.tick - base.since(had) >= MAX_STATE_AGE);
            }
            if base.is_some() && near > 1 && !old {
                fault("more than the limit", bytes_sent > LIMITS[at]);
                most[at] = most[at].max(bytes_sent);
            }
            lanes[at].receive(now.tick, bytes, &pasts[at], |id| {
                wish(id, listed) == Wish::Hidden
            });
        }
        sent.push(cells[0].state.tick);
        // The client confirms what was sent two sends ago.
        if let Some(confirmed) = sent.len().checked_sub(3)
            && rng.below(10) > 0
        {
            base = Some(sent[confirmed]);
        }
    }
    let creatures = cells[0].state.parts.entities.len();
    let mut found = Found::default();
    for lane in lanes {
        found.waited += lane.found.waited;
        found.oldest_shown = found.oldest_shown.max(lane.found.oldest_shown);
        found.oldest_row = found.oldest_row.max(lane.found.oldest_row);
        for (what, count) in lane.found.faults {
            *wrong.entry(what).or_default() += count;
        }
    }
    wrong.retain(|_, count| *count > 0);
    probes.check(
        &format!("cells: rows when one of {listed} has a listed crossing"),
        "in 600 sends of 3 cells with 100 creatures each, rows of listed crossings always go, hidden rows never, the others stay within 900 and 300 bytes, every state is the host's, no entity goes back to an older state, and no state in a snapshot is 2 s old",
        wrong.is_empty()
            && always > 0
            && found.waited > 0
            && found.oldest_shown <= oldest
            && found.oldest_row < MAX_STATE_AGE,
        format!(
            "{creatures} rows in a cell, {always} rows that must go, {} that waited, the oldest state shown is {} ms old and the oldest in a snapshot {} ms, at most {most:?} bytes, wrong: {wrong:?}",
            found.waited,
            found.oldest_shown * 8,
            found.oldest_row * 8,
        ),
    );
}

/// Two cells of which the client has no row, beside the body's cell.
fn new_rows(probes: &mut Probes) {
    let mut cells: Vec<Running> = (1..=3).map(|id| Running::new(id, 60)).collect();
    let bases: Vec<CellState> = cells
        .iter()
        .map(|cell| cell.state.view(None, &[], None))
        .collect();
    for cell in &mut cells {
        cell.step(cell.state.tick + 1, &TickInput::default());
    }
    let distance = |cell: usize, at: usize| ((at * 31 + cell * 17) % 101) as f32;
    let mut skips = vec![Skips::default(); 3];
    let mut rows: Vec<CellRows> = (cells.iter().zip(&bases).zip(&mut skips))
        .enumerate()
        .map(|(index, ((cell, base), skips))| CellRows {
            own: index == 0,
            now: &cell.state,
            base: Some(base),
            wishes: (0..cell.state.parts.entities.len())
                .map(|at| Wish::Near(distance(index, at)))
                .collect(),
            skips,
        })
        .collect();
    let chosen = choose_rows(&mut rows, OWN_BYTES[0], &mut Estimates::default());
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

// ---------------------------------------------------------------------------
// What a link lets through.

/// A link: its shortest round trip in milliseconds, and from the second and the
/// limit of the sends its round trip and how many of 100 packets are lost.
type LinkOf = (&'static str, u64, fn(u64, usize) -> [u64; 2], Changes);
/// When the limit changes, in seconds, and to what.
type Changes = &'static [(u64, usize)];

/// The limit of the own cell on links that are good, bad or slow.
fn limits_of_a_link(probes: &mut Probes) {
    /// The sends in a second, and the seconds.
    const SENDS: u64 = 62;
    const SECONDS: u64 = 600;
    const NONE: Changes = &[];
    let links: [LinkOf; 6] = [
        ("a good link", 40, |at, _| [40 + at % 15, 0], NONE),
        ("a link in a home", 2, |at, _| [2 + at % 40, 1], NONE),
        (
            "a bad radio link",
            200,
            // It loses 30 of 100 packets for 2 seconds, again and again.
            |at, _| [200 + at % 80, if at % 20 < 2 { 30 } else { 8 }],
            NONE,
        ),
        (
            "a queue for 2 seconds",
            40,
            |at, _| [if (100..102).contains(&at) { 300 } else { 45 }, 0],
            &[(100, 900), (116, 1_800), (131, 3_600)],
        ),
        (
            "a queue with more than the least",
            120,
            |_, limit| [if limit > OWN_BYTES[0] { 200 } else { 125 }, 0],
            &[
                (0, 900),
                (30, 1_800),
                (30, 900),
                (90, 1_800),
                (90, 900),
                (210, 1_800),
                (210, 900),
                (450, 1_800),
                (450, 900),
            ],
        ),
        (
            "a link that drops a third with the most",
            40,
            |_, limit| [45, if limit > OWN_BYTES[1] { 33 } else { 0 }],
            &[
                (8, 900),
                (38, 1_800),
                (68, 3_600),
                (80, 900),
                (140, 1_800),
                (200, 3_600),
                (208, 900),
                (328, 1_800),
                (448, 3_600),
                (456, 900),
            ],
        ),
    ];
    let mut wrong = Vec::new();
    for (name, shortest, link, expected) in links {
        let mut limit = OwnLimit::default();
        let mut stats = Stats {
            rtt_min_us: shortest * 1_000,
            ..Stats::default()
        };
        let (mut last, mut changes) = (OWN_BYTES[2], Vec::new());
        for send in 0..SECONDS * SENDS {
            let at = send / SENDS;
            let [rtt, lost] = link(at, last);
            stats.rtt_us = rtt * 1_000;
            stats.packets_sent += 100;
            stats.declared_lost += lost;
            let now = limit.at(NetTime(send * 1_000_000 / SENDS), &stats);
            if now != last {
                changes.push((at, now));
                last = now;
            }
        }
        if changes != expected {
            wrong.push(format!("{name}: {changes:?}"));
        }
    }
    probes.check(
        "cells: the limit for the own cell on a slow link",
        "falls to the least when packets wait or a third of them is lost, rises again after 15 seconds, and waits twice as long after each rise that was too much; it never falls on a good or a bad radio link",
        wrong.is_empty(),
        match wrong.is_empty() {
            true => "6 links".into(),
            false => wrong.join("; "),
        },
    );
}
