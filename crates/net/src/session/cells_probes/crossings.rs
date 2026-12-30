//! The evidence for entities that go from one cell to another
//! (`crossings`): long runs in which the datagrams of single cells are lost,
//! and one small case for each rule of the drawing.

use std::collections::BTreeMap;

use sim::{CellId, SimId, SimRng};

use super::{number, universe, yes};
use crate::codec::{CELL_RING, Check, ClientRing, Held};
use crate::probes::Probes;
use crate::session::cells_msg::{
    CellChange, Cells, Crossing, CrossingRun, UniversePart, datagrams,
};
use crate::session::crossings::{ClientCrossings, CrossingList, Drawn, drawn};

pub(super) fn probes(probes: &mut Probes) {
    long_runs(probes);
    later_crossing(probes);
    cases(probes);
    hostile_lists(probes);
}

/// The entities in one cell at one tick, each with the tick of the state that
/// its row shows. This is an older one when the row waits.
#[derive(Debug, Clone, PartialEq)]
struct Shot {
    cell: CellId,
    tick: u64,
    rows: Vec<(SimId, u64)>,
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
    fn row(&self, id: SimId) -> Option<u64> {
        let row = self.rows.iter().find(|(row, _)| *row == id);
        row.map(|(_, since)| *since)
    }

