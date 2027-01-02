//! A second, plain client of the cell form for the probes. The game's client is
//! `client`.
//!
//! [`ClientCells`] has the cells of the player's set and rebuilds their
//! snapshots. [`CellClient`] is a whole client around it: the handshake, the
//! link, the classic form until the host starts the cell form, and the frames
//! with its commands. It predicts nothing and draws nothing. It counts what is
//! wrong, and a probe compares its snapshots with the host's own world
//! ([`Past`]).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::SocketAddr;

use sim::action::Action;
use sim::{
    CellFrame, CellId, Command, CraftAtPort, Kind, Portal, Seat, SimId, Snapshot, TickInput,
};

use super::cells_msg::{
    CellAction, CellActivate, CellCommands, CellConfirm, CellDeactivate, CellJoin, CellLoaded,
    CellPrepare, Cells, UniversePart, of_universe,
};
pub use super::cells_probes::viewer::Past;
use super::client::confirmed_mask;
use super::crossings::{ClientCrossings, drawn as drawn_from};
use super::drawn::{self, Tracks};
use super::msg::{CommandRun, Commands, Fragment, Message, Payload, read_cells_hold};
use super::parts::{Assembly, CellPart, Fragments};
use super::probes::credentials;
use crate::codec::{
    Begun, CELL_RING, CLIENT_RING, CellRebuilt, Check, ClientRing, CodecError, Held, rebuild_state,
};
use crate::handshake::{self, Credentials, Refusal};
use crate::link::Link;
use crate::wire::{self, Class, frame};
use crate::{NetTime, Peer};

/// Ticks from the newest snapshot to the one that is drawn.
const BEHIND: u64 = 16;
/// How many ticks of commands a client remembers of a cell. The host's bases
/// are not older.
const COMMANDS: usize = 4 * CELL_RING;
/// Where the host is, for the handshake.
const HOST: Peer = Peer::Local(0);

/// One cell of the player's set.
#[derive(Debug)]
pub struct ClientCell {
    pub frame: CellFrame,
    pub portals: Vec<Portal>,
    pub ring: ClientRing<CellRebuilt>,
    join: CellJoin,
    parts: Assembly<u64>,
    /// The players' commands of the ticks that were rebuilt.
    commands: BTreeMap<u64, TickInput>,
    tracks: Tracks,
    /// When the client was told of the cell, and when its first snapshot came.
    since: NetTime,
    first_at: Option<NetTime>,
    /// The snapshots that were rebuilt.
    pub rebuilt: u32,
    /// The keyframes among them.
    pub keyframes: u32,
    /// When the last one was rebuilt, and the longest wait for the next one
    /// since `ClientCells::watch`.
    rebuilt_at: Option<NetTime>,
    pub longest_wait_us: u64,
    /// The tick of the state in which each entity was drawn last.
    drawn: BTreeMap<SimId, u64>,
    told_loaded: bool,
    /// The newest snapshot that came and was not rebuilt, and which of the 8 before it came
    /// (`ClientCells::only_confirms`).
    came: Option<(u64, u8)>,
}

impl ClientCell {
    /// The newest snapshot. A client that needs `rebuild_us` to rebuild its
    /// first one has none before that.
    fn newest(&self, now: NetTime, rebuild_us: u64) -> Option<&CellRebuilt> {
        let rebuilds = (self.first_at).is_some_and(|at| now.since(at) < rebuild_us);
        self.ring.newest().filter(|_| !rebuilds)
    }

    /// Notes that the snapshot of `tick` came.
    fn note(&mut self, tick: u64) {
        let rebuilt = || self.ring.newest().map(|made| (made.state.tick, 0));
        let (newest, mask) = self.came.or_else(rebuilt).unwrap_or((tick, 0));
        // The bit of the newest one is the lowest here.
        let all = (u32::from(mask) << 1) | 1;
        self.came = Some(match tick.checked_sub(newest) {
            Some(by) => (tick, ((all << by.min(16)) >> 1) as u8),
            None => (newest, ((all | (1 << (newest - tick).min(16))) >> 1) as u8),
        });
    }

