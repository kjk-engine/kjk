//! A host that lies to the game's client. A player can join the game of a
//! stranger, so nothing that a host sends may crash the client, or make it
//! keep more and more.
//!
//! The host here sends one cell that runs, as an honest one would. Between its
//! honest messages it sends others: one trick of a table, or random ones.

use std::collections::BTreeSet;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use sim::{CellFrame, CellId, Command, Level, Portal, PortalSpec, Seat, SimRng, TickInput};

use super::viewer::{EPOCH, bytes_of};
use super::{Sample, message, notice, sends::Running, snapshots};
use crate::codec::{CELL_RING, CLIENT_RING, CellState, RowCache};
use crate::handshake::{self, Event, Refusal};
use crate::link::{Config, Link, MAX_WINDOW_BYTES};
use crate::probes::{Probes, mutate, quietly};
use crate::session::cells_msg::{
    CellActivate, CellChange, CellCommands, CellDeactivate, CellNotice, CellPlace, CellPrepare,
    MAX_CELLS, UniversePart, datagrams,
};
use crate::session::client::{Client, ClientConfig, ClientEvent, ClientStats, Memory, RebaseOn};
use crate::session::msg::{Message, Welcome, cells_hold};
use crate::session::parts::{CellPart, MAX_PARTS, PART, Part};
use crate::session::probes::{credentials, wider};
use crate::wire::{PeerTarget, frame};
use crate::worker::{Queued, Worker};
use crate::{NetTime, Peer};

const HOST: Peer = Peer::Local(0);
const PLAYER: Peer = Peer::Local(1);
/// The cell with the player's body.
const HOME: CellId = CellId(1);
/// The cell next to it.
const OTHER: CellId = CellId(2);
/// The tick at which the player joins.
const FIRST: u64 = 100;
/// The sends of a tape. The host sends every second tick.
const SENDS: usize = 400;

pub(super) fn probes(probes: &mut Probes) {
    let tape = Tape::record();
    for on in [RebaseOn::Caller, RebaseOn::Thread] {
        tricks(probes, &tape, on);
        crossing_without_a_word(probes, &tape, on);
        random_lies(probes, &tape, on);
    }
    jobs_for_nobody(probes);
}

/// Where the client of a check rebuilds snapshots and rewinds. The game does
/// both on threads. The order of events is then another one, and a cell can go
/// while a thread still rebuilds its keyframe.
fn place(on: RebaseOn) -> &'static str {
    match on {
        RebaseOn::Caller => "in the frame",
        RebaseOn::Thread => "on threads",
    }
}

/// One send of the honest host.
struct Sent {
    tick: u64,
    keyframe: Vec<u8>,
    /// The change since the send before.
    change: Vec<u8>,
}

/// Everything that the honest host sends of its cell.
struct Tape(Vec<Sent>);

impl Tape {
    fn record() -> Tape {
        let mut cell = Running::new(HOME.0, 4);
        for tick in 1..FIRST {
            cell.step(tick, &TickInput::default());
        }
        let mut before = cell.state.clone();
        let sends = (0..SENDS as u64).map(|at| {
            let tick = FIRST + 2 * at;
            for tick in [tick, tick + 1] {
                cell.step(tick, &TickInput::default());
            }
            let now = cell.state.clone();
            let bytes = |base| bytes_of(&now, base, &mut RowCache::default());
            let sent = Sent {
                tick: now.tick,
                keyframe: bytes(None),
                change: bytes(Some(&before)),
            };
            before = now;
            sent
        });
        Tape(sends.collect())
    }
}

/// The host, and the client that it lies to.
struct Liar<'a> {
    tape: &'a Tape,
    /// The next send.
    at: usize,
    now: NetTime,
    link: Link,
    client: Client,
    /// The client asks for a keyframe.
    asks: bool,
    /// The doorways that are open for the player.
    gates: Vec<u32>,
    /// The cells that the client took the character to, in any tick.
    visited: BTreeSet<CellId>,
    ended: Option<Refusal>,
    /// The most that the client kept.
    most: Memory,
    on: RebaseOn,
    frames: u64,
}