    /// The tick of the newest state of `id` that the client has seen up to
    /// this shot, as `codec::CellRebuilt::newest` has it. `cells` are the
    /// client's.
    fn newest(&self, id: SimId, cells: &[(CellId, &ClientRing<Shot>)]) -> Option<u64> {
        let mut newest = self.row(id)?;
        let ring = cells.iter().find(|(cell, _)| *cell == self.cell);
        let earlier = ring
            .into_iter()
            .flat_map(|(_, ring)| ring.before(self.tick));
        for shot in earlier {
            if newest >= shot.tick {
                break;
            }
            newest = newest.max(shot.row(id).unwrap_or(0));
        }
        Some(newest)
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
    /// The third cell leaves the player's set and comes back, again and again.
    set_changes: bool,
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
    /// Crossings that the client was told although the player saw only one of
    /// the two cells.
    strange: u64,
    /// The most crossings that the host listed, and that one datagram had.
    listed: usize,
    told: usize,
    /// Datagrams that could not have every listed crossing, rows that waited,
    /// and changes of the player's set.
    later: u64,
    waited: u64,
    sets: u64,
    /// At the end every crossing is confirmed and every entity is drawn in
    /// its true cell.
    settled: bool,
}

const RUNS: [Run; 5] = [
    Run {
        name: "crossings: one of the two cells is lost for up to 500 ms",
        demand: "over at least 1,000 crossings each of 24 characters is drawn once in every frame, from a snapshot that has it, never at an earlier place than before, and in its true cell when nothing was lost",
        entities: 24,
        rarely: 30,
        ticks: 40_000,
        deaf: 0..0,
        jitter: 3,
        fits: true,
        set_changes: false,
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
        set_changes: false,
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
        set_changes: false,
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
        set_changes: false,
    },
    Run {
        name: "crossings: a cell that leaves the player's set and comes back",
        demand: "a character of the other two cells is drawn once in every frame, no character at an earlier place than before, each in its true cell when nothing was lost or changed for two seconds, and none in a cell that is not in the set",
        entities: 24,
        rarely: 30,
        ticks: 40_000,
        deaf: 0..0,
        jitter: 3,
        fits: true,
        set_changes: true,
    },
];

fn long_runs(probes: &mut Probes) {
    for (seed, run) in (81..).zip(&RUNS) {
        let found = play(run, seed);
        let right = found.crossings >= 1_000
            && found.lost > 100
            && found.compared > 1_000
            && found.waited > 1_000
            && found.later > 100
            && (found.sets > 20) == run.set_changes
            && found.absent == 0
            && found.settled
            && found.elsewhere == 0
            && found.early == 0
            && found.strange == 0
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

/// Whether the third cell is in the player's set. The first two always are.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Third {
    Out,
    /// Its keyframe is on its way, or the client's answer is.
    Loads,
    In,
}

/// The host's side of a run.
struct Host {
    /// The cells of each entity with the tick from which it is there.
    stays: Vec<Vec<(u64, CellId)>>,
    list: CrossingList,
    /// Every crossing that was listed, from number 1 on.
    all: Vec<Crossing>,
    /// Every datagram with this cell is lost up to this tick.
    lost: (CellId, u64),
    /// Cells that a crossing changed, and when, since the last send of them.
    due: Vec<(u64, CellId)>,
    third: Third,
    epochs: [u16; 3],
    /// What was sent of each cell by tick, and the newest of them that the
    /// client confirmed.
    sent: [BTreeMap<u64, Shot>; 3],
    confirmed: [Option<u64>; 3],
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
        let seen = |cell| cell != CELLS[2] || self.third == Third::In;
        self.list.add(crossing, seen);
        if seen(source) && seen(target) {
            self.all.push(crossing);
        }
        self.due.extend([(tick, source), (tick, target)]);
        // Datagrams are lost in the first half of every 16 seconds.
        if self.lost.1 < tick && tick % 2_000 < 1_000 {
            let cell = if yes(rng) { source } else { target };
            self.lost = (cell, tick + 1 + u64::from(rng.below(HALF_SECOND)));
        }
    }

    /// The third cell leaves the player's set or comes back. Returns its
    /// keyframe when it comes back.
    fn change_set(&mut self, tick: u64) -> Option<Shot> {
        if self.third != Third::Out {
            self.third = Third::Out;
            return None;
        }
        self.third = Third::Loads;
        self.epochs[2] += 1;
        self.confirmed[2] = Some(tick);
        let shot = self.shot(None, 2, tick);
        self.sent[2] = [(tick, shot.clone())].into();
        Some(shot)
    }

    /// The rows of a cell at `tick`. With `rng` one of three rows waits that
    /// may wait: the client has it, and it has no listed crossing.
    fn shot(&self, mut rng: Option<&mut SimRng>, at: usize, tick: u64) -> Shot {
        let base = self.confirmed[at].and_then(|confirmed| self.sent[at].get(&confirmed));
        let ids = (0..self.stays.len() as u32).map(SimId);
        let here = ids.filter(|id| self.stay(*id, tick).0 == CELLS[at]);
        let rows = here.map(|id| {
            let had = base.and_then(|base| base.row(id));
            let waits = |since: &u64| {
                tick - since < 200
                    && rng.as_mut().is_some_and(|rng| rng.below(3) == 0)
                    && !self.list.listed(tick).any(|crossing| crossing.entity == id)
            };
            (id, had.filter(waits).unwrap_or(tick))
        });
        Shot {
            cell: CELLS[at],
            tick,
            rows: rows.collect(),
        }
    }

    /// The datagrams of the send of `tick`, without those that are lost. The
    /// list can have crossings of later ticks, because the world went on.
    fn send(&mut self, rng: &mut SimRng, tick: u64, found: &mut Found) -> Vec<Vec<u8>> {
        // The third cell is idle and goes in every eighth send.
        let changed = |cell| (self.due.iter()).any(|(at, due)| *at <= tick && *due == cell);
        let goes = |cell: &CellId| match *cell == CELLS[2] {
            true => self.third == Third::In && (tick.is_multiple_of(8 * EVERY) || changed(*cell)),
            false => true,
        };
        let shots: Vec<(usize, Shot)> = (CELLS.iter().enumerate())
            .filter(|(_, cell)| goes(cell))
            .map(|(at, _)| (at, self.shot(Some(rng), at, tick)))
            .collect();
        let states: Vec<Vec<u8>> = (shots.iter())
            .map(|(_, shot)| {
                let rows = shot.rows.iter();
                let mut bytes = vec![shot.rows.len() as u8];
                bytes.extend(rows.flat_map(|(id, since)| [id.0 as u8, (tick - since) as u8]));
                // Two of these fit in a datagram, and three do not.
                bytes.resize(bytes.len().max(400), 0);
                bytes
            })
            .collect();
        self.due.retain(|(at, _)| *at > tick);
        let changes: Vec<CellChange> = (shots.iter().zip(&states))
            .map(|((at, shot), bytes)| CellChange {
                cell: shot.cell,
                epoch: self.epochs[*at],
                bytes,
            })
            .collect();
        let universe = UniversePart {
            tick,
            crossings: self.list.run(tick),
            ..UniversePart::default()
        };
        found.listed = found.listed.max(self.list.listed(u64::MAX).count());
        found.told = found.told.max(universe.crossings.entries.len());
        let told = universe.crossings.entries.len() as u64;
        found.later += (self.list.listed(u64::MAX).count() as u64).min(told + 1) - told;
        let mut payloads = datagrams(&universe, CELLS[0], &changes).payloads;
        let before = payloads.len();
        payloads.retain(|payload| {
            let cells = Cells::read(payload).expect("the host's own datagram");
            let has = |cell| cells.pieces.iter().any(|piece| piece.cell == cell);
            tick > self.lost.1 || !has(self.lost.0)
        });
        found.lost += (before - payloads.len()) as u64;
        for (at, shot) in shots {
            found.waited += shot.rows.iter().filter(|row| row.1 < tick).count() as u64;
            self.sent[at].insert(tick, shot);
            self.sent[at].retain(|at, _| at + 1_000 > tick);
        }
        payloads
    }
}

/// What is on its way to the client.
enum Down {
    Datagram(Vec<u8>),
    /// The third cell left the set, or came back with this keyframe.
    Set(Option<(u16, Shot)>),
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
        due: CELLS.map(|cell| (0, cell)).to_vec(),
        third: Third::In,
        epochs: [1; 3],
        sent: Default::default(),
        confirmed: [None; 3],
    };
    let mut rings = CELLS.map(|_| Some(ClientRing::<Shot>::new(1, CELL_RING)));
    let mut crossings = ClientCrossings::default();
    // What is on its way, by the tick at which it arrives and a number. The
    // client answers with its confirmations and with the epoch of the third
    // cell once it has it.
    let mut down: BTreeMap<(u64, u64), Down> = BTreeMap::new();
    let mut up: BTreeMap<u64, (u64, [Option<u64>; 3])> = BTreeMap::new();
    let mut loaded: BTreeMap<u64, u16> = BTreeMap::new();
    let (mut newest, mut clean_from, mut number) = (0, 0, 0);
    let mut places = vec![0; run.entities as usize];
    // The world goes on for up to 2 ticks before a send leaves.
    let mut leaves = 0;
    let end = run.ticks + 4 * u64::from(HALF_SECOND);
    for tick in 0..end {
        // The first second has no crossing, so that the client has every cell.
        let runs = tick > 125 && tick < run.ticks;
        if runs && rng.below(run.rarely) == 0 {
            host.cross(&mut rng, tick);
            found.crossings += 1;
        }
        let changes = run.set_changes
            && match host.third {
                Third::In => runs && rng.below(1_500) == 0,
                Third::Out => !runs || rng.below(300) == 0,
                Third::Loads => false,
            };
        if changes {
            let shot = host.change_set(tick);
            let shot = shot.map(|shot| (host.epochs[2], shot));
            let late = 1 + u64::from(rng.below(30));
            number += 1;
            down.insert((tick + WAY + late, number), Down::Set(shot));
            found.sets += 1;
            clean_from = tick + 250;
        }
        if tick.is_multiple_of(EVERY) {
            leaves = tick + u64::from(rng.below(3));
        }
        if tick == leaves {
            let lost = found.lost;
            for payload in host.send(&mut rng, tick / EVERY * EVERY, &mut found) {
                number += 1;
                let arrives = tick + WAY + u64::from(rng.below(run.jitter));
                down.insert((arrives, number), Down::Datagram(payload));
            }
            if found.lost > lost {
                clean_from = clean_from.max(tick + 250);
            }
        }
        while let Some(entry) = down.first_entry().filter(|entry| entry.key().0 <= tick) {
            match entry.remove() {
                Down::Set(None) => rings[2] = None,
                Down::Set(Some((epoch, shot))) => {
                    let mut ring = ClientRing::new(epoch, CELL_RING);
                    let _ = ring.keep(shot);
                    rings[2] = Some(ring);
                    loaded.insert(tick + WAY, epoch);
                }
                Down::Datagram(payload) => {
                    let cells = Cells::read(&payload).expect("the host's own datagram");
                    let at = cells.universe.tick;
                    newest = newest.max(at);
                    let run = &cells.universe.crossings;
                    crossings.receive(run);
                    let known = host.all.iter().skip(run.first.saturating_sub(1) as usize);
                    let same = run.entries.iter().zip(known).filter(|(a, b)| a == b);
                    found.strange += (run.entries.len() - same.count()) as u64;
                    for piece in &cells.pieces {
                        let ring = CELLS.iter().position(|cell| *cell == piece.cell);
                        let ring = &mut rings[ring.expect("one of the cells")];
                        let Some(ring) = ring.as_mut().filter(|ring| ring.epoch() == piece.epoch)
                        else {
                            continue;
                        };
                        let count = usize::from(piece.bytes[0]);
                        let rows = piece.bytes[1..].chunks(2).take(count);
                        let _ = ring.keep(Shot {
                            cell: piece.cell,
                            tick: at,
                            rows: rows
                                .map(|row| (SimId(u32::from(row[0])), at - u64::from(row[1])))
                                .collect(),
                        });
                    }
                }
            }
        }
        let cells: Vec<_> = (CELLS.into_iter().zip(&rings))
            .filter_map(|(cell, ring)| Some((cell, ring.as_ref()?)))
            .collect();
        let drawn_tick = newest.saturating_sub(BEHIND);
        let confirmed = crossings.confirmed() as usize;
        crossings.advance(&cells, drawn_tick);
        let applied = host.all.iter().take(crossings.confirmed() as usize);
        for crossing in applied.skip(confirmed) {
            let reached = (cells.iter())
                .filter(|(cell, _)| [crossing.source, crossing.target].contains(cell))
                .all(|(_, ring)| ring.newest().is_some_and(|shot| shot.tick >= crossing.tick));
            found.early += u64::from(!reached);
        }
        if !run.deaf.contains(&tick) && rng.below(20) > 0 {
            let ticks = (rings.each_ref()).map(|ring| Some(ring.as_ref()?.newest()?.tick));
            up.insert(tick + WAY, (crossings.confirmed(), ticks));
        }
        if let Some((number, ticks)) = up.remove(&tick) {
            host.list.confirm(number);
            for (at, tick) in ticks.into_iter().enumerate() {
                if tick.is_some_and(|tick| host.sent[at].contains_key(&tick)) {
                    host.confirmed[at] = host.confirmed[at].max(tick);
                }
            }
        }
        if loaded.remove(&tick) == Some(host.epochs[2]) && host.third == Third::Loads {
            host.third = Third::In;
        }
        if tick < 100 {
            continue;
        }
        found.frames += 1;
        let calm = tick > clean_from;
        let mut right = 0;
        for id in (0..run.entities).map(SimId) {
            let (cell, stay) = host.stay(id, drawn_tick);
            let in_set = cell != CELLS[2] || host.third == Third::In;
            let state = |shot: &Shot, id| shot.newest(id, &cells);
            let at = drawn(id, drawn_tick, &crossings, &cells, state);
            let Some(at) = at else {
                // An entity may not be drawn when it is in the third cell
                // while the player's set changes, or just was.
                let stays = &host.stays[id.0 as usize];
                let old = stays.partition_point(|(from, _)| from + 300 < tick);
                let was_there =
                    (stays[old.saturating_sub(1)..].iter()).any(|(_, cell)| *cell == CELLS[2]);
                found.missing += u64::from(in_set && (calm || !run.set_changes || !was_there));
                right += u32::from(!in_set);
                continue;
            };
            let ring = cells.iter().find(|(cell, _)| *cell == at.cell);
            let shown = |tick| {
                let shot = ring.and_then(|(_, ring)| ring.get(tick))?;
                shot.newest(id, &cells)
            };
            let now = shown(at.tick);
            let next = at.next.map(shown);
            found.absent += u64::from(now.is_none() || next.is_some_and(|next| next <= now));
            // Every entity goes one step in each tick, so its place is the
            // tick of its state, and between two states it is the drawn tick.
            let place = match at.next {
                Some(_) => drawn_tick,
                None => now.unwrap_or(0),
            };
            let before = std::mem::replace(&mut places[id.0 as usize], place);
            found.back += u64::from(place < before);
            found.furthest = found.furthest.max(before.saturating_sub(place));
            // A stay between two sends is in no snapshot.
            let sent = stay.start.next_multiple_of(EVERY) < stay.end;
            right += u32::from(in_set && cell == at.cell);
            if sent && calm {
                found.compared += 1;
                found.elsewhere += u64::from(!in_set || cell != at.cell);
            }
        }
        found.settled = right == run.entities && host.list.listed(u64::MAX).count() == 0;
    }
    found
}