    /// Rebuilds a snapshot, and puts the crafts that the player only sees at their `places`
    /// (`drawn::Tracks`).
    fn receive(
        &mut self,
        id: CellId,
        payload: &Payload<'_>,
        waiting: &[u32],
        places: &[u8],
    ) -> Result<Check, CodecError> {
        const WRONG: CodecError = CodecError::Invalid {
            what: "places of crafts",
            at: 0,
        };
        let (header, delta, base) = match self.ring.begin(payload.header, payload.packed)? {
            Begun::Held(_) => return Ok(payload.header.check),
            Begun::New {
                header,
                delta,
                base,
            } => (header, delta, base),
        };
        let places = drawn::read(places).map_err(|_| WRONG)?;
        let mut made = rebuild_state(id.0, &header, delta, base.as_ref(), waiting)?;
        let tracks = (self.tracks.follow(&mut made, base.as_ref(), &places)).map_err(|_| WRONG)?;
        let check = self.ring.keep_cell(made)?.state.check;
        self.tracks = tracks;
        Ok(check)
    }
}

/// A snapshot that was rebuilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Made {
    pub cell: CellId,
    pub epoch: u16,
    pub tick: u64,
    pub check: Check,
}

/// The cells of a player's set, as its client has them.
#[derive(Debug, Default)]
pub struct ClientCells {
    pub cells: BTreeMap<CellId, ClientCell>,
    pub crossings: ClientCrossings,
    /// What was wrong, and how often.
    pub errors: BTreeMap<&'static str, u32>,
    /// The oldest state that was drawn, in ticks.
    pub oldest_drawn: u64,
    /// The tick that was drawn last.
    drawn: u64,
    /// The client rebuilds the first snapshot of each cell and only confirms the later ones. For a
    /// probe that measures a host with many players: a client that rebuilds needs more time and
    /// memory than the host needs for it.
    pub only_confirms: bool,
}

impl ClientCells {
    pub fn error(&mut self, what: &'static str) {
        *self.errors.entry(what).or_default() += 1;
    }

    /// Takes a cell into the set, or its new portals. The client keeps `ring`
    /// snapshots of it.
    fn activate(&mut self, now: NetTime, told: CellActivate, ring: usize) {
        let here = self.cells.get_mut(&told.cell);
        let epoch = here.as_ref().map(|cell| cell.ring.epoch());
        if let Some(cell) = here.filter(|_| told.only_portals(epoch)) {
            cell.portals = told.portals;
            return;
        }
        let cell = ClientCell {
            frame: told.frame,
            portals: told.portals,
            ring: ClientRing::new(told.epoch, ring),
            join: CellJoin::new(told.epoch),
            parts: Assembly::default(),
            commands: BTreeMap::new(),
            tracks: Tracks::default(),
            since: now,
            first_at: None,
            rebuilt: 0,
            keyframes: 0,
            rebuilt_at: None,
            longest_wait_us: 0,
            drawn: BTreeMap::new(),
            told_loaded: told.adopt,
            came: None,
        };
        self.cells.insert(told.cell, cell);
    }

    /// Takes a datagram with the changes of some cells.
    pub fn datagram(&mut self, now: NetTime, payload: &[u8]) -> Option<(UniversePart, Vec<Made>)> {
        let Ok(cells) = Cells::read(payload) else {
            self.error("datagram not read");
            return None;
        };
        self.crossings.receive(&cells.universe.crossings);
        let tick = cells.universe.tick;
        let mut made = Vec::new();
        for piece in &cells.pieces {
            let Some(cell) = self.cells.get_mut(&piece.cell) else {
                continue;
            };
            match cell.join.take(tick, piece) {
                Ok(Some(whole)) => {
                    made.extend(self.rebuild(now, (piece.cell, piece.epoch), tick, &whole));
                }
                Ok(None) => {}
                Err(_) => self.error("fragment"),
            }
        }
        Some((cells.universe, made))
    }

    /// Takes a part of a large snapshot.
    pub fn part(&mut self, now: NetTime, part: &CellPart<'_>) -> Option<Made> {
        let id = CellId(part.cell);
        let cell = self.cells.get_mut(&id)?;
        if cell.ring.epoch() != part.epoch {
            return None;
        }
        let whole = cell.parts.take(part.tick, &part.part)?;
        self.rebuild(now, (id, part.epoch), part.tick, &whole)
    }