impl<'a> Liar<'a> {
    /// The client joins and plays in the cell form.
    fn new(tape: &'a Tape, on: RebaseOn) -> Liar<'a> {
        let now = NetTime(0);
        let config = ClientConfig {
            audit: true,
            rebase_on: on,
            ..ClientConfig::default()
        };
        let mut client = Client::connect(credentials("player"), HOST, 1, now, config)
            .unwrap_or_else(|error| panic!("a probe's handshake: {error:?}"));
        let mut door = handshake::Server::new([7; 32], None);
        let mut session = None;
        while session.is_none()
            && let Some((_, bytes)) = client.poll_transmit(now)
        {
            let told = door.receive(now, PLAYER, &bytes, |_, _, _| Ok(()));
            if let Some(reply) = told.reply {
                client.receive(now, HOST, &reply);
            }
            if let Event::Accepted { session: made, .. } = told.event {
                session = Some(made);
            }
        }
        let mut liar = Liar {
            tape,
            at: 0,
            now,
            link: Link::with_config(session.unwrap_or(0), now, Config::loopback()),
            client,
            asks: true,
            gates: Vec::new(),
            visited: BTreeSet::new(),
            ended: None,
            most: Memory::default(),
            on,
            frames: 0,
        };
        liar.tell(&Message::Welcome(Welcome {
            seat: Seat(0),
            seats: 1,
            hz: 125,
            every: 2,
            tick: FIRST,
            epoch: 0,
            token: 1,
            stances: false,
            collision: 1,
            allow_client_mods: true,
            ja_assets: true,
            host_target: PeerTarget::current(),
        }));
        liar.prepare(HOME, false);
        liar.activate(liar.activation(HOME, EPOCH, FIRST));
        liar.run(30);
        liar
    }

    /// The tick that the host sent last.
    fn tick(&self) -> u64 {
        self.tape.0[self.at.saturating_sub(1)].tick
    }

    fn activation(&self, cell: CellId, epoch: u16, tick: u64) -> CellActivate {
        CellActivate {
            cell,
            epoch,
            adopt: false,
            tick,
            frame: CellFrame::at_mm(cell, [0; 3]),
            portals: vec![everywhere()],
            level: None,
        }
    }

    /// Sends `message`, after the client took enough of those before it.
    fn tell(&mut self, message: &Message<'_>) {
        let bytes = message.to_bytes();
        for _ in 0..100 {
            if self.link.send_reliable(&bytes).is_ok() {
                return;
            }
            self.exchange();
        }
    }

    fn activate(&mut self, told: CellActivate) {
        self.tell(&Message::CellActivate(Box::new(told)));
    }

    fn prepare(&mut self, cell: CellId, urgent: bool) {
        let place = CellPlace::Record("ship".into());
        self.tell(&Message::CellPrepare(CellPrepare {
            cell,
            urgent,
            place,
        }));
    }

    /// Sends `bytes` as a snapshot of `cell` at `tick`, in parts.
    fn parts(&mut self, cell: CellId, epoch: u16, tick: u64, bytes: &[u8]) {
        for part in (0..).map_while(|at| Part::of(bytes, at)) {
            let cell = cell.0;
            self.tell(&Message::CellSnapshot(CellPart {
                cell,
                epoch,
                tick,
                part,
            }));
        }
    }

    /// Sends `bytes` as the change of the home cell at `universe.tick`.
    fn change(&mut self, universe: &UniversePart, epoch: u16, bytes: &[u8]) {
        let change = CellChange {
            cell: HOME,
            epoch,
            bytes,
        };
        for payload in datagrams(universe, HOME, &[change]).payloads {
            let _ = self.link.queue_unreliable(frame::CELLS, &payload);
        }
    }

    /// Sends a second cell, which has the character too, and opens the doorway
    /// that is everywhere.
    fn open_everywhere(&mut self) {
        let tick = self.tick();
        self.prepare(OTHER, true);
        self.activate(self.activation(OTHER, 2, tick));
        let mut there = Running::new(OTHER.0, 4);
        there.stand(tick);
        let bytes = bytes_of(&there.state, None, &mut RowCache::default());
        self.parts(OTHER, 2, tick, &bytes);
        self.gates = vec![1];
    }

    /// Makes the next honest send. Two frames of the client follow.
    fn turn(&mut self) {
        let Some(sent) = self.tape.0.get(self.at) else {
            return;
        };
        self.at += 1;
        match self.asks {
            true => self.parts(HOME, EPOCH, sent.tick, &sent.keyframe),
            false => {
                let gates = self.gates.clone();
                let universe = universe(sent.tick);
                self.change(&UniversePart { gates, ..universe }, EPOCH, &sent.change);
            }
        }
        self.exchange();
        self.exchange();
    }

    fn run(&mut self, turns: usize) {
        for _ in 0..turns {
            self.turn();
        }
    }

    /// A frame of the client.
    fn exchange(&mut self) {
        self.now = self.now.plus(8_000);
        let now = self.now;
        while let Some(bytes) = self.link.poll_transmit(now) {
            self.client.receive(now, HOST, &bytes);
        }
        while let Some(event) = self.client.poll_event() {
            match event {
                ClientEvent::NeedCell { cell, .. } => {
                    self.client.provide_cell(now, cell, Ok(Level::arena()));
                }
                ClientEvent::Ended(why) => self.ended = Some(why),
                _ => {}
            }
        }
        // Every second frame finds the threads at whatever they do then.
        self.frames += 1;
        if self.on == RebaseOn::Thread && self.frames.is_multiple_of(2) {
            self.client.wait_for_threads(now);
        }
        self.client.frame(now, Command::default());
        self.visited.extend(self.client.predicted_cells());
        while let Some((_, bytes)) = self.client.poll_transmit(now) {
            let Ok(received) = self.link.receive(now, &bytes) else {
                continue;
            };
            let frames = received.frames();
            let told = frames.filter(|frame| frame.kind == frame::CELL_COMMANDS);
            for commands in told.filter_map(|frame| CellCommands::read(frame.payload).ok()) {
                let mut confirms = commands.confirms.iter();
                let home = confirms.find(|one| (one.cell, one.epoch) == (HOME, EPOCH));
                self.asks = home.is_none_or(|home| home.tick.is_none());
            }
        }
        self.link.take_messages();
        wider(&mut self.most, self.client.memory());
    }

    /// Whether the client plays and has what the host sent last.
    fn goes_on(&self) -> bool {
        let newest = self.client.authority().map(|snapshot| snapshot.tick);
        let ahead = self.client.predicted().map(|snapshot| snapshot.tick);
        newest == Some(self.tick()) && ahead > newest
    }
}

/// A doorway from the home cell to another one. The character is in it wherever
/// it is.
fn everywhere() -> Portal {
    let [min, max] = [[-1e6; 3], [1e6; 3]];
    Portal::new(PortalSpec {
        id: 1,
        cell_a: HOME,
        cell_b: OTHER,
        a_to_b_min_units: min,
        a_to_b_max_units: max,
        b_to_a_min_units: min,
        b_to_a_max_units: max,
        band_half_depth_units: 160.0,
        open: true,
    })
}

/// What an honest host says of the whole session.
fn universe(tick: u64) -> UniversePart {
    UniversePart {
        tick,
        every: 2,
        time_ms: tick * 8,
        ..UniversePart::default()
    }
}

// ---------------------------------------------------------------------------
// The table of tricks.

/// What a client does about a trick.
enum Then {
    /// It ends the session.
    Ends,
    /// It counts the message and plays on.
    Counts(fn(&ClientStats) -> u64),
    /// It plays on.
    PlaysOn,
    /// It plays on, and takes the character to this cell for a while.
    Visits(CellId),
}

/// What a trick is called, what the host does, and what the client does then.
type Trick = (&'static str, fn(&mut Liar<'_>), Then);

