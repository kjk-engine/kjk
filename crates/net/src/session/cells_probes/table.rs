//! A host and a client with several active cells over two links that lose,
//! delay and limit their packets. They use the parts of the cell form
//! together: the states and views of a cell, the choice of the rows, the
//! datagrams, the fragments, the parts of a keyframe, the confirmations, the
//! place from which an entity is drawn, new portals and the hold.
//!
//! The sessions of `universe_host` check the real server with a client that
//! draws nothing. These probes also check from which cell an entity is drawn.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use sim::{CellId, Portal, SimId, SimRng, TickInput};

use super::super::probes::{conditions, explored};
use super::portal;
use super::sends::Running;
use super::viewer::{Past, bytes_of};
use crate::codec::{
    CELL_RING, CellRebuilt, CellState, ClientRing, Confirmed, RowCache, ServerRing,
};
use crate::link::Link;
use crate::netem::{Conditions, Shaper};
use crate::probes::Probes;
use crate::session::cells_msg::{
    CellActivate, CellChange, CellCommands, CellConfirm, CellJoin, CellLoaded, CellNotice, Cells,
    UniversePart, datagrams,
};
use crate::session::cells_rows::{
    CellRows, Estimates, MAX_STATE_AGE, OWN_BYTES, Skips, Wish, choose_rows,
};
use crate::session::crossings::{ClientCrossings, drawn};
use crate::session::msg::{CommandRun, Message, Payload, cells_hold, read_cells_hold};
use crate::session::parts::{Assembly, HalfRate, Kind, Large, Sender};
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
/// Ticks from the newest snapshot to the one that is drawn.
const BEHIND: u64 = 16;
/// The time between two sounds of a steady stream.
const SOUND_US: u64 = 100_000;
const OWN: CellId = CellId(1);

pub(super) fn probes(probes: &mut Probes) {
    notice_passes_other_cells(probes, 1, 50, 1);
    notice_passes_other_cells(probes, 1, 150, 1);
    notice_passes_other_cells(probes, 1, 5, 1);
    notice_passes_other_cells(probes, 10, 50, 1);
    notice_passes_other_cells(probes, 1, 50, 3);
    notice_passes_other_cells(probes, 10, 50, 3);
    lossy_link(probes);
}

/// One cell of the player's set on the host.
struct HostCell {
    running: Running,
    epoch: u16,
    /// The cell's world in the sends of the last seconds.
    past: Past,
    /// What the client was sent, by tick.
    views: ServerRing<CellState>,
    confirmed: Confirmed,
    skips: Skips,
    large: Large,
    /// When the last keyframe went, and the tick of its snapshot.
    keyframe_at: Option<NetTime>,
    keyframe_tick: u64,
    keyframes: u32,
    loaded: bool,
}

impl HostCell {
    /// Keeps the world of `tick`, to compare the client's snapshots with it. A
    /// keyframe can need longer than the seconds that are kept.
    fn keep_world(&mut self, tick: u64) {
        let mut world = self.running.world.snapshot();
        world.tick = tick;
        self.past.add(self.running.state.clone(), world);
        let old = tick.saturating_sub(2 * MAX_STATE_AGE);
        self.past.forget(old, self.keyframe_tick);
    }
}

/// One cell of the player's set on the client.
struct ClientCell {
    portals: Vec<Portal>,
    ring: ClientRing<CellRebuilt>,
    join: CellJoin,
    parts: Assembly<u64>,
    /// When it last rebuilt a snapshot, and its longest wait for the next one
    /// since `Table::watch`.
    rebuilt_at: Option<NetTime>,
    longest_wait_us: u64,
    rebuilt: u32,
    /// The tick of the state in which each entity was drawn last.
    drawn: BTreeMap<SimId, u64>,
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
    /// The host holds its world after this tick. The flag says whether it told
    /// the client.
    hold: Option<(u64, bool)>,
    /// The host sends a sound of the body's cell every `SOUND_US`.
    sounds: bool,
    client: BTreeMap<CellId, ClientCell>,
    run: CommandRun,
    notice_at: Option<NetTime>,
    /// When the client heard the last sound, how many it heard, and the
    /// longest time between two.
    sound_at: Option<NetTime>,
    heard: u32,
    longest_silence_us: u64,
    /// What the client had when it was told to hold: the tick, and whether
    /// every cell was as the host's at that tick.
    held: Option<(u64, bool)>,
    /// The oldest state that was drawn, in ticks.
    oldest_drawn: u64,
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
        id if hidden(id) => Wish::Hidden,
        SimId(id) => Wish::Near((id * 7_919 % 1_000) as f32),
    }
}