/// A crossing after the snapshot of a datagram. The host's world went on
/// while the datagram was made.
fn later_crossing(probes: &mut Probes) {
    let mut list = CrossingList::default();
    for (tick, entity) in [(98, 1), (102, 2)] {
        let crossing = Crossing {
            tick,
            source: CELLS[0],
            target: CELLS[1],
            entity: SimId(entity),
            portal: None,
        };
        list.add(crossing, |_| true);
    }
    // What a client reads in the datagram of `tick`, and what it confirms
    // when it has both cells up to that tick.
    let mut crossings = ClientCrossings::default();
    let mut rings = [CELLS[0], CELLS[1]].map(|cell| (cell, ClientRing::<Shot>::new(1, 8)));
    let mut told = |tick| {
        let universe = UniversePart {
            tick,
            crossings: list.run(tick),
            ..UniversePart::default()
        };
        let mut bytes = Vec::new();
        universe.put(&mut bytes);
        let run = Cells::read(&bytes).expect("the host's own datagram");
        let run = run.universe.crossings;
        crossings.receive(&run);
        for (cell, ring) in &mut rings {
            let _ = ring.keep(Shot {
                cell: *cell,
                tick,
                rows: Vec::new(),
            });
        }
        let cells = rings.each_ref().map(|(cell, ring)| (*cell, ring));
        crossings.advance(&cells, 0);
        let ticks: Vec<u64> = run.entries.iter().map(|crossing| crossing.tick).collect();
        (ticks, list.listed(tick).count(), crossings.confirmed())
    };
    let found = [told(100), told(104)];
    probes.check(
        "crossings: one that is newer than the datagram",
        "the datagram of tick 100 does not have the crossing of tick 102, and the client does not confirm it; the datagram of tick 104 has it with its own tick",
        found == [(vec![98], 1, 1), (vec![98, 102], 2, 2)],
        format!("ticks, listed crossings, confirmed: {found:?}"),
    );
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
        let _ = ring.keep(Shot {
            cell: CellId(4),
            tick,
            rows: vec![(SimId(rng.below(9)), tick)],
        });
        let cells = [(CellId(rng.below(3)), &ring), (CellId(4), &ring)];
        crossings.advance(&cells, tick.saturating_sub(4));
        most = most.max(crossings.entities().count());
        back += u32::from(crossings.confirmed() < confirmed);
        let first = crossings.entities().next();
        let _ = first.and_then(|id| drawn(id, tick, &crossings, &cells, Shot::row));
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
        listed = listed.max(list.listed(tick).count());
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
    /// The snapshots that the client has: cell, tick, and the tick of the
    /// newest state that it shows of the entity, or 0 when it does not have
    /// it. A cell without a snapshot here is not in the player's set.
    shots: &'static [(u32, u64, u64)],
    /// Tick, source and target.
    crossings: &'static [(u64, u32, u32)],
    at: u64,
    /// Cell, tick and next tick.
    expected: Option<(u32, u64, Option<u64>)>,
}