const TRICKS: &[Trick] = &[
    (
        "an activation in the year 2300",
        |liar| liar.activate(liar.activation(CellId(2), 2, 1 << 41)),
        Then::Ends,
    ),
    (
        "an activation two minutes ahead",
        |liar| liar.activate(liar.activation(CellId(2), 2, liar.tick() + 15_000)),
        Then::Ends,
    ),
    (
        "an activation with the frame of another cell",
        |liar| {
            let frame = CellFrame::at_mm(CellId(3), [0; 3]);
            let told = liar.activation(CellId(2), 2, liar.tick());
            liar.activate(CellActivate { frame, ..told });
        },
        Then::Ends,
    ),
    (
        "a second switch to the cell form",
        |liar| {
            let told = liar.activation(CellId(2), 2, liar.tick());
            liar.activate(CellActivate {
                adopt: true,
                ..told
            });
        },
        Then::Ends,
    ),
    (
        "a set with five cells",
        |liar| (2..=5).for_each(|cell| liar.prepare(CellId(cell), false)),
        Then::Ends,
    ),
    (
        "the same cell prepared 1,000 times",
        |liar| (0..1_000).for_each(|at| liar.prepare(CellId(2), at % 2 == 0)),
        Then::PlaysOn,
    ),
    (
        "a datagram in the year 2300",
        |liar| liar.change(&universe(1 << 41), EPOCH, &[1; 40]),
        Then::Counts(|stats| stats.malformed),
    ),
    (
        "a datagram two minutes ahead",
        |liar| liar.change(&universe(liar.tick() + 15_000), EPOCH, &[1; 40]),
        Then::Counts(|stats| stats.malformed),
    ),
    (
        "a datagram that waited for an hour",
        |liar| {
            let since_us = 3_600_000_000;
            let told = UniversePart {
                since_us,
                ..universe(liar.tick() + 1)
            };
            liar.change(&told, EPOCH + 1, &[1; 40]);
        },
        Then::Counts(|stats| stats.other_epoch),
    ),
    (
        "changes from before the activation",
        |liar| liar.change(&universe(FIRST - 2), EPOCH, &[1; 40]),
        Then::Counts(|stats| stats.stale),
    ),
    (
        "a keyframe from before the activation",
        |liar| liar.parts(HOME, EPOCH, FIRST - 2, &[0; 40]),
        Then::Counts(|stats| stats.malformed),
    ),
    (
        "a keyframe with damaged bytes",
        |liar| {
            let sent = &liar.tape.0[liar.at];
            let mut bytes = sent.keyframe.clone();
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
            liar.parts(HOME, EPOCH, sent.tick, &bytes);
        },
        Then::Counts(|stats| stats.malformed + stats.check_failures),
    ),
    (
        "a keyframe of 32 MiB without its last part",
        |liar| {
            let bytes = vec![0; PART];
            for part in 0..MAX_PARTS - 1 {
                let part = Part {
                    part,
                    parts: MAX_PARTS,
                    bytes: &bytes,
                };
                let (cell, tick) = (HOME.0, liar.tick());
                liar.tell(&Message::CellSnapshot(CellPart {
                    cell,
                    epoch: EPOCH,
                    tick,
                    part,
                }));
            }
        },
        Then::PlaysOn,
    ),
    (
        "100 reliable changes between two frames",
        |liar| {
            let sent = &liar.tape.0[liar.at];
            for _ in 0..100 {
                liar.parts(HOME, EPOCH, sent.tick, &sent.change);
            }
        },
        Then::Counts(|stats| stats.malformed),
    ),
    (
        "20 changes from a snapshot that the client never had",
        |liar| {
            for sent in &liar.tape.0[liar.at..][..20] {
                // The first byte says how many ticks older the base is. The
                // host sends every second tick, so none is 101 ticks older.
                let mut bytes = sent.change.clone();
                bytes[0] = 101;
                liar.change(&universe(sent.tick), EPOCH, &bytes);
                liar.exchange();
            }
            liar.at += 20;
        },
        Then::Counts(|stats| stats.no_baseline),
    ),
    (
        "news of a cell that the client does not have",
        |liar| {
            let mut rng = SimRng::new(81, 1);
            for epoch in [Some(1), Some(9), None] {
                let cell = CellId(9);
                liar.tell(&Message::CellDeactivate(CellDeactivate { cell, epoch }));
                liar.tell(&Message::CellNotice(CellNotice {
                    cell,
                    epoch: epoch.unwrap_or(2),
                    message: Box::new(notice(&mut rng)),
                }));
            }
        },
        Then::PlaysOn,
    ),
    (
        "a break in the year 2300",
        |liar| {
            let payload = cells_hold(1 << 41);
            liar.tell(&Message::Hold { payload: &payload });
            liar.tell(&Message::Resume { tick: liar.tick() });
        },
        Then::Ends,
    ),
    (
        "a break two minutes ahead",
        |liar| {
            let payload = cells_hold(liar.tick() + 15_000);
            liar.tell(&Message::Hold { payload: &payload });
        },
        Then::Ends,
    ),
    (
        "a break that ends two minutes ahead",
        |liar| {
            let tick = liar.tick();
            let payload = cells_hold(tick);
            liar.tell(&Message::Hold { payload: &payload });
            let tick = tick + 15_000;
            liar.tell(&Message::Resume { tick });
        },
        Then::Ends,
    ),
    (
        "a doorway round everything, and the character on both sides of it",
        |liar| liar.open_everywhere(),
        Then::Visits(OTHER),
    ),
];

