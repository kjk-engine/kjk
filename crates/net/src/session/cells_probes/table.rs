//! A host and a client with several active cells over two links that lose,
//! delay and limit their packets. They use the parts of the cell form
//! together: the states and views of a cell, the choice of the rows, the
//! datagrams, the fragments, the parts of a keyframe and the confirmations.
//! The server and the client of a session do not do so yet.

use std::collections::{BTreeMap, VecDeque};

use sim::{CellId, SimId, SimRng, TickInput};

use super::super::probes::{conditions, explored};
use super::sends::Running;
use crate::codec::{
    CLIENT_RING, CellRebuilt, CellState, ClientRing, Confirmed, RowCache, ServerRing, encode_state,
};
use crate::link::Link;
use crate::netem::{Conditions, Shaper};
use crate::probes::Probes;
use crate::session::cells_msg::{
    CellActivate, CellChange, CellCommands, CellConfirm, CellLoaded, Cells, UniversePart, datagrams,
};
use crate::session::cells_rows::{CellRows, Skips, Wish, choose_rows};
use crate::session::msg::{CommandRun, Message, Payload, put_cell_seats};
use crate::session::parts::{Assembly, Fragments, HalfRate, Kind, Large, Sender};
use crate::wire::frame;
use crate::{NetTime, Peer};

/// The virtual time between two turns, between two ticks, and between two
/// datagrams of one send.
const TURN_US: u64 = 1_000;
const TICK_US: u64 = 8_000;
const BETWEEN_US: u64 = 2_000;
/// Ticks between two sends.
const EVERY: u64 = 4;
/// The host answers a client that has no snapshot with another keyframe after
/// this time.
const AGAIN_US: u64 = 2_000_000;
const OWN: CellId = CellId(1);

pub(super) fn probes(probes: &mut Probes) {
    notice_passes_other_cell(probes, 1, 50);
    notice_passes_other_cell(probes, 1, 150);
    notice_passes_other_cell(probes, 1, 5);
    notice_passes_other_cell(probes, 10, 50);
    lossy_link(probes);
}

/// One cell of the player's set on the host.
struct HostCell {
    running: Running,
    epoch: u16,
    /// What the client was sent, by tick.
    views: ServerRing<CellState>,
    confirmed: Confirmed,
    skips: Skips,
    large: Large,
    keyframe_at: Option<NetTime>,
    keyframes: u32,
    loaded: bool,
}

/// One cell of the player's set on the client.
struct ClientCell {
    ring: ClientRing<CellRebuilt>,
    fragments: Fragments,
    parts: Assembly<u64>,
    /// When it last rebuilt a snapshot, and its longest wait for the next one
    /// since `Table::watch`.
    rebuilt_at: Option<NetTime>,
    longest_wait_us: u64,
    rebuilt: u32,
}

struct Table {
    now: NetTime,
    tick: u64,
    links: [Link; 2],
    /// From the host to the client, and back.
    ways: [Shaper; 2],
    cells: Vec<HostCell>,
    half: HalfRate,
    paced: VecDeque<Vec<u8>>,
    paced_at: NetTime,
    /// The worlds stand still. Only their tick changes.
    frozen: bool,
    client: BTreeMap<CellId, ClientCell>,
    run: CommandRun,
    notice_at: Option<NetTime>,
    errors: BTreeMap<&'static str, u32>,
    /// The longest queue of datagrams that waited for each other.
    queued: usize,
    /// Bytes of all datagrams, and of the campaign's part in them.
    bytes: [usize; 2],
}

/// Every tenth entity is hidden from the player, as if by a mist. The player's
/// body always goes, and the others by their distance.
fn wish(id: SimId, body: Option<SimId>) -> Wish {
    match id {
        id if Some(id) == body => Wish::Always,
        SimId(id) if id % 10 == 7 => Wish::Hidden,
        SimId(id) => Wish::Near((id * 7_919 % 1_000) as f32),
    }
}

impl Table {
    fn new(down: Conditions) -> Table {
        let up = Conditions {
            rate_bps: None,
            seed: down.seed + 1,
            ..down
        };
        Table {
            now: NetTime(0),
            tick: 0,
            links: [(); 2].map(|()| Link::new(5, NetTime(0))),
            ways: [Shaper::new(down, 1), Shaper::new(up, 2)],
            cells: Vec::new(),
            half: HalfRate::default(),
            paced: VecDeque::new(),
            paced_at: NetTime(0),
            frozen: false,
            client: BTreeMap::new(),
            run: CommandRun::default(),
            notice_at: None,
            errors: BTreeMap::new(),
            queued: 0,
            bytes: [0; 2],
        }
    }