fn hidden(id: SimId) -> bool {
    id.0 % 10 == 7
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
            hold: None,
            sounds: false,
            client: BTreeMap::new(),
            run: CommandRun::default(),
            notice_at: None,
            sound_at: None,
            heard: 0,
            longest_silence_us: 0,
            held: None,
            oldest_drawn: 0,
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
        self.cells.push(HostCell {
            running,
            epoch,
            past: Past::default(),
            views: ServerRing::with_capacity(epoch, CELL_RING),
            confirmed: Confirmed::default(),
            skips: Skips::default(),
            large: Large::default(),
            keyframe_at: None,
            keyframe_tick: 0,
            keyframes: 0,
            loaded: false,
        });
        self.tell_portals(self.cells.len() - 1, Vec::new());
    }

    /// Tells the client the portals of the cell at `at`. The first time this
    /// takes the cell into the player's set.
    fn tell_portals(&mut self, at: usize, portals: Vec<Portal>) {
        let cell = &self.cells[at];
        let activate = CellActivate {
            cell: cell.running.id,
            epoch: cell.epoch,
            adopt: false,
            tick: self.tick,
            frame: sim::read_cell_frame(&cell.running.frame).expect("the cell's own frame"),
            portals,
            level: None,
        };
        self.tell(0, &Message::CellActivate(Box::new(activate)));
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
                if self.hold.is_none() {
                    self.step();
                    if self.tick.is_multiple_of(EVERY) {
                        self.send();
                    }
                }
                self.command();
                self.draw();
            }
            if self.sounds && self.now.0.is_multiple_of(SOUND_US) {
                let sound = sim::notice::Sound::new(7, "c_tach_bat1");
                let notice = CellNotice {
                    cell: OWN,
                    epoch: self.cells[0].epoch,
                    message: Box::new(Message::Sound(sound)),
                };
                self.tell(0, &Message::CellNotice(notice));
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
            if let Some((tick, false)) = self.hold
                && !self.cells.iter().any(|cell| cell.large.sending())
            {
                let payload = &cells_hold(tick);
                self.tell(0, &Message::Hold { payload });
                self.hold = Some((tick, true));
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
        for cell in &mut self.cells {
            cell.keep_world(tick);
        }
        let mut ready: Vec<&mut HostCell> = (self.cells.iter_mut())
            .filter(|cell| cell.large.base_ready())
            .collect();
        let mut rows: Vec<CellRows> = (ready.iter_mut())
            .map(|cell| {
                let body = (cell.running.id == OWN).then_some(SimId(0));
                let ids = cell.running.state.parts.entities.iter();
                CellRows {
                    own: cell.running.id == OWN,
                    now: &cell.running.state,
                    base: cell.views.baseline(&cell.confirmed),
                    wishes: ids.map(|row| wish(row.id, body)).collect(),
                    skips: &mut cell.skips,
                }
            })
            .collect();
        let chosen = choose_rows(&mut rows, OWN_BYTES[0], &mut Estimates::default());
        let views: Vec<CellState> = (rows.iter().zip(&chosen))
            .map(|(cell, picks)| cell.now.view(cell.base, picks, None))
            .collect();
        let mut cache = RowCache::default();
        let encoded: Vec<(bool, Vec<u8>)> = (rows.iter().zip(&views))
            .map(|(cell, view)| (cell.base.is_none(), bytes_of(view, cell.base, &mut cache)))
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
                cell.keyframe_tick = tick;
                cell.keyframes += 1;
            }
        }
        self.paced.extend(made.payloads);
        self.queued = self.queued.max(self.paced.len());
    }

    /// Holds the world after this tick. The last state of every cell goes as
    /// a keyframe, without the entities that the player may not know of. The
    /// `Hold` follows when all parts of all keyframes have gone.
    fn hold(&mut self) {
        let tick = self.tick;
        for cell in &mut self.cells {
            cell.keep_world(tick);
            let now = &cell.running.state;
            let world = cell.running.world.snapshot();
            let ids = now.parts.entities.iter().map(|row| row.id);
            let secret: BTreeSet<SimId> = ids.clone().filter(|id| hidden(*id)).collect();
            let mut rows = [CellRows {
                own: cell.running.id == OWN,
                now,
                base: None,
                wishes: ids.map(|id| wish(id, None)).collect(),
                skips: &mut cell.skips,
            }];
            let picks =
                choose_rows(&mut rows, OWN_BYTES[0], &mut Estimates::default()).swap_remove(0);
            let view = now.view(
                None,
                &picks,
                world.redacted(&secret, &BTreeSet::new()).as_ref(),
            );
            cell.large.start(Sender {
                cell: cell.running.id.0,
                epoch: cell.epoch,
                tick,
                bytes: bytes_of(&view, None, &mut RowCache::default()),
                kind: Kind::Keyframe,
            });
            cell.views.push(view);
        }
        self.hold = Some((tick, false));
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
                    match cell.join.take(tick, piece) {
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
                let here = self.client.get_mut(&told.cell);
                let epoch = here.as_ref().map(|cell| cell.ring.epoch());
                if let Some(cell) = here.filter(|_| told.only_portals(epoch)) {
                    cell.portals = told.portals;
                    return;
                }
                let cell = ClientCell {
                    portals: told.portals,
                    ring: ClientRing::new(told.epoch, CELL_RING),
                    join: CellJoin::new(told.epoch),
                    parts: Assembly::default(),
                    rebuilt_at: None,
                    longest_wait_us: 0,
                    rebuilt: 0,
                    drawn: BTreeMap::new(),
                };
                self.client.insert(told.cell, cell);
            }
            Ok(Message::CellNotice(notice)) => {
                let here = self.client.get(&notice.cell);
                let sound = notice.admit(here.map(|cell| cell.ring.epoch()));
                if let Some(Message::Sound(_)) = sound {
                    let before = self.sound_at.replace(self.now);
                    let silence = before.map_or(0, |before| self.now.since(before));
                    self.longest_silence_us = self.longest_silence_us.max(silence);
                    self.heard += 1;
                }
            }
            Ok(Message::Hold { payload }) => match read_cells_hold(payload) {
                Ok(tick) => self.held = Some((tick, self.different_rows() == 0)),
                Err(_) => self.error("hold not read"),
            },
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
        let read = Payload::read_cell(epoch, tick, bytes).and_then(|payload| {
            let (_, waiting) = payload.read_behind(&TickInput::default())?;
            Ok((payload, waiting))
        });
        let Ok((payload, waiting)) = read else {
            self.error("snapshot not read");
            return;
        };
        let first = cell.ring.is_empty();
        let host = self.cells.iter().find(|cell| cell.running.id == id);
        let made = (cell.ring)
            .receive_cell(id.0, payload.header, payload.packed, &waiting)
            .map(|made| {
                let faults = host.map(|host| host.past.faults(made, 0, None, hidden));
                (made.state.check, faults.unwrap_or(vec!["an unknown cell"]))
            })
            .map_err(|error| error.kind());
        match made {
            Ok((check, faults)) => {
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
                for what in faults {
                    self.error(what);
                }
            }
            Err(what) => self.error(what),
        }
    }

    /// Draws every entity of every cell a little behind the newest snapshot.
    fn draw(&mut self) {
        let newest = |cell: &ClientCell| Some(cell.ring.newest()?.state.tick);
        let Some(tick) = self.client.values().filter_map(newest).max() else {
            return;
        };
        let tick = tick.saturating_sub(BEHIND);
        let crossings = ClientCrossings::default();
        let mut back = false;
        for (id, cell) in &mut self.client {
            let ring = [(*id, &cell.ring)];
            let ids = (cell.ring.around(tick).0.iter())
                .flat_map(|made| made.snapshot.entities.iter().map(|entity| entity.id))
                .collect::<Vec<_>>();
            for entity in ids {
                let state = |made: &CellRebuilt, id| made.newest(id).map(|(since, _)| since);
                let from = drawn(entity, tick, &crossings, &ring, state);
                let shown = from.and_then(|from| state(cell.ring.get(from.tick)?, entity));
                let Some(shown) = shown else {
                    continue;
                };
                self.oldest_drawn = self.oldest_drawn.max(tick - shown);
                back |= (cell.drawn.insert(entity, shown)).is_some_and(|before| before > shown);
            }
        }
        if back {
            self.error("an entity went back to an older state");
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
            different += newest.map_or(0, |made| made.state.waiting().len());
        }
        different
    }
}