fn tricks(probes: &mut Probes, tape: &Tape, on: RebaseOn) {
    let (mut wrong, mut most) = (Vec::new(), Memory::default());
    for (name, play, then) in TRICKS {
        let mut liar = Liar::new(tape, on);
        let honest = liar.goes_on() && liar.ended.is_none();
        let before = liar.client.stats();
        play(&mut liar);
        // The client has half a second to ask for a keyframe and get it.
        liar.run(30);
        let stats = liar.client.stats();
        let newest = liar.client.authority().map(|snapshot| snapshot.tick);
        let right = match then {
            Then::Ends => matches!(liar.ended, Some(Refusal::Kicked(_))),
            Then::Counts(count) => count(&stats) > count(&before) && liar.goes_on(),
            Then::PlaysOn => liar.goes_on(),
            Then::Visits(cell) => liar.goes_on() && liar.visited.contains(cell),
        };
        if !honest || !right {
            let (ended, visited, last) = (&liar.ended, &liar.visited, liar.tick());
            wrong.push(format!(
                "{name}: honest {honest}, ended {ended:?}, at {newest:?} of {last}, {} malformed, visited {visited:?}",
                stats.malformed
            ));
        }
        wider(&mut most, liar.most);
    }
    // Most of the 32 MiB came, and not much more.
    let longest = MAX_PARTS * PART;
    let kept = most.held_bytes;
    probes.check(
        &format!("the client and a host that lies: a table of tricks, {}", place(on)),
        "impossible activations and breaks and a fifth cell end the session; everything else that is wrong is dropped, and half a second later the client has the host's newest snapshot",
        wrong.is_empty() && (longest / 2..longest + MAX_WINDOW_BYTES).contains(&kept),
        match wrong.is_empty() {
            true => format!("{} tricks, each did what it should; at most {kept} bytes waited", TRICKS.len()),
            false => wrong.join("; "),
        },
    );
}