    /// Takes a cell with `wanderers` creatures and about `known` bytes of
    /// explored map into the player's set.
    fn activate(&mut self, id: u32, wanderers: u32, known: usize) {
        let mut running = Running::new(id, wanderers);
        let mut snapshot = running.world.snapshot();
        snapshot.explored = explored(known, u64::from(id));
        snapshot.tick = self.tick;
        running.restore(&snapshot);
        let epoch = self.cells.len() as u16 + 1;
        let activate = CellActivate {
            cell: running.id,
            epoch,
            adopt: false,
            tick: self.tick,
            frame: sim::read_cell_frame(&running.frame).expect("the cell's own frame"),
            portals: Vec::new(),
            level: None,
        };
        self.tell(0, &Message::CellActivate(Box::new(activate)));
        self.cells.push(HostCell {
            running,
            epoch,
            views: ServerRing::new(epoch),
            confirmed: Confirmed::default(),
            skips: Skips::new(),
            large: Large::default(),
            keyframe_at: None,
            keyframes: 0,
            loaded: false,
        });
    }

    /// Sends a message of the host (0) or the client (1).
    fn tell(&mut self, from: usize, message: &Message<'_>) {
        let sent = self.links[from].send_reliable(&message.to_bytes());
        sent.expect("the window has room for a message");
    }

    fn error(&mut self, what: &'static str) {
        *self.errors.entry(what).or_default() += 1;
    }

    fn run(&mut self, us: u64) {
        let end = self.now.plus(us);
        while self.now < end {
            self.now = self.now.plus(TURN_US);
            self.client_hears();
            self.host_hears();
            if self.now.0.is_multiple_of(TICK_US) {
                self.step();
                if self.tick.is_multiple_of(EVERY) {
                    self.send();
                }
                self.command();
            }
            if self.now >= self.paced_at
                && let Some(payload) = self.paced.pop_front()
            {
                let queued = self.links[0].queue_unreliable(frame::CELLS, &payload);
                queued.expect("a payload of the right size");
                self.paced_at = self.now.plus(BETWEEN_US);
            }
            for cell in &mut self.cells {
                match cell.running.id {
                    OWN => cell.large.send(&mut self.links[0]),
                    _ => (cell.large).send_beside(self.now, &mut self.half, &mut self.links[0]),
                };
            }
            for (link, way) in self.links.iter_mut().zip(&mut self.ways) {
                while let Some(packet) = link.poll_transmit(self.now) {
                    way.send(self.now, Peer::Local(1), &packet);
                }
            }
        }
    }

    // -----------------------------------------------------------------
    // The host.

    fn step(&mut self) {
        self.tick += 1;
        for cell in &mut self.cells {
            match self.frozen {
                true => cell.running.stand(self.tick),
                false => cell.running.step(self.tick, &TickInput::default()),
            }
        }
    }

