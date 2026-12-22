//! The evidence for entities that go from one cell to another
//! (`crossings`): long runs in which the datagrams of single cells are lost,
//! and one small case for each rule of the drawing.

use std::collections::BTreeMap;

use sim::{CellId, SimId, SimRng};

use super::{number, universe, yes};
use crate::codec::{CLIENT_RING, Check, ClientRing, Held};
use crate::probes::Probes;
use crate::session::cells_msg::{
    CellChange, Cells, Crossing, CrossingRun, UniversePart, datagrams,
};
use crate::session::crossings::{ClientCrossings, CrossingList, Drawn, drawn};

pub(super) fn probes(probes: &mut Probes) {
    long_runs(probes);
    cases(probes);
    hostile_lists(probes);
}

/// The entities in one cell at one tick.
#[derive(Debug, Clone, PartialEq)]
struct Shot {
    tick: u64,
    ids: Vec<SimId>,
}

impl Held for Shot {
    type Base = ();

    fn tick(&self) -> u64 {
        self.tick
    }

    fn check(&self) -> Check {
        Check(self.tick.to_le_bytes())
    }

    fn base(&self) {}
}

impl Shot {
    fn has(&self, id: SimId) -> bool {
        self.ids.contains(&id)
    }
}

const CELLS: [CellId; 3] = [CellId(1), CellId(2), CellId(3)];
/// Ticks between two sends.
const EVERY: u64 = 4;
/// Ticks that a datagram needs at least.
const WAY: u64 = 5;
/// Ticks from the newest snapshot to the one that is drawn.
const BEHIND: u64 = 16;
/// 500 ms in ticks.
const HALF_SECOND: u32 = 62;

struct Run {
    name: &'static str,
    demand: &'static str,
    entities: u32,
    /// One crossing in so many ticks on average.
    rarely: u32,
    /// Crossings stop after this tick, and the run goes on for two seconds.
    ticks: u64,
    /// The client's confirmations of these ticks are all lost.
    deaf: std::ops::Range<u64>,
    /// A datagram needs up to so many ticks more than `WAY`. With more than
    /// `EVERY` a datagram can come after one of a later send.
    jitter: u32,
    /// Whether every crossing fits in every datagram, so that each entity
    /// must be drawn in every frame.
    fits: bool,
}

#[derive(Debug, Default)]
struct Found {
    crossings: u64,
    lost: u64,
    frames: u64,
    /// Entities that were not drawn in a frame.
    missing: u64,
    /// Entities drawn from a snapshot that does not have them.
    absent: u64,
    /// Entities drawn at an earlier place than in the frame before, and the
    /// longest such step in ticks.
    back: u64,
    furthest: u64,
    /// Entities whose cell was compared with the true one, because no
    /// datagram was lost in the last two seconds, and those of them that were
    /// drawn in another cell.
    compared: u64,
    elsewhere: u64,
    /// Crossings that the client confirmed before it had a snapshot of both
    /// cells from after them, although it was told of them.
    early: u64,
    /// The most crossings that the host listed, and that one datagram had.
    listed: usize,
    told: usize,
    /// At the end every crossing is confirmed and every entity is drawn in
    /// its true cell.
    settled: bool,
}

const RUNS: [Run; 4] = [
    Run {
        name: "crossings: one of the two cells is lost for up to 500 ms",
        demand: "over at least 1,000 crossings each of 24 characters is drawn once in every frame, from a snapshot that has it, never at an earlier place than before, and in its true cell when nothing was lost",
        entities: 24,
        rarely: 30,
        ticks: 40_000,
        deaf: 0..0,
        jitter: 3,
        fits: true,
    },
    Run {
        name: "crossings: datagrams that come after later ones",
        demand: "with up to 88 ms of jitter each character is still drawn once in every frame, from a snapshot that has it, in its true cell when nothing was lost, and at most 8 ticks before the place of the last frame",
        entities: 24,
        rarely: 30,
        ticks: 40_000,
        deaf: 0..0,
        jitter: 12,
        fits: true,
    },
    Run {
        name: "crossings: more than a datagram can list",
        demand: "each character is drawn at most once, from a snapshot that has it, and in the end all crossings are confirmed and all characters are in their true cells",
        entities: 200,
        rarely: 1,
        ticks: 8_000,
        deaf: 0..0,
        jitter: 3,
        fits: false,
    },
    Run {
        name: "crossings: more than the host remembers",
        demand: "the client's confirmations are lost for 16 seconds, and in the end all crossings are confirmed and all characters are in their true cells",
        entities: 200,
        rarely: 1,
        ticks: 4_000,
        deaf: 1_000..3_000,
        jitter: 3,
        fits: false,
    },
];