// ---------------------------------------------------------------------------
// A crossing without a word.

/// A keyframe of `cell` at `tick`, with the player's body or without it.
fn standing(cell: CellId, tick: u64, has_body: bool) -> Vec<u8> {
    let mut running = Running::new(cell.0, 4);
    let mut snapshot = running.world.snapshot();
    snapshot.tick = tick;
    let body = snapshot.body(Seat(0)).map(|body| body.id);
    let stays = |id| has_body || Some(id) != body;
    snapshot.entities.retain(|entity| stays(entity.id));
    let state = CellState::stepped(&snapshot, running.frame.clone(), None);
    bytes_of(&state, None, &mut RowCache::default())
}

/// The last states before a break come as large snapshots, one cell after the
/// other. When the character went to another cell in that tick, no list of
/// crossings has told the client of it.
fn crossing_without_a_word(probes: &mut Probes, tape: &Tape, on: RebaseOn) {
    let seen = [true, false].map(|arrives| {
        let mut host = Liar::new(tape, on);
        let tick = host.tick();
        host.prepare(OTHER, false);
        host.activate(host.activation(OTHER, 2, tick));
        host.parts(OTHER, 2, tick, &standing(OTHER, tick, false));
        host.run(10);
        let last = host.tick() + 2;
        [(HOME, EPOCH, false), (OTHER, 2, arrives)].map(|(cell, epoch, has_body)| {
            host.parts(cell, epoch, last, &standing(cell, last, has_body));
            // One frame takes the state, the next one starts the prediction from
            // it, and the one after that takes the prediction.
            for _ in 0..4 {
                host.exchange();
                host.client.wait_for_threads(host.now);
            }
            host.exchange();
            let newest = host.client.authority();
            let has_body = newest.is_some_and(|newest| newest.body(Seat(0)).is_some());
            let is_last = newest.is_some_and(|newest| newest.tick == last);
            (host.client.home_cell(), has_body, is_last)
        })
    });
    let waits = (Some(HOME), true, false);
    probes.check(
        &format!("the client and a crossing without a word, {}", place(on)),
        "it keeps the last state with the character until the other cell's state of that tick is here, and then takes that cell, or the state without the character",
        seen == [
            [waits, (Some(OTHER), true, true)],
            [waits, (Some(HOME), false, true)],
        ],
        format!("the cell, whether the character is in it, and whether it is the last tick: {seen:?}"),
    );
}