    /// One send: a keyframe for each cell of which the client has nothing, and
    /// the changes of the others.
    fn send(&mut self) {
        let (now, tick) = (self.now, self.tick);
        let mut ready: Vec<&mut HostCell> = (self.cells.iter_mut())
            .filter(|cell| cell.large.base_ready())
            .collect();
        let mut rows: Vec<CellRows> = (ready.iter_mut())
            .map(|cell| {
                let body = (cell.running.id == OWN).then_some(SimId(0));
                let ids = cell.running.state.parts.entities.iter();
                CellRows {
                    now: &cell.running.state,
                    base: cell.views.baseline(&cell.confirmed),
                    wishes: ids.map(|row| wish(row.id, body)).collect(),
                    skips: &mut cell.skips,
                }
            })
            .collect();
        let chosen = choose_rows(&mut rows);
        let views: Vec<CellState> = (rows.iter().zip(&chosen))
            .map(|(cell, picks)| cell.now.view(cell.base, picks))
            .collect();
        let mut cache = RowCache::default();
        let encoded: Vec<(bool, Vec<u8>)> = (rows.iter().zip(&views))
            .map(|(cell, view)| {
                let mut bytes = Vec::new();
                encode_state(view, cell.base, &mut cache, &mut bytes);
                let nobody = TickInput::default();
                put_cell_seats(&mut bytes, &nobody, &nobody, None);
                (cell.base.is_none(), bytes)
            })
            .collect();
        drop(cache);
        drop(rows);
        let changes: Vec<CellChange> = (ready.iter().zip(&encoded))
            .filter(|(_, (keyframe, _))| !keyframe)
            .map(|(cell, (_, bytes))| CellChange {
                cell: cell.running.id,
                epoch: cell.epoch,
                bytes,
            })
            .collect();
        let universe = UniversePart {
            tick,
            every: EVERY as u8,
            time_ms: tick * 8,
            ..UniversePart::default()
        };
        let made = datagrams(&universe, OWN, &changes);
        let mut head = Vec::new();
        universe.put(&mut head);
        self.bytes[0] += made.payloads.iter().map(Vec::len).sum::<usize>();
        self.bytes[1] += made.payloads.len() * head.len();
        for ((cell, view), (keyframe, bytes)) in ready.iter_mut().zip(views).zip(encoded) {
            cell.views.push(view);
            if keyframe || made.large.contains(&cell.running.id) {
                cell.large.start(Sender {
                    cell: cell.running.id.0,
                    epoch: cell.epoch,
                    tick,
                    bytes,
                    kind: if keyframe {
                        Kind::Keyframe
                    } else {
                        Kind::Difference
                    },
                });
            }
            if keyframe {
                cell.confirmed = Confirmed(Some((cell.epoch, tick)));
                cell.keyframe_at = Some(now);
                cell.keyframes += 1;
            }
        }
        self.paced.extend(made.payloads);
        self.queued = self.queued.max(self.paced.len());
    }

    fn host_hears(&mut self) {
        while let Some(packet) = self.ways[1].pop_due(self.now) {
            let Ok(received) = self.links[0].receive(self.now, &packet.bytes) else {
                continue;
            };
            for frame in received.frames() {
                match CellCommands::read(frame.payload) {
                    Ok(commands) => self.confirms(&commands.confirms),
                    Err(_) => self.error("commands not read"),
                }
            }
            for cell in &mut self.cells {
                cell.large.heard(&self.links[0]);
            }
        }
        for message in self.links[0].take_messages() {
            let Ok(Message::CellLoaded(loaded)) = Message::decode(&message) else {
                continue;
            };
            for cell in &mut self.cells {
                let view = cell.views.get(loaded.tick);
                cell.loaded |= loaded.epoch == cell.epoch
                    && view.is_some_and(|view| view.check == loaded.check);
            }
        }
    }

    fn confirms(&mut self, confirms: &[CellConfirm]) {
        for confirm in confirms {
            let Some(cell) = (self.cells.iter_mut()).find(|cell| {
                (cell.running.id, cell.epoch) == (confirm.cell, confirm.epoch)
                    && cell.large.base_ready()
            }) else {
                continue;
            };
            let again = (cell.keyframe_at).is_none_or(|at| self.now.since(at) >= AGAIN_US);
            match confirm.tick {
                Some(tick) => {
                    cell.views.confirm(&mut cell.confirmed, cell.epoch, tick);
                }
                None if again => cell.confirmed = Confirmed::default(),
                None => {}
            }
        }
    }

    // -----------------------------------------------------------------
    // The client.

    fn client_hears(&mut self) {
        while let Some(packet) = self.ways[0].pop_due(self.now) {
            let received = self.links[1].receive(self.now, &packet.bytes);
            let frames: Vec<_> = (received.iter())
                .flat_map(|received| received.frames())
                .collect();
            for frame in frames {
                let Ok(cells) = Cells::read(frame.payload) else {
                    self.error("datagram not read");
                    continue;
                };
                let tick = cells.universe.tick;
                for piece in &cells.pieces {
                    let Some(cell) = self.client.get_mut(&piece.cell) else {
                        continue;
                    };
                    match piece.join(tick, &mut cell.fragments) {
                        Ok(Some(whole)) => {
                            let bytes = whole.into_owned();
                            self.rebuild(piece.cell, piece.epoch, tick, &bytes);
                        }
                        Ok(None) => {}
                        Err(_) => self.error("fragment"),
                    }
                }
            }
            let messages: Vec<Vec<u8>> = self.links[1].take_messages().collect();
            for message in messages {
                self.client_told(&message);
            }
        }
    }