fn long_runs(probes: &mut Probes) {
    for (seed, run) in (81..).zip(&RUNS) {
        let found = play(run, seed);
        let right = found.crossings >= 1_000
            && found.lost > 100
            && found.compared > 1_000
            && found.absent == 0
            && found.settled
            && found.elsewhere == 0
            && found.early == 0
            && (!run.fits || found.missing == 0)
            && (!run.fits
                || found.furthest
                    <= if run.jitter > EVERY as u32 {
                        2 * EVERY
                    } else {
                        0
                    });
        probes.check(run.name, run.demand, right, format!("{found:?}"));
    }
}

/// The host's side of a run.
struct Host {
    /// The cells of each entity with the tick from which it is there.
    stays: Vec<Vec<(u64, CellId)>>,
    list: CrossingList,
    /// Every crossing, from number 1 on.
    all: Vec<Crossing>,
    /// Every datagram with this cell is lost up to this tick.
    lost: (CellId, u64),
    /// Cells that a crossing changed since the last send.
    due: Vec<CellId>,
}

impl Host {
    /// The cell of `entity` at `tick`, and the ticks of its stay there.
    fn stay(&self, entity: SimId, tick: u64) -> (CellId, std::ops::Range<u64>) {
        let stays = &self.stays[entity.0 as usize];
        let after = stays.partition_point(|(from, _)| *from <= tick);
        let (from, cell) = stays[after - 1];
        (cell, from..stays.get(after).map_or(u64::MAX, |next| next.0))
    }

    fn cross(&mut self, rng: &mut SimRng, tick: u64) {
        // Every fourth crossing is of the first two entities, which so go on
        // after a few ticks.
        let few = if rng.below(4) == 0 {
            2
        } else {
            self.stays.len() as u32
        };
        let entity = SimId(rng.below(few));
        let (source, _) = self.stay(entity, tick);
        let others = CELLS.map(|cell| (cell != source).then_some(cell));
        let mut others = others.into_iter().flatten();
        let target = others.nth(rng.below(2) as usize).unwrap_or(source);
        self.stays[entity.0 as usize].push((tick, target));
        let crossing = Crossing {
            tick,
            source,
            target,
            entity,
            portal: yes(rng).then(|| rng.below(9)),
        };
        self.list.add(crossing, |_| true);
        self.all.push(crossing);
        self.due.extend([source, target]);
        // Datagrams are lost in the first half of every 16 seconds.
        if self.lost.1 < tick && tick % 2_000 < 1_000 {
            let cell = if yes(rng) { source } else { target };
            self.lost = (cell, tick + 1 + u64::from(rng.below(HALF_SECOND)));
        }
    }

    /// The datagrams of one send, without those that are lost.
    fn send(&mut self, tick: u64, found: &mut Found) -> Vec<Vec<u8>> {
        // The third cell is idle and goes in every eighth send.
        let due = |cell: CellId| {
            cell != CELLS[2] || tick.is_multiple_of(8 * EVERY) || self.due.contains(&cell)
        };
        let states: Vec<(CellId, Vec<u8>)> = (CELLS.into_iter().filter(|cell| due(*cell)))
            .map(|cell| {
                let ids = (0..self.stays.len() as u32).map(SimId);
                let here = ids.filter(|id| self.stay(*id, tick).0 == cell);
                let mut bytes: Vec<u8> = here.map(|id| id.0 as u8).collect();
                // Two of these fit in a datagram, and three do not.
                bytes.splice(0..0, [bytes.len() as u8]);
                bytes.resize(400, 0);
                (cell, bytes)
            })
            .collect();
        self.due.clear();
        let changes: Vec<CellChange> = (states.iter())
            .map(|(cell, bytes)| CellChange {
                cell: *cell,
                epoch: 1,
                bytes,
            })
            .collect();
        let universe = UniversePart {
            tick,
            crossings: self.list.run(tick),
            ..UniversePart::default()
        };
        found.listed = found.listed.max(self.list.listed().count());
        found.told = found.told.max(universe.crossings.entries.len());
        let mut payloads = datagrams(&universe, CELLS[0], &changes).payloads;
        let before = payloads.len();
        payloads.retain(|payload| {
            let cells = Cells::read(payload).expect("the host's own datagram");
            let has = |cell| cells.pieces.iter().any(|piece| piece.cell == cell);
            tick > self.lost.1 || !has(self.lost.0)
        });
        found.lost += (before - payloads.len()) as u64;
        payloads
    }
}