    fn rebuild(
        &mut self,
        now: NetTime,
        (id, epoch): (CellId, u16),
        tick: u64,
        bytes: &[u8],
    ) -> Option<Made> {
        let cell = self.cells.get_mut(&id)?;
        if cell.ring.epoch() != epoch {
            return None;
        }
        if self.only_confirms && cell.first_at.is_some() {
            cell.note(tick);
            return None;
        }
        let Ok(payload) = Payload::read_cell(epoch, tick, bytes) else {
            self.error("snapshot not read");
            return None;
        };
        let nobody = TickInput::default();
        let base = match payload.header.baseline {
            None => Some(&nobody),
            Some(base) => cell.commands.get(&base),
        };
        // A snapshot whose base the client does not have is dropped.
        let Some(base) = base else {
            self.error("no baseline");
            return None;
        };
        let Ok((commands, waiting, places)) = payload.read_all(base) else {
            self.error("snapshot not read");
            return None;
        };
        let is_keyframe = payload.header.baseline.is_none();
        match cell.receive(id, &payload, &waiting, places) {
            Ok(check) => {
                cell.commands.insert(tick, commands);
                while cell.commands.len() > COMMANDS {
                    cell.commands.pop_first();
                }
                cell.first_at.get_or_insert(now);
                let before = cell.rebuilt_at.replace(now);
                let wait = before.map_or(0, |before| now.since(before));
                cell.longest_wait_us = cell.longest_wait_us.max(wait);
                cell.rebuilt += 1;
                cell.keyframes += u32::from(is_keyframe);
                Some(Made {
                    cell: id,
                    epoch,
                    tick,
                    check,
                })
            }
            Err(error) => {
                self.error(error.kind());
                None
            }
        }
    }

    /// Finds where every entity is drawn from, a little behind the newest
    /// snapshot.
    pub fn draw(&mut self) {
        if self.only_confirms {
            return;
        }
        let newest = |cell: &ClientCell| Some(cell.ring.newest()?.state.tick);
        let Some(tick) = self.cells.values().filter_map(newest).max() else {
            return;
        };
        // The cell with the newest snapshots can leave the set, for example when a ship goes back
        // to another cell. The game's client draws by its clock, so its time does not go back then.
        let tick = tick.saturating_sub(BEHIND).max(self.drawn);
        self.drawn = tick;
        let rings: Vec<_> = (self.cells.iter())
            .map(|(id, cell)| (*id, &cell.ring))
            .collect();
        self.crossings.advance(&rings, tick);
        let around = |ring: &ClientRing<CellRebuilt>| -> Vec<SimId> {
            let before = ring.around(tick).0.into_iter();
            before
                .flat_map(|made| made.snapshot.entities.iter().map(|entity| entity.id))
                .collect()
        };
        let mut ids: BTreeSet<SimId> = rings.iter().flat_map(|(_, ring)| around(ring)).collect();
        ids.extend(self.crossings.entities());
        let state = |made: &CellRebuilt, id| made.newest(id).map(|(since, _)| since);
        let mut shown = Vec::new();
        for id in ids {
            let from = drawn_from(id, tick, &self.crossings, &rings, state);
            let since = from.and_then(|from| {
                let ring = rings.iter().find(|(cell, _)| *cell == from.cell)?.1;
                Some((from.cell, state(ring.get(from.tick)?, id)?))
            });
            shown.extend(since.map(|(cell, since)| (cell, id, since)));
        }
        for (cell, id, since) in shown {
            self.oldest_drawn = self.oldest_drawn.max(tick.saturating_sub(since));
            let before = (self.cells.get_mut(&cell)).and_then(|cell| cell.drawn.insert(id, since));
            if before.is_some_and(|before| before > since) {
                self.error("an entity went back to an older state");
            }
        }
    }

    /// What the client tells the host about each cell (`ClientCell::newest`).
    fn confirms(&self, now: NetTime, rebuild_us: u64) -> Vec<CellConfirm> {
        (self.cells.iter())
            .map(|(id, cell)| {
                let rebuilt = || {
                    let tick = cell.newest(now, rebuild_us)?.state.tick;
                    Some((tick, confirmed_mask(&cell.ring, Some(tick))))
                };
                let newest = cell.came.or_else(rebuilt);
                CellConfirm {
                    cell: *id,
                    epoch: cell.ring.epoch(),
                    tick: newest.map(|(tick, _)| tick),
                    mask: newest.map_or(0, |(_, mask)| mask),
                }
            })
            .collect()
    }

    /// Starts to measure the longest wait of `cell`.
    pub fn watch(&mut self, now: NetTime, cell: CellId) {
        if let Some(cell) = self.cells.get_mut(&cell) {
            cell.rebuilt_at = Some(now);
            cell.longest_wait_us = 0;
        }
    }
}