const CASES: &[Case] = &[
    Case {
        name: "both cells arrived, before the crossing",
        shots: &[(1, 10, 10), (1, 14, 0), (2, 10, 0), (2, 14, 14)],
        crossings: &[(12, 1, 2)],
        at: 11,
        expected: Some((1, 10, None)),
    },
    Case {
        name: "both cells arrived, after the crossing",
        shots: &[
            (1, 10, 10),
            (1, 14, 0),
            (2, 10, 0),
            (2, 14, 14),
            (2, 18, 18),
        ],
        crossings: &[(12, 1, 2)],
        at: 15,
        expected: Some((2, 14, Some(18))),
    },
    Case {
        name: "the first cell is lost",
        shots: &[(1, 10, 10), (2, 10, 0), (2, 14, 14), (2, 18, 18)],
        crossings: &[(12, 1, 2)],
        at: 16,
        expected: Some((1, 10, None)),
    },
    Case {
        name: "the second cell is lost",
        shots: &[(1, 10, 10), (1, 14, 0), (1, 18, 0), (2, 10, 0)],
        crossings: &[(12, 1, 2)],
        at: 16,
        expected: Some((1, 10, None)),
    },
    Case {
        name: "the entity went back before the second cell arrived",
        shots: &[(1, 10, 10), (1, 18, 18), (2, 10, 0), (2, 18, 0)],
        crossings: &[(12, 1, 2), (15, 2, 1)],
        at: 13,
        expected: Some((1, 10, None)),
    },
    Case {
        name: "the second cell left the player's set",
        shots: &[(1, 10, 10), (1, 14, 0)],
        crossings: &[(12, 1, 2)],
        at: 15,
        expected: None,
    },
    Case {
        name: "the entity is gone from the second cell",
        shots: &[(1, 10, 10), (1, 18, 0), (2, 14, 14), (2, 18, 0)],
        crossings: &[(12, 1, 2)],
        at: 19,
        expected: None,
    },
    Case {
        name: "a crossing that no datagram listed",
        shots: &[(1, 10, 10), (2, 10, 0), (2, 14, 14)],
        crossings: &[],
        at: 15,
        expected: Some((2, 14, None)),
    },
    Case {
        name: "in two cells at the same tick without a listed crossing",
        shots: &[(1, 10, 10), (1, 14, 14), (2, 10, 0), (2, 14, 14)],
        crossings: &[],
        at: 15,
        expected: Some((2, 14, None)),
    },
    Case {
        name: "a row that waits is no place to go to",
        shots: &[(1, 10, 10), (1, 14, 10), (1, 18, 10), (1, 22, 22)],
        crossings: &[],
        at: 11,
        expected: Some((1, 10, Some(22))),
    },
    Case {
        name: "a row that waits, and no newer one",
        shots: &[(1, 10, 10), (1, 14, 10), (1, 18, 10)],
        crossings: &[],
        at: 15,
        expected: Some((1, 14, None)),
    },
];

fn cases(probes: &mut Probes) {
    let entity = SimId(5);
    let mut wrong = Vec::new();
    for case in CASES {
        let mut rings: BTreeMap<CellId, ClientRing<Shot>> = BTreeMap::new();
        for (cell, tick, since) in case.shots {
            let ring = (rings.entry(CellId(*cell))).or_insert_with(|| ClientRing::new(1, 8));
            let row = (*since > 0).then_some((entity, *since));
            let _ = ring.keep(Shot {
                cell: CellId(*cell),
                tick: *tick,
                rows: row.into_iter().collect(),
            });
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
        let found = drawn(entity, case.at, &crossings, &cells, Shot::row);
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