fn play(run: &Run, seed: u64) -> Found {
    let mut rng = SimRng::new(seed, 0x6372_6f73);
    let mut found = Found::default();
    let mut host = Host {
        stays: (0..run.entities)
            .map(|id| vec![(0, CELLS[id as usize % 3])])
            .collect(),
        list: CrossingList::default(),
        all: Vec::new(),
        lost: (CELLS[0], 0),
        due: CELLS.to_vec(),
    };
    let mut rings = CELLS.map(|_| ClientRing::<Shot>::new(1, CLIENT_RING));
    let mut crossings = ClientCrossings::default();
    // What is on its way: the tick at which it arrives, and what it is.
    let mut down: BTreeMap<(u64, u64), Vec<u8>> = BTreeMap::new();
    let mut up: BTreeMap<u64, u64> = BTreeMap::new();
    let (mut newest, mut clean_from) = (0, 0);
    let mut places = vec![0; run.entities as usize];
    for tick in 0..run.ticks + 2 * HALF_SECOND as u64 * 2 {
        // The first second has no crossing, so that the client has every cell.
        if tick > 125 && tick < run.ticks && rng.below(run.rarely) == 0 {
            host.cross(&mut rng, tick);
            found.crossings += 1;
        }
        if tick.is_multiple_of(EVERY) {
            let lost = found.lost;
            for payload in host.send(tick, &mut found) {
                let number = down.len() as u64;
                down.insert(
                    (
                        tick + WAY + u64::from(rng.below(run.jitter)),
                        number + tick * 8,
                    ),
                    payload,
                );
            }
            if found.lost > lost {
                clean_from = tick + 250;
            }
        }
        while let Some(entry) = down.first_entry().filter(|entry| entry.key().0 <= tick) {
            let payload = entry.remove();
            let cells = Cells::read(&payload).expect("the host's own datagram");
            newest = newest.max(cells.universe.tick);
            crossings.receive(&cells.universe.crossings);
            for piece in &cells.pieces {
                let count = usize::from(piece.bytes[0]);
                let ids = piece.bytes[1..=count].iter();
                let shot = Shot {
                    tick: cells.universe.tick,
                    ids: ids.map(|id| SimId(u32::from(*id))).collect(),
                };
                let at = CELLS.iter().position(|cell| *cell == piece.cell);
                let _ = rings[at.expect("one of the cells")].keep(shot);
            }
        }
        let cells: Vec<_> = CELLS.into_iter().zip(&rings).collect();
        let drawn_tick = newest.saturating_sub(BEHIND);
        let confirmed = crossings.confirmed() as usize;
        crossings.advance(&cells, drawn_tick);
        for crossing in &host.all[confirmed..crossings.confirmed() as usize] {
            let reached = (cells.iter())
                .filter(|(cell, _)| [crossing.source, crossing.target].contains(cell))
                .all(|(_, ring)| ring.newest().is_some_and(|shot| shot.tick >= crossing.tick));
            found.early += u64::from(!reached);
        }
        if !run.deaf.contains(&tick) && rng.below(20) > 0 {
            up.insert(tick + WAY, crossings.confirmed());
        }
        if let Some(number) = up.remove(&tick) {
            host.list.confirm(number);
        }
        if tick < 100 {
            continue;
        }
        found.frames += 1;
        let mut right = 0;
        for id in (0..run.entities).map(SimId) {
            let Some(at) = drawn(id, drawn_tick, &crossings, &cells, Shot::has) else {
                found.missing += 1;
                continue;
            };
            let ring = cells.iter().find(|(cell, _)| *cell == at.cell);
            let has = |tick| {
                ring.and_then(|(_, ring)| ring.get(tick))
                    .is_some_and(|shot| shot.has(id))
            };
            found.absent += u64::from(!has(at.tick) || at.next.is_some_and(|next| !has(next)));
            // Every entity goes one step in each tick, so its place is the
            // tick, and between two snapshots it is the drawn tick.
            let place = if at.next.is_some() {
                drawn_tick
            } else {
                at.tick
            };
            let before = std::mem::replace(&mut places[id.0 as usize], place);
            found.back += u64::from(place < before);
            found.furthest = found.furthest.max(before.saturating_sub(place));
            let (cell, stay) = host.stay(id, drawn_tick);
            // A stay between two sends is in no snapshot.
            let sent = stay.start.next_multiple_of(EVERY) < stay.end;
            right += u32::from(cell == at.cell);
            if sent && tick > clean_from {
                found.compared += 1;
                found.elsewhere += u64::from(cell != at.cell);
            }
        }
        found.settled = right == run.entities && host.list.listed().count() == 0;
    }
    found
}