/// The classic form, which every session begins with.
#[derive(Debug)]
struct Classic {
    ring: ClientRing,
    fragments: Fragments,
    parts: Assembly<(u16, u64)>,
    commands: BTreeMap<u64, TickInput>,
    told_loaded: bool,
    /// The host sends the cell form now, so nothing is rebuilt from here.
    is_over: bool,
}

impl Classic {
    fn new(epoch: u16, ring: usize) -> Classic {
        Classic {
            ring: ClientRing::new(epoch, ring),
            fragments: Fragments::default(),
            parts: Assembly::default(),
            commands: BTreeMap::new(),
            told_loaded: false,
            is_over: false,
        }
    }

    /// Lets the snapshots go. Only the last one stays, for the probes that ask
    /// for its tick.
    fn end(&mut self) {
        if !self.is_over {
            self.is_over = true;
            let last = self.ring.newest().cloned();
            self.ring.begin_epoch(self.ring.epoch(), last);
            self.commands.clear();
        }
    }

    /// Rebuilds a snapshot, unless the client has it.
    fn rebuild(&mut self, payload: &Payload<'_>) -> Result<(), &'static str> {
        let header = payload.header;
        if self.ring.get(header.tick).is_some() {
            return Ok(());
        }
        let nobody = TickInput::default();
        let base = match header.baseline {
            None => Some(&nobody),
            Some(base) => self.commands.get(&base),
        };
        let commands = (payload.read_seats(base.ok_or("no baseline")?)).map_err(|_| "commands")?;
        let made = self.ring.receive_read(header, payload.form, payload.packed);
        made.map_err(|error: CodecError| error.kind())?;
        self.commands.insert(header.tick, commands);
        while self.commands.len() > COMMANDS {
            self.commands.pop_first();
        }
        Ok(())
    }
}

/// Which `CELL_LOADED` a client sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loads {
    /// So long after it was told of the cell, when it has the keyframe.
    After(u64),
    /// Only that of this cell, at once.
    Only(CellId),
    /// It names a check that is wrong.
    WrongCheck,
    /// It names the epoch of another stay, with the right check.
    WrongEpoch,
}

impl Loads {
    /// Whether the client sends one for `cell`.
    pub fn sends(self, cell: CellId) -> bool {
        !matches!(self, Loads::Only(only) if only != cell)
    }

    /// Whether what it sends is right.
    fn is_right(self) -> bool {
        matches!(self, Loads::After(_) | Loads::Only(_))
    }
}

/// How many snapshots a client keeps of each form.
#[derive(Debug, Clone, Copy)]
pub struct Rings {
    classic: usize,
    cell: usize,
}

impl Rings {
    /// As the game's client.
    pub const GAME: Rings = Rings {
        classic: CLIENT_RING,
        cell: CELL_RING,
    };
    /// For a probe with many clients in one process: 64 clients that fight need
    /// 9 GB for the rings of the game.
    pub const SHORT: Rings = Rings {
        classic: 24,
        cell: 24,
    };
}

enum Way {
    /// The packets that came before the handshake's end wait.
    Shaking(Box<handshake::Client>, Vec<Vec<u8>>),
    Open(Box<Link>),
    Over,
}

/// What the host told once about the crafts at the ports that lead into a cell.
#[derive(Debug, Clone, PartialEq)]
pub struct PortNews {
    pub cell: CellId,
    pub crafts: Vec<CraftAtPort>,
    /// The length of the whole message in bytes.
    pub bytes: usize,
}

/// A player's client.
pub struct CellClient {
    way: Way,
    classic: Option<Classic>,
    pub cells: ClientCells,
    /// The host started the cell form.
    pub switched: bool,
    pub seat: Option<Seat>,
    /// The host sent the player to the server with this address. The probe
    /// makes a new client for that one, with the token of this client.
    pub moved: Option<SocketAddr>,
    /// With it the player gets the seat back after the connection was lost.
    pub token: Option<u64>,
    pub loads: Loads,
    pub rings: Rings,
    /// How long the client needs to rebuild its first snapshot of a cell. Until
    /// then it tells the host that it has none.
    pub rebuild_us: u64,
    /// The client sends no frames with commands, as if its game stood still.
    pub silent: bool,
    /// The host's word on the whole session in the newest datagram.
    pub universe: UniversePart,
    /// The cells that the client was told to prepare.
    pub prepared: Vec<CellPrepare>,
    /// The cells that left the set.
    pub gone: Vec<CellDeactivate>,
    /// The notices, each with its cell.
    pub notices: Vec<(NetTime, Option<CellId>, String)>,
    /// Everything that the host told about crafts at ports.
    pub port_news: Vec<PortNews>,
    /// The place in `port_news` of what still counts.
    ports: Option<usize>,
    /// The tick at which the host holds its world.
    pub held: Option<u64>,
    pub ended: Option<Refusal>,
    /// The snapshots that were rebuilt since `take_made`.
    made: Vec<Made>,
    history: VecDeque<(u64, Command)>,
    /// The bytes of all packets that came.
    pub received: usize,
}