/// Keyframes of 300 KiB of `others` other cells go to the player while the
/// cell of the player's body runs, over a link of `mbps` that delays each
/// packet by `delay_ms`. The host sends a sound every 100 ms all the time.
fn notice_passes_other_cells(probes: &mut Probes, mbps: u64, delay_ms: u64, others: u32) {
    let mut table = Table::new(Conditions {
        rate_bps: Some(mbps * 1_000_000),
        ..conditions(delay_ms, 0, 0, 1)
    });
    table.activate(OWN.0, 60, 0);
    let first = table.until_rebuilt(OWN.0, 3_000_000);
    table.sounds = true;
    table.run(2_000_000);
    table.watch(OWN);
    table.longest_silence_us = 0;
    for cell in 2..2 + others {
        table.activate(cell, 12, 300 << 10);
    }
    table.run(1_000_000);
    let told = table.now;
    table.tell(0, &Message::Notice("over here".into()));
    let rest = u64::from(others) * 20_000_000;
    let keyframes: Option<Vec<u64>> = (2..2 + others)
        .map(|cell| table.until_rebuilt(cell, rest))
        .collect();
    let keyframes = keyframes.map(|ms| ms.iter().sum::<u64>() + 1_000);
    table.run(2_000_000);
    let notice = table.notice_at.map(|at| at.since(told) / 1_000);
    let wait = table.client[&OWN].longest_wait_us / 1_000;
    let silence = table.longest_silence_us / 1_000;
    let most = 5_000 * u64::from(others);
    probes.check(
        &format!("cells: keyframes of other cells ({others}) at {mbps} Mbps and {delay_ms} ms"),
        "while 300 KiB go for each other cell in at most 5 s, a notice arrives within 1.5 s, there are at most 1.5 s between two sounds of a steady stream, and the body's cell is never without a new snapshot for more than 150 ms",
        first.is_some()
            && keyframes.is_some_and(|ms| ms > 1_100 && ms <= most)
            && notice.is_some_and(|ms| ms <= 1_500)
            && table.heard > 25
            && silence <= 1_500
            && wait <= 150
            && table.errors.is_empty(),
        format!(
            "all keyframes after {keyframes:?} ms, notice after {notice:?} ms, {} sounds with at most {silence} ms between two, the longest wait in the body's cell {wait} ms, errors: {:?}",
            table.heard, table.errors
        ),
    );
}