/// Lists with any numbers, ticks and cells, as a hostile host can send them,
/// and a client's confirmation of any number.
fn hostile_lists(probes: &mut Probes) {
    const LISTS: u32 = 100_000;
    let mut rng = SimRng::new(85, 1);
    let mut crossings = ClientCrossings::default();
    let mut list = CrossingList::default();
    let mut ring = ClientRing::<Shot>::new(1, 8);
    let (mut most, mut back, mut listed) = (0, 0, 0);
    let mut next = 1;
    for at in 0..LISTS {
        // A new client after every 5,000 lists. Most lists go on where the
        // last one ended, and the others start anywhere.
        if at % 5_000 == 0 {
            crossings = ClientCrossings::default();
            next = 1;
        }
        let mut run = universe(&mut rng).crossings;
        run.first = match rng.below(2_000) {
            0 => run.first.max(1),
            _ => next + u64::from(rng.below(2)),
        };
        for crossing in &mut run.entries {
            crossing.source = CellId(rng.below(3));
            crossing.target = CellId(3 + rng.below(2));
            // Half of the crossings are of a tick that never comes.
            crossing.tick |= u64::from(rng.below(2)) << 62;
        }
        let confirmed = crossings.confirmed();
        if let Some(end) = run.first.checked_add(run.entries.len() as u64) {
            crossings.receive(&run);
            next = end.min(u64::MAX - 100);
        }
        let tick = u64::from(at);
        let ids = vec![SimId(rng.below(9))];
        let _ = ring.keep(Shot { tick, ids });
        let cells = [(CellId(rng.below(3)), &ring), (CellId(4), &ring)];
        crossings.advance(&cells, tick.saturating_sub(4));
        most = most.max(crossings.entities().count());
        back += u32::from(crossings.confirmed() < confirmed);
        let first = crossings.entities().next();
        let _ = first.and_then(|id| drawn(id, tick, &crossings, &cells, Shot::has));
        list.add(
            Crossing {
                tick,
                source: CellId(1),
                target: CellId(2),
                entity: SimId(3),
                portal: None,
            },
            |_| true,
        );
        listed = listed.max(list.listed().count());
        if rng.below(5_000) == 0 {
            list.confirm(number(&mut rng));
        }
    }
    probes.check(
        "crossings: lists with any numbers",
        "nothing panics, a client remembers at most 1,024 crossings, its confirmed number never goes back, and a host is not confused by the confirmation of a number that it never used",
        most > 500 && most <= 1_024 && back == 0 && listed == 1_024,
        format!("{LISTS} lists, at most {most} crossings that wait or are drawn, and {listed} listed"),
    );
}

/// One rule of the drawing. The entity is `SimId(5)`.
struct Case {
    name: &'static str,
    /// The snapshots that the client has: cell, tick, and whether the entity
    /// is in it. A cell without a snapshot here is not in the player's set.
    shots: &'static [(u32, u64, bool)],
    /// Tick, source and target.
    crossings: &'static [(u64, u32, u32)],
    at: u64,
    /// Cell, tick and next tick.
    expected: Option<(u32, u64, Option<u64>)>,
}