impl CellClient {
    /// Starts to join a host. `nonce` differs between two clients. A player who lost the
    /// connection gets the same seat back with the token of the old client
    /// ([`Self::token`]).
    pub fn connect(now: NetTime, nonce: u64, reconnect: Option<u64>) -> CellClient {
        Self::connect_with_rules(now, nonce, reconnect, (0, Vec::new()))
    }

    /// Starts to join a host that checks the edition of the rulebook and the modes of combat.
    pub fn connect_with_rules(
        now: NetTime,
        nonce: u64,
        reconnect: Option<u64>,
        (rules_edition, combat_modes): (u64, Vec<(String, String)>),
    ) -> CellClient {
        let credentials = Credentials {
            reconnect,
            rules_edition,
            combat_modes,
            ..credentials("cells")
        };
        let shaking = handshake::Client::new(now, HOST, nonce, credentials, None);
        let shaking = shaking.expect("a probe's handshake");
        CellClient {
            way: Way::Shaking(Box::new(shaking), Vec::new()),
            classic: None,
            cells: ClientCells::default(),
            switched: false,
            seat: None,
            token: reconnect,
            moved: None,
            loads: Loads::After(0),
            rings: Rings::GAME,
            rebuild_us: 0,
            silent: false,
            universe: UniversePart::default(),
            prepared: Vec::new(),
            gone: Vec::new(),
            notices: Vec::new(),
            port_news: Vec::new(),
            ports: None,
            held: None,
            ended: None,
            made: Vec::new(),
            history: VecDeque::new(),
            received: 0,
        }
    }

    /// The next packet to the host.
    pub fn poll_transmit(&mut self, now: NetTime) -> Option<Vec<u8>> {
        match &mut self.way {
            Way::Shaking(shaking, _) => shaking.poll_transmit(now),
            Way::Open(link) => link.poll_transmit(now),
            Way::Over => None,
        }
    }

    /// Takes a packet of the host.
    pub fn receive(&mut self, now: NetTime, bytes: &[u8]) {
        self.received += bytes.len();
        match &mut self.way {
            Way::Shaking(shaking, early) => {
                match wire::classify(bytes) {
                    Class::Handshake => shaking.receive(now, HOST, bytes),
                    _ => early.push(bytes.to_vec()),
                }
                let session = match shaking.outcome() {
                    Some(Ok(session)) => *session,
                    Some(Err(why)) => {
                        let why = why.clone();
                        return self.over(why);
                    }
                    None => return,
                };
                let early = std::mem::take(early);
                self.way = Way::Open(Box::new(Link::new(session, now)));
                for bytes in early {
                    self.packet(now, &bytes);
                }
            }
            Way::Open(_) => self.packet(now, bytes),
            Way::Over => {}
        }
    }

    /// The session is over because of `why`.
    fn over(&mut self, why: Refusal) {
        if let Refusal::Moved { to } = &why {
            self.moved = Some(*to);
        }
        self.ended.get_or_insert(why);
        self.way = Way::Over;
    }

    fn packet(&mut self, now: NetTime, bytes: &[u8]) {
        let Way::Open(link) = &mut self.way else {
            return;
        };
        let frames: Vec<(u8, Vec<u8>)> = match link.receive(now, bytes) {
            Ok(received) => (received.frames())
                .map(|frame| (frame.kind, frame.payload.to_vec()))
                .collect(),
            Err(_) => return,
        };
        let messages: Vec<Vec<u8>> = link.take_messages().collect();
        // A message can say what the datagram beside it is about.
        for message in &messages {
            match Message::decode(message) {
                Ok(message) => self.told(now, message),
                Err(_) => self.cells.error("message not read"),
            }
        }
        for (kind, payload) in &frames {
            match *kind {
                frame::SNAPSHOT => self.fragment(payload),
                frame::CELLS => {
                    if let Some((universe, made)) = self.cells.datagram(now, payload) {
                        self.rebuilt(made);
                        if universe.tick >= self.universe.tick {
                            self.universe = universe;
                        }
                    }
                }
                frame::DISCONNECT => {
                    let why = Refusal::decode(&mut wire::Reader::new(payload));
                    return self.over(why.unwrap_or(Refusal::HostQuit));
                }
                _ => {}
            }
        }
    }