/// Three cells over a link that loses, delays, repeats and reorders packets.
/// The client loses all snapshots of the second cell once. The third cell
/// gets new portals while it runs. In the end the host holds its world.
fn lossy_link(probes: &mut Probes) {
    let mut rng = SimRng::new(67, 1);
    let mut table = Table::new(Conditions {
        dup_ppm: 5_000,
        reorder_ppm: 10_000,
        rate_bps: Some(6_000_000),
        seed: u64::from(rng.next_u32()),
        ..conditions(50, 10, 5, 3)
    });
    for (id, wanderers) in [(OWN.0, 60), (2, 12), (3, 100)] {
        table.activate(id, wanderers, 0);
        table.run(3_000_000);
    }
    table.run(10_000_000);
    let third = |table: &Table| {
        let cell = &table.client[&CellId(3)];
        (cell.rebuilt, cell.ring.len(), cell.portals.len())
    };
    let before = third(&table);
    table.tell_portals(2, vec![portal(&mut rng), portal(&mut rng)]);
    table.run(1_000_000);
    let after = third(&table);
    table.run(9_000_000);
    let second = table.client.get_mut(&CellId(2)).expect("the second cell");
    let epoch = second.ring.epoch();
    second.ring.begin_epoch(epoch, None);
    second.drawn.clear();
    table.run(10_000_000);
    let moving = table.different_rows();
    // The client gets a snapshot of the held tick twice: as a difference, in
    // which rows of the third cell wait, and as the keyframe that takes its
    // place. The third cell's keyframe goes last.
    while !table.tick.is_multiple_of(EVERY) {
        table.run(TICK_US);
    }
    let last = &table.cells[2].views;
    let waits = (last.get(table.tick)).is_some_and(|view| view.waiting().len() > 0);
    table.hold();
    table.run(4_000_000);
    let held = table.held;
    let host_tick = table.tick;
    table.hold = None;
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
        "with 5% loss in bursts every snapshot that is rebuilt has the right check and the host's own values, no entity is drawn in an older state than before or in one that is 2 s old, a cell whose snapshots the client lost gets one more keyframe, and once the worlds stand still the client has every row of every cell",
        wrong.is_empty()
            && loaded
            && keyframes == [1, 2, 1]
            && moving > 0
            && still == 0
            && table.oldest_drawn < MAX_STATE_AGE
            && rebuilt.iter().all(|rebuilt| *rebuilt > 400),
        format!(
            "{rebuilt:?} snapshots rebuilt, {keyframes:?} keyframes, {moving} different rows while the worlds ran, {still} after they stood still, the oldest state drawn is {} ms old, at most {} datagrams waited, the campaign's part is {:.2}% of the bytes, errors: {:?}",
            table.oldest_drawn * 8,
            table.queued,
            100.0 * table.bytes[1] as f64 / table.bytes[0] as f64,
            table.errors
        ),
    );
    probes.check(
        "cells: new portals of an active cell",
        "an activation with the same epoch replaces the portals, and the client keeps the snapshots of the cell and goes on from them",
        before.2 == 0 && after.2 == 2 && after.0 > before.0 && after.1 >= before.1 && before.1 > 1,
        format!("snapshots rebuilt, snapshots kept, portals: {before:?}, then {after:?}"),
    );
    probes.check(
        "cells: a hold",
        "when the client is told to hold, it has the last state of every cell, with every row that it may know of and no other",
        waits && held == Some((host_tick, true)),
        format!("the client held at {held:?}, the host at {host_tick}"),
    );
}