    fn client_told(&mut self, message: &[u8]) {
        match Message::decode(message) {
            Ok(Message::CellActivate(told)) => {
                let cell = ClientCell {
                    ring: ClientRing::new(told.epoch, CLIENT_RING),
                    fragments: Fragments::default(),
                    parts: Assembly::default(),
                    rebuilt_at: None,
                    longest_wait_us: 0,
                    rebuilt: 0,
                };
                self.client.insert(told.cell, cell);
            }
            Ok(Message::CellSnapshot(part)) => {
                let id = CellId(part.cell);
                let whole = (self.client.get_mut(&id))
                    .and_then(|cell| cell.parts.take(part.tick, &part.part));
                if let Some(whole) = whole {
                    self.rebuild(id, part.epoch, part.tick, &whole);
                }
            }
            Ok(Message::Notice(_)) => self.notice_at = Some(self.now),
            _ => self.error("message not read"),
        }
    }

    fn rebuild(&mut self, id: CellId, epoch: u16, tick: u64, bytes: &[u8]) {
        let Some(cell) = self.client.get_mut(&id) else {
            return;
        };
        let payload = Payload::read_cell(epoch, tick, bytes)
            .and_then(|payload| payload.read_seats(&TickInput::default()).map(|_| payload));
        let Ok(payload) = payload else {
            self.error("snapshot not read");
            return;
        };
        let first = cell.ring.is_empty();
        let made = (cell.ring.receive_cell(id.0, payload.header, payload.packed))
            .map(|made| made.state.check)
            .map_err(|error| error.kind());
        match made {
            Ok(check) => {
                let before = cell.rebuilt_at.replace(self.now);
                let wait = before.map_or(0, |before| self.now.since(before));
                cell.longest_wait_us = cell.longest_wait_us.max(wait);
                cell.rebuilt += 1;
                if first {
                    let loaded = CellLoaded {
                        cell: id,
                        epoch,
                        tick,
                        check,
                    };
                    self.tell(1, &Message::CellLoaded(loaded));
                }
            }
            Err(what) => self.error(what),
        }
    }

    /// The client's frame with its commands and what it confirms.
    fn command(&mut self) {
        if self.client.is_empty() {
            return;
        }
        self.run = CommandRun::default();
        self.run.push(self.tick, sim::Command::default(), 0);
        let confirms = (self.client.iter())
            .map(|(id, cell)| CellConfirm {
                cell: *id,
                epoch: cell.ring.epoch(),
                tick: cell.ring.newest().map(|made| made.state.tick),
                mask: 0,
            })
            .collect();
        let commands = CellCommands {
            crossings: 0,
            confirms,
            cell: OWN,
            run: self.run,
        };
        let mut bytes = Vec::new();
        commands.put(&mut bytes);
        let queued = self.links[1].queue_unreliable(frame::CELL_COMMANDS, &bytes);
        queued.expect("a frame of the right size");
    }

    /// Starts to measure the longest wait of `cell`.
    fn watch(&mut self, cell: CellId) {
        let cell = self.client.get_mut(&cell).expect("a cell of the client");
        cell.rebuilt_at = Some(self.now);
        cell.longest_wait_us = 0;
    }

    /// Runs until the client rebuilt `cell` once, for at most `us`. Returns
    /// how long that needed, in milliseconds.
    fn until_rebuilt(&mut self, cell: u32, us: u64) -> Option<u64> {
        let from = self.now;
        while self.now.since(from) < us {
            self.run(TURN_US);
            if (self.client.get(&CellId(cell))).is_some_and(|cell| cell.rebuilt > 0) {
                return Some(self.now.since(from) / 1_000);
            }
        }
        None
    }

    /// The rows in which the client's newest snapshots differ from the host's
    /// cells, without the hidden ones.
    fn different_rows(&self) -> usize {
        let mut different = 0;
        for cell in &self.cells {
            let host = (cell.running.state.parts.entities.iter())
                .filter(|row| wish(row.id, None) != Wish::Hidden);
            let newest = (self.client.get(&cell.running.id)).and_then(|cell| cell.ring.newest());
            let client = newest.map_or(&[][..], |made| &made.state.parts.entities);
            let host: Vec<_> = host.collect();
            different += host.len().abs_diff(client.len());
            different += host.iter().zip(client).filter(|(a, b)| **a != *b).count();
        }
        different
    }
}