    fn fragment(&mut self, payload: &[u8]) {
        let (Some(classic), Ok(piece)) = (&mut self.classic, Fragment::decode(payload)) else {
            return;
        };
        let whole = match piece.count {
            1 => Some(piece.bytes.to_vec()),
            count => {
                let taken = (classic.fragments).take(piece.tick, piece.index, count, piece.bytes);
                taken.unwrap_or(None)
            }
        };
        if let Some(whole) = whole {
            self.rebuild_classic(&Payload::read(&whole));
        }
    }

    /// Rebuilds a snapshot of the classic form. The first one tells the host
    /// that this client has the level.
    fn rebuild_classic(&mut self, payload: &Result<Payload<'_>, wire::WireError>) {
        let (Some(classic), Ok(payload)) = (&mut self.classic, payload) else {
            self.cells.error("snapshot not read");
            return;
        };
        if classic.is_over || payload.header.epoch != classic.ring.epoch() {
            return;
        }
        if let Err(what) = classic.rebuild(payload) {
            self.cells.error(what);
            return;
        }
        let Some(newest) = classic.ring.newest().filter(|_| !classic.told_loaded) else {
            return;
        };
        let (epoch, tick, check) = (classic.ring.epoch(), newest.tick, newest.check());
        classic.told_loaded = true;
        self.send(&Message::Loaded { epoch, tick, check });
    }

    fn told(&mut self, now: NetTime, message: Message<'_>) {
        match message {
            Message::Welcome(welcome) => {
                self.seat = Some(welcome.seat);
                self.token = Some(welcome.token);
                self.classic = Some(Classic::new(welcome.epoch, self.rings.classic));
            }
            Message::Level(_) | Message::Lobby { .. } | Message::SaveCopy(_) => {}
            Message::Snapshot(payload) => self.rebuild_classic(&Payload::read(payload)),
            Message::CellSnapshot(part) => self.take_part(now, &part),
            Message::CellPrepare(prepare) => self.prepared.push(prepare),
            Message::CellActivate(told) => {
                let (cell, adopt) = (told.cell, told.adopt);
                self.cells.activate(now, *told, self.rings.cell);
                self.switched = true;
                if adopt {
                    self.adopt(cell);
                }
            }
            Message::CellDeactivate(gone) => {
                self.cells.cells.remove(&gone.cell);
                self.ports = self
                    .ports
                    .filter(|at| self.port_news[*at].cell != gone.cell);
                self.gone.push(gone);
            }
            Message::CellNotice(notice) => {
                let here = self.cells.cells.get(&notice.cell);
                let (epoch, cell) = (here.map(|cell| cell.ring.epoch()), notice.cell);
                let mut whole = Vec::new();
                notice.put(&mut whole);
                match notice.admit(epoch) {
                    Some(Message::SeatPorts(crafts)) => {
                        self.ports = Some(self.port_news.len());
                        self.port_news.push(PortNews {
                            cell,
                            crafts,
                            // The number of the message is in front of it.
                            bytes: 1 + whole.len(),
                        });
                    }
                    Some(message) => self.notices.push((now, Some(cell), words(&message))),
                    None => {}
                }
            }
            Message::Hold { payload } => match read_cells_hold(payload) {
                Ok(tick) => self.held = Some(tick),
                Err(_) => {
                    let payload = Payload::read(payload);
                    self.held = payload.as_ref().ok().map(|payload| payload.header.tick);
                    self.rebuild_classic(&payload);
                }
            },
            Message::Resume { .. } => self.held = None,
            // The install can still be abandoned, and then the world goes on.
            Message::Installing { .. } => self.held = Some(self.universe.tick),
            Message::Installed { epoch, .. } => {
                self.cells = ClientCells {
                    errors: std::mem::take(&mut self.cells.errors),
                    only_confirms: self.cells.only_confirms,
                    ..ClientCells::default()
                };
                self.switched = false;
                self.ports = None;
                self.history.clear();
                self.classic = Some(Classic::new(epoch, self.rings.classic));
            }
            message => self.notices.push((now, None, words(&message))),
        }
    }