const CASES: &[Case] = &[
    Case {
        name: "both cells arrived, before the crossing",
        shots: &[(1, 10, true), (1, 14, false), (2, 10, false), (2, 14, true)],
        crossings: &[(12, 1, 2)],
        at: 11,
        expected: Some((1, 10, None)),
    },
    Case {
        name: "both cells arrived, after the crossing",
        shots: &[
            (1, 10, true),
            (1, 14, false),
            (2, 10, false),
            (2, 14, true),
            (2, 18, true),
        ],
        crossings: &[(12, 1, 2)],
        at: 15,
        expected: Some((2, 14, Some(18))),
    },
    Case {
        name: "the first cell is lost",
        shots: &[(1, 10, true), (2, 10, false), (2, 14, true), (2, 18, true)],
        crossings: &[(12, 1, 2)],
        at: 16,
        expected: Some((1, 10, None)),
    },
    Case {
        name: "the second cell is lost",
        shots: &[
            (1, 10, true),
            (1, 14, false),
            (1, 18, false),
            (2, 10, false),
        ],
        crossings: &[(12, 1, 2)],
        at: 16,
        expected: Some((1, 10, None)),
    },
    Case {
        name: "the entity went back before the second cell arrived",
        shots: &[(1, 10, true), (1, 18, true), (2, 10, false), (2, 18, false)],
        crossings: &[(12, 1, 2), (15, 2, 1)],
        at: 13,
        expected: Some((1, 10, None)),
    },
    Case {
        name: "the second cell left the player's set",
        shots: &[(1, 10, true), (1, 14, false)],
        crossings: &[(12, 1, 2)],
        at: 15,
        expected: None,
    },
    Case {
        name: "the entity is gone from the second cell",
        shots: &[(1, 10, true), (1, 18, false), (2, 14, true), (2, 18, false)],
        crossings: &[(12, 1, 2)],
        at: 19,
        expected: None,
    },
    Case {
        name: "a crossing that no datagram listed",
        shots: &[(1, 10, true), (2, 10, false), (2, 14, true)],
        crossings: &[],
        at: 15,
        expected: Some((2, 14, None)),
    },
    Case {
        name: "in two cells at the same tick without a listed crossing",
        shots: &[(1, 10, true), (1, 14, true), (2, 10, false), (2, 14, true)],
        crossings: &[],
        at: 15,
        expected: Some((2, 14, None)),
    },
];

fn cases(probes: &mut Probes) {
    let entity = SimId(5);
    let mut wrong = Vec::new();
    for case in CASES {
        let mut rings: BTreeMap<CellId, ClientRing<Shot>> = BTreeMap::new();
        for (cell, tick, has) in case.shots {
            let ring = (rings.entry(CellId(*cell))).or_insert_with(|| ClientRing::new(1, 8));
            let ids = has.then_some(entity).into_iter().collect();
            let _ = ring.keep(Shot { tick: *tick, ids });
        }
        let cells: Vec<_> = rings.iter().map(|(cell, ring)| (*cell, ring)).collect();
        let entries = (case.crossings.iter())
            .map(|(tick, source, target)| Crossing {
                tick: *tick,
                source: CellId(*source),
                target: CellId(*target),
                entity,
                portal: None,
            })
            .collect();
        let mut crossings = ClientCrossings::default();
        crossings.receive(&CrossingRun { first: 1, entries });
        crossings.advance(&cells, 0);
        let found = drawn(entity, case.at, &crossings, &cells, Shot::has);
        let expected = case.expected.map(|(cell, tick, next)| Drawn {
            cell: CellId(cell),
            tick,
            next,
        });
        if found != expected {
            wrong.push(format!("{}: {found:?}, not {expected:?}", case.name));
        }
    }
    probes.check(
        "crossings: where an entity is drawn",
        "each rule of the drawing has the expected cell and snapshot",
        wrong.is_empty(),
        match wrong.is_empty() {
            true => format!("{} cases are right", CASES.len()),
            false => wrong.join("; "),
        },
    );
}