/// Another cell's keyframe of 300 KiB goes to the player while the cell of
/// the player's body runs, over a link of `mbps` that delays each packet by
/// `delay_ms`.
fn notice_passes_other_cell(probes: &mut Probes, mbps: u64, delay_ms: u64) {
    let mut table = Table::new(Conditions {
        rate_bps: Some(mbps * 1_000_000),
        ..conditions(delay_ms, 0, 0, 1)
    });
    table.activate(OWN.0, 60, 0);
    let first = table.until_rebuilt(OWN.0, 3_000_000);
    table.run(2_000_000);
    table.watch(OWN);
    table.activate(2, 12, 300 << 10);
    table.run(1_000_000);
    let told = table.now;
    table.tell(0, &Message::Notice("over here".into()));
    let keyframe = table.until_rebuilt(2, 20_000_000).map(|ms| ms + 1_000);
    table.run(2_000_000);
    let notice = table.notice_at.map(|at| at.since(told) / 1_000);
    let wait = table.client[&OWN].longest_wait_us / 1_000;
    probes.check(
        &format!("cells: a keyframe of another cell at {mbps} Mbps and {delay_ms} ms"),
        "while 300 KiB go for another cell in at most 5 s, a notice arrives within 1.5 s, and the body's cell is never without a new snapshot for more than 150 ms",
        first.is_some()
            && keyframe.is_some_and(|ms| ms > 1_100 && ms <= 5_000)
            && notice.is_some_and(|ms| ms <= 1_500)
            && wait <= 150
            && table.errors.is_empty(),
        format!(
            "keyframe after {keyframe:?} ms, notice after {notice:?} ms, the longest wait in the body's cell {wait} ms, errors: {:?}",
            table.errors
        ),
    );
}

/// Three cells over a link that loses, delays, repeats and reorders packets.
/// The client loses all snapshots of the second cell once.
fn lossy_link(probes: &mut Probes) {
    let mut rng = SimRng::new(67, 1);
    let mut table = Table::new(Conditions {
        dup_ppm: 5_000,
        reorder_ppm: 10_000,
        rate_bps: Some(6_000_000),
        seed: u64::from(rng.next_u32()),
        ..conditions(50, 10, 5, 3)
    });
    for (id, wanderers) in [(OWN.0, 60), (2, 100), (3, 12)] {
        table.activate(id, wanderers, 0);
        table.run(3_000_000);
    }
    table.run(20_000_000);
    let second = table.client.get_mut(&CellId(2)).expect("the second cell");
    let epoch = second.ring.epoch();
    second.ring.begin_epoch(epoch, None);
    table.run(10_000_000);
    let moving = table.different_rows();
    table.frozen = true;
    table.run(4_000_000);
    let still = table.different_rows();
    let loaded = table.cells.iter().all(|cell| cell.loaded);
    let keyframes: Vec<u32> = table.cells.iter().map(|cell| cell.keyframes).collect();
    let rebuilt: Vec<u32> = table.client.values().map(|cell| cell.rebuilt).collect();
    let wrong: Vec<_> = (table.errors.iter())
        .filter(|(what, _)| !["no baseline", "stale"].contains(what))
        .collect();
    probes.check(
        "cells: three cells over a lossy link",
        "with 5% loss in bursts every snapshot that is rebuilt has the right check, a cell whose snapshots the client lost gets one more keyframe, and once the worlds stand still the client has every row of every cell",
        wrong.is_empty()
            && loaded
            && keyframes == [1, 2, 1]
            && moving > 0
            && still == 0
            && rebuilt.iter().all(|rebuilt| *rebuilt > 400),
        format!(
            "{rebuilt:?} snapshots rebuilt, {keyframes:?} keyframes, {moving} different rows while the worlds ran, {still} after they stood still, at most {} datagrams waited, the campaign's part is {:.2}% of the bytes, errors: {:?}",
            table.queued,
            100.0 * table.bytes[1] as f64 / table.bytes[0] as f64,
            table.errors
        ),
    );
}