    /// Takes a part of a large snapshot, which can be of either form.
    fn take_part(&mut self, now: NetTime, part: &CellPart<'_>) {
        let id = CellId(part.cell);
        let of_cell = self.cells.cells.get(&id).map(|cell| cell.ring.epoch());
        if of_cell == Some(part.epoch) {
            let made = self.cells.part(now, part);
            self.rebuilt(made);
        } else if part.cell == 0
            && let Some(classic) = &mut self.classic
            && let Some(whole) = classic.parts.take((part.epoch, part.tick), &part.part)
        {
            self.rebuild_classic(&Payload::read_cell(part.epoch, part.tick, &whole));
        }
    }

    /// Goes on from the snapshots of the classic form, which are of `cell`.
    fn adopt(&mut self, cell: CellId) {
        let (Some(classic), Some(cell)) = (&self.classic, self.cells.cells.get_mut(&cell)) else {
            return;
        };
        for made in classic.ring.after(0) {
            let Some(commands) = classic.commands.get(&made.tick) else {
                continue;
            };
            let adopted = CellRebuilt::adopted(made, cell.frame, cell.ring.newest());
            if cell.ring.keep(adopted).is_ok() {
                cell.tracks = Tracks::of(&made.snapshot, cell.frame.moved_steps);
                cell.commands.insert(made.tick, commands.clone());
            }
        }
    }

    /// Notes the snapshots of cells that were just rebuilt. After the first one
    /// the client needs those of the classic form no more.
    fn rebuilt(&mut self, made: impl IntoIterator<Item = Made>) {
        self.made.extend(made);
        if let Some(classic) = self.classic.as_mut().filter(|_| !self.made.is_empty()) {
            classic.end();
        }
    }

    /// The snapshots of the cells that were rebuilt since the last call.
    pub fn take_made(&mut self) -> Vec<Made> {
        std::mem::take(&mut self.made)
    }

    /// Sends a message to the host.
    pub fn send(&mut self, message: &Message<'_>) {
        let open = matches!(self.way, Way::Open(_));
        let sent = self.offer(message);
        assert!(sent || !open, "the window has room for a message");
    }

    /// Sends a reliable message if the window has room for it.
    pub fn offer(&mut self, message: &Message<'_>) -> bool {
        self.offer_bytes(&message.to_bytes())
    }

    /// Sends a reliable message that may be none.
    pub fn offer_bytes(&mut self, message: &[u8]) -> bool {
        match &mut self.way {
            Way::Open(link) => link.send_reliable(message).is_ok(),
            _ => false,
        }
    }

    /// The player asks for something in the cell of its character, or for the
    /// whole universe.
    pub fn act(&mut self, action: Action) {
        let home = (self.home()).filter(|_| self.switched && !of_universe(&action));
        let asked = match home.and_then(|cell| Some((cell, self.cells.cells.get(&cell)?))) {
            Some((cell, there)) => {
                let newest = there.ring.newest().map(|made| &*made.snapshot);
                Message::CellAction(CellAction::new(cell, there.ring.epoch(), action, newest))
            }
            None => Message::Action(action),
        };
        self.send(&asked);
    }

    /// Sends a frame to the host.
    pub fn send_frame(&mut self, kind: u8, payload: &[u8]) {
        if let Way::Open(link) = &mut self.way {
            let _ = link.queue_unreliable(kind, payload);
        }
    }

    /// The newest snapshot in the classic form.
    pub fn newest_classic(&self) -> Option<&Snapshot> {
        let newest = self.classic.as_ref()?.ring.newest()?;
        Some(&newest.snapshot)
    }

    /// Whether the client was sent a snapshot in the classic form.
    pub fn had_classic(&self) -> bool {
        self.newest_classic().is_some()
    }

    /// Whether a snapshot that the client still has came with a command of
    /// `seat`.
    pub fn saw_commands_of(&self, seat: Seat) -> bool {
        let classic = self
            .classic
            .iter()
            .flat_map(|classic| classic.commands.values());
        let cells = self
            .cells
            .cells
            .values()
            .flat_map(|cell| cell.commands.values());
        classic
            .chain(cells)
            .any(|commands| commands.get(seat).is_some())
    }

    /// Whether the client has a snapshot of the world that it plays in.
    pub fn plays(&self) -> bool {
        self.home().is_some() || self.had_classic()
    }