// ---------------------------------------------------------------------------
// Random lies.

/// A random message about cells whose numbers are close to the real ones.
fn lie(rng: &mut SimRng, liar: &Liar<'_>, sample: &Sample) -> Message<'static> {
    let (near_cell, near_epoch) = (CellId(1 + rng.below(4)), 1 + rng.below(3) as u16);
    let near_tick = liar.tick() + u64::from(rng.below(300)) - 100;
    // Most activations have no level, because another one ends the session.
    let level = (sample.announcement.as_ref()).filter(|_| rng.below(20) == 0);
    match message(rng, level) {
        Message::CellPrepare(told) => Message::CellPrepare(CellPrepare {
            cell: near_cell,
            ..told
        }),
        Message::CellActivate(told) => Message::CellActivate(Box::new(CellActivate {
            cell: near_cell,
            epoch: near_epoch,
            adopt: told.adopt && rng.below(20) == 0,
            tick: near_tick,
            frame: CellFrame {
                id: near_cell,
                ..told.frame
            },
            ..*told
        })),
        Message::CellDeactivate(told) => Message::CellDeactivate(CellDeactivate {
            cell: near_cell,
            epoch: told.epoch.map(|_| near_epoch),
        }),
        Message::CellNotice(told) => Message::CellNotice(CellNotice {
            cell: near_cell,
            epoch: near_epoch,
            ..told
        }),
        other => other,
    }
}

/// Sends one random lie.
fn send_lie(rng: &mut SimRng, liar: &mut Liar<'_>, sample: &Sample, corpus: &[Vec<u8>]) {
    let tick = liar.tick() + u64::from(rng.below(40)) - 20;
    match rng.below(6) {
        0 | 1 => liar.tell(&lie(rng, liar, sample)),
        2 => {
            let mut told = snapshots(rng, &sample.noise);
            told.universe.tick = tick;
            // No message can say that a crossing is after its own tick.
            for crossing in &mut told.universe.crossings.entries {
                crossing.tick = crossing.tick.min(tick);
            }
            for piece in &mut told.pieces {
                piece.cell = CellId(1 + rng.below(4));
                piece.epoch = 1 + rng.below(3) as u16;
            }
            let mut payload = Vec::new();
            told.put(&mut payload);
            let _ = liar.link.queue_unreliable(frame::CELLS, &payload);
        }
        3 | 4 => {
            let mut bytes = Vec::new();
            mutate(rng, corpus, &mut bytes);
            match rng.below(2) {
                0 => liar.parts(HOME, EPOCH, tick, &bytes),
                _ => liar.change(&universe(tick), EPOCH, &bytes),
            }
        }
        _ => {
            let payload = cells_hold(tick);
            liar.tell(&Message::Hold { payload: &payload });
            liar.tell(&Message::Resume { tick });
        }
    }
}

fn random_lies(probes: &mut Probes, tape: &Tape, on: RebaseOn) {
    const SESSIONS: u64 = 200;
    let mut rng = SimRng::new(82, 1);
    let sample = Sample::new(&mut rng);
    let real = tape.0.iter().step_by(20);
    let corpus: Vec<Vec<u8>> = real
        .flat_map(|sent| [sent.keyframe.clone(), sent.change.clone()])
        .collect();
    let (mut panics, mut ended, mut lies, mut most) = (Vec::new(), 0, 0, Memory::default());
    for session in 0..SESSIONS {
        let mut rng = SimRng::new(83, session);
        let played = quietly(AssertUnwindSafe(|| {
            let mut liar = Liar::new(tape, on);
            if session % 2 == 0 {
                liar.open_everywhere();
            }
            let mut told = 0;
            while liar.ended.is_none() && liar.at < SENDS {
                for _ in 0..rng.below(3) {
                    send_lie(&mut rng, &mut liar, &sample, &corpus);
                    told += 1;
                }
                liar.turn();
            }
            (liar.ended.is_some(), told, liar.most)
        }));
        match played {
            Ok((end, told, kept)) => {
                ended += u64::from(end);
                lies += told;
                wider(&mut most, kept);
            }
            Err(_) => panics.push(session),
        }
    }
    let rings = CLIENT_RING + MAX_CELLS * CELL_RING;
    probes.check(
        &format!("the client and a host that lies: random messages, {}", place(on)),
        "no session panics, and the client never keeps more snapshots, commands or fragments than its limits",
        panics.is_empty()
            && ended < SESSIONS
            && most.ring <= rings
            && most.seat_commands <= rings
            && most.reassembly <= 4 * (MAX_CELLS + 1)
            && most.held_bytes <= 2 * MAX_PARTS * PART,
        format!("{SESSIONS} sessions with {lies} lies, {ended} ended before their time, panics in {panics:?}, at most {most:?}"),
    );
}

// ---------------------------------------------------------------------------
// Jobs that nobody waits for.

/// A host can send a cell with a large keyframe, take it away and send it
/// again, faster than a thread rebuilds the keyframes.
fn jobs_for_nobody(probes: &mut Probes) {
    const JOBS: usize = 1_000;
    static THREAD: Worker = Worker::new("net probe");
    let (go, waits) = std::sync::mpsc::channel::<()>();
    let first = THREAD.run(move || waits.recv().is_ok());
    let bytes = Arc::new(AtomicU32::new(0));
    let queue = |bytes: &Arc<AtomicU32>| {
        let bytes = bytes.clone();
        THREAD.run(move || bytes.fetch_add(1, Ordering::Relaxed))
    };
    let mut jobs: Vec<_> = (0..JOBS).map(|_| queue(&bytes)).collect();
    let wanted = jobs.pop().flatten();
    drop(jobs);
    let kept = Arc::strong_count(&bytes) - 1;
    let _ = go.send(());
    let is_first_done = first.and_then(Queued::wait) == Some(true);
    let is_wanted_done = wanted.and_then(Queued::wait) == Some(0);
    let ran = bytes.load(Ordering::Relaxed);
    probes.check(
        "jobs that nobody waits for",
        "the bytes of a job are freed as soon as nobody waits for its result, and the thread does not do it",
        is_first_done && is_wanted_done && (kept, ran) == (1, 1),
        format!("of {JOBS} jobs {kept} kept its bytes and {ran} ran"),
    );
}