    /// Where the player's character is in the newest snapshots, in metres. The
    /// classic form has one cell, whose number the client does not know.
    pub fn body(&self) -> Option<(Option<CellId>, [f32; 3])> {
        let body = Kind::Avatar(self.seat?);
        let place = |snapshot: &Snapshot| {
            let mut entities = snapshot.entities.iter();
            Some(entities.find(|entity| entity.kind == body)?.position)
        };
        if !self.switched {
            return Some((None, place(self.newest_classic()?)?));
        }
        let there = |(id, cell): (&CellId, &ClientCell)| {
            let newest = cell.ring.newest()?;
            Some((newest.state.tick, *id, place(&newest.snapshot)?))
        };
        let bodies = self.cells.cells.iter().filter_map(there);
        let newest = bodies.max_by_key(|(tick, id, _)| (*tick, *id));
        newest.map(|(_, id, at)| (Some(id), at))
    }

    /// The cell with the player's character.
    pub fn home(&self) -> Option<CellId> {
        self.body()?.0
    }

    /// The crafts at the ports that lead into the cell with the player's character, as the host
    /// told them.
    pub fn ports(&self) -> &[CraftAtPort] {
        let news = self.ports.map(|at| &self.port_news[at]);
        let here = news.filter(|news| Some(news.cell) == self.home());
        here.map_or(&[], |news| &news.crafts)
    }

    /// One frame of the client's game. `command` is for `tick`, unless the
    /// client has made one for that tick. The frame sends the last commands and
    /// what the client has of each cell.
    pub fn frame(&mut self, now: NetTime, tick: u64, command: Command) {
        self.tell_loaded(now);
        if self.switched {
            self.cells.draw();
        }
        if self.silent || self.held.is_some() || !self.plays() {
            return;
        }
        let last = self.history.back().map(|(last, _)| *last);
        if last.is_some_and(|last| last + 1 < tick) {
            self.history.clear();
        }
        if last.is_none_or(|last| last < tick) {
            self.history.push_back((tick, command));
        }
        let mut run = CommandRun::default();
        while self.history.len() > 8 {
            self.history.pop_front();
        }
        for (tick, command) in &self.history {
            run.push(*tick, *command, 0);
        }
        let mut bytes = Vec::new();
        if self.switched {
            let commands = CellCommands {
                crossings: self.cells.crossings.confirmed(),
                confirms: self.cells.confirms(now, self.rebuild_us),
                cell: self.home().unwrap_or(CellId::ROOT),
                run,
            };
            commands.put(&mut bytes);
            self.send_frame(frame::CELL_COMMANDS, &bytes);
        } else if let Some(classic) = &self.classic {
            let confirmed = classic.ring.newest().map(|newest| newest.tick);
            let mut commands = Commands::new(classic.ring.epoch(), confirmed);
            commands.confirmed_mask = confirmed_mask(&classic.ring, confirmed);
            *commands = run;
            commands.encode(&mut bytes);
            self.send_frame(frame::COMMANDS, &bytes);
        }
    }

    /// Tells the host of each cell that is loaded now.
    fn tell_loaded(&mut self, now: NetTime) {
        let after = match self.loads {
            Loads::After(us) => us,
            _ => 0,
        };
        let mut loaded = Vec::new();
        for (id, cell) in &mut self.cells.cells {
            if cell.told_loaded || now.since(cell.since) < after || !self.loads.sends(*id) {
                continue;
            }
            let Some(newest) = cell.newest(now, self.rebuild_us) else {
                continue;
            };
            let (tick, mut check) = (newest.state.tick, newest.state.check);
            check.0[0] ^= u8::from(self.loads == Loads::WrongCheck);
            loaded.push(CellLoaded {
                cell: *id,
                epoch: cell.ring.epoch() + u16::from(self.loads == Loads::WrongEpoch),
                tick,
                check,
            });
        }
        for loaded in loaded {
            // Without room it is sent later.
            let is_told = self.offer(&Message::CellLoaded(loaded));
            if let Some(cell) = self.cells.cells.get_mut(&loaded.cell) {
                cell.told_loaded = is_told && self.loads.is_right();
            }
        }
    }

    /// Forgets every snapshot of `cell`, as if none had arrived.
    pub fn lose(&mut self, cell: CellId) {
        if let Some(cell) = self.cells.cells.get_mut(&cell) {
            let epoch = cell.ring.epoch();
            cell.ring.begin_epoch(epoch, None);
            cell.commands.clear();
            cell.drawn.clear();
        }
    }
}

/// A message in words, for a probe that waits for it.
fn words(message: &Message<'_>) -> String {
    match message {
        Message::Notice(text) => text.clone(),
        message => format!("{message:?}"),
    }
}
