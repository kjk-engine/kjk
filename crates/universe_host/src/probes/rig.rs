//! A whole session in virtual time: a universe in the host's loop, the server,
//! and players over links that lose, delay and reorder their packets.
//!
//! The players' clients are `CellClient`s. They walk with real commands. Every
//! snapshot that a client rebuilds is compared with the world that the host
//! stepped (`Past`), and not with what the server meant to send.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use collision::UNIT;
use collision::trig::atan2_deg;
use net::codec::{CellRebuilt, CellState};
use net::netem::{Conditions, Shaper};
use net::probes::Probes;
use net::session::cells_client::{CellClient, Made, Past};
use net::session::cells_msg::CellPlace;
use net::session::msg::{InstallRequest, LevelRequest};
use net::session::probes::config_of;
use net::session::server::{CellAbout, CellView, ConnectionView, Server, ServerEvent};
use net::{NetTime, Peer};
use sim::interest::AddedInterest;
use sim::{
    Announcement, CellFrame, CellId, CellKind, Command, Level, PortalSpec, Seat, SimId, Snapshot,
    TickInput, Universe, UniverseHead, UniverseLoadPolicy, UniverseRecording, WorldConfig,
};

use super::times::times;
use crate::host::{CellChange, Cells, HostEvent, Landed, NewCell, UniverseHost, Used};
use crate::keeper::Keeper;

/// The time between two turns of the session, and between two frames of a
/// client's game.
const TURN_US: u64 = 2_000;
const FRAME_US: u64 = 8_000;
/// A client's commands arrive this many ticks before their tick on a link
/// without jitter.
const LEAD: u64 = 3;
/// How many ticks of its world the host's past has. A row is never sent from an
/// older state.
const PAST: u64 = 2_000;
/// How near a character comes to the place where it goes, in sim units.
const NEAR: f32 = 6.0;
/// The distance between the lanes in which the characters walk, in sim units.
const LANE: f32 = 35.0;
/// A cell that no player uses is stored after so many ticks.
const UNUSED: u64 = 125;

/// Where the first character begins, in metres. The others begin beside it
/// along x, and all of them on the first cell's side of the doorway.
pub const SPAWN: [f32; 3] = [-5.0, 0.0, 0.0];

/// The place of a cell in the universe: `APART` units along x for each.
pub const APART: i32 = 200;
/// The same for cells with modules, which are larger.
const MODULES_APART: i32 = 40_000;

/// One cell of a session's universe.
#[derive(Clone)]
pub struct Planned {
    pub id: CellId,
    /// Creatures that walk about.
    pub wanderers: u32,
    /// The tick from which the host can run it. The first cell runs at once.
    pub from: u64,
    pub level: Level,
}

/// What a session is made of.
pub struct Setup {
    pub seats: u8,
    pub link: Conditions,
    /// The players begin in the first one.
    pub cells: Vec<Planned>,
    pub portals: Vec<PortalSpec>,
    pub added: AddedInterest,
    /// The tick after which the origin of a cell moves, and by how many steps.
    pub moves: Vec<(u64, CellId, [i32; 3])>,
}

impl Setup {
    /// A session with these cells side by side and a doorway between each two
    /// neighbours. Every cell has as many creatures as `cells` says.
    pub fn row(seats: u8, link: Conditions, cells: &[(u32, u64)]) -> Setup {
        let cells: Vec<Planned> = (0..)
            .zip(cells)
            .map(|(id, (wanderers, from))| Planned {
                id: CellId(id),
                wanderers: *wanderers,
                from: *from,
                level: Level::arena(),
            })
            .collect();
        let doorways = cells.windows(2).zip(1..);
        Setup {
            seats,
            link,
            portals: doorways
                .map(|(pair, id)| doorway(id, pair[0].id, pair[1].id))
                .collect(),
            cells,
            added: AddedInterest::default(),
            moves: Vec::new(),
        }
    }

    /// The universe before its first tick, changed by `change`. Only the first
    /// cell is active. A session with one cell has the universe that a module
    /// of KOTOR has.
    fn universe(&self, change: impl FnOnce(&mut Universe)) -> Universe {
        let first = self.cells[0].id;
        let most = self.cells.len() as u8;
        let config = |planned: &Planned| WorldConfig {
            seats: self.seats,
            wanderers: planned.wanderers,
            spawn: SPAWN,
            ..WorldConfig::one_seat()
        };
        let (begun, level) = (config(&self.cells[0]), self.cells[0].level.clone());
        let universe = match most {
            1 => Universe::new_single_cell(begun, level),
            _ => Universe::new_multi_cell(most, first, place(first, &level), begun, level),
        };
        let mut universe = universe.unwrap_or_else(|error| panic!("the first cell: {error}"));
        for planned in &self.cells[1..] {
            let (id, level) = (planned.id, planned.level.clone());
            (universe.activate_cell(id, place(id, &level), level, config(planned)))
                .unwrap_or_else(|error| panic!("cell {id:?}: {error}"));
        }
        for portal in &self.portals {
            (universe.add_portal(portal.clone())).expect("the probe's portals are allowed");
        }
        change(&mut universe);
        universe.set_portals_wait(true);
        // The others are stored until the host runs them. They have their
        // creatures already.
        for planned in &self.cells[1..] {
            let stored = universe.demote_cell(planned.id);
            stored.unwrap_or_else(|error| panic!("cell {:?}: {error}", planned.id));
        }
        universe
    }

    pub(super) fn cells(&self) -> Box<RigCells> {
        let cells = self.cells.iter().map(|cell| (cell.id, cell.clone()));
        Box::new(RigCells {
            cells: cells.collect(),
            unused: BTreeMap::new(),
            moves: self.moves.clone(),
        })
    }

    pub(super) fn levels(&self) -> Levels {
        let levels = self.cells.iter().map(|cell| (cell.id, cell.level.clone()));
        levels.collect()
    }
}

/// The levels of a universe.
pub type Levels = BTreeMap<CellId, Level>;

/// A universe with what a session needs besides.
pub struct Begun {
    pub seats: u8,
    pub link: Conditions,
    pub universe: Universe,
    pub levels: Levels,
    /// Says which cells run.
    pub cells: Box<dyn Cells>,
    pub added: AddedInterest,
}

/// A game that was saved, with what a session needs besides.
pub struct Saved {
    pub head: UniverseHead,
    pub levels: Levels,
    pub cells: Box<dyn Cells>,
    pub added: AddedInterest,
}

/// The place of a cell in the universe before its origin moves.
fn place(id: CellId, level: &Level) -> CellFrame {
    let kind = match level.is_open_space() {
        true => CellKind::Space,
        false => CellKind::Module,
    };
    let apart = match level.module() {
        // A module without objects belongs to a level that a check built, which
        // is as small as one without a module.
        Some(module) if !module.placements.is_empty() => MODULES_APART,
        _ => APART,
    };
    CellFrame::at_units(id, [apart * id.0 as i32, 0, 0]).of_kind(kind)
}

/// Open space, in which nothing is built.
pub fn open_space() -> Level {
    let nothing = Arc::new(collision::BoxWorld::new());
    Level::new("space", nothing, Level::arena().anims().clone())
}

/// An open doorway half way between two neighbours.
pub fn doorway(id: u32, cell_a: CellId, cell_b: CellId) -> PortalSpec {
    PortalSpec {
        id,
        cell_a,
        cell_b,
        a_to_b_min_units: [105.0, -120.0, -64.0],
        a_to_b_max_units: [140.0, 120.0, 256.0],
        b_to_a_min_units: [-140.0, -120.0, -64.0],
        b_to_a_max_units: [-105.0, 120.0, 256.0],
        band_half_depth_units: 160.0,
        open: true,
    }
}

/// Where cell `cell` begins in the universe, in sim units along x.
pub fn begins(cell: CellId) -> f32 {
    (APART * cell.0 as i32) as f32
}

/// The cells of a session's game.
pub(super) struct RigCells {
    cells: BTreeMap<CellId, Planned>,
    /// Since when no player uses a cell that runs.
    unused: BTreeMap<CellId, u64>,
    moves: Vec<(u64, CellId, [i32; 3])>,
}

impl Cells for RigCells {
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        let known = self.cells.get(&cell)?;
        Some(CellAbout {
            place: CellPlace::Record(format!("arena {}", known.id.0)),
            level: None,
        })
    }

    fn choose(
        &mut self,
        tick: u64,
        used: &BTreeMap<CellId, Used>,
        active: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        let mut changes = Vec::new();
        for cell in used.keys().filter(|cell| !active.contains(cell)) {
            let ready = self.cells.get(cell).filter(|cell| cell.from <= tick);
            changes.extend(ready.map(|planned| {
                CellChange::Activate(Box::new(NewCell {
                    cell: *cell,
                    frame: place(*cell, &planned.level),
                    level: planned.level.clone(),
                    config: WorldConfig::one_seat(),
                    digest: [0; 32],
                }))
            }));
        }
        self.unused
            .retain(|cell, _| active.contains(cell) && !used.contains_key(cell));
        for cell in active.iter().filter(|cell| !used.contains_key(cell)) {
            let since = *self.unused.entry(*cell).or_insert(tick);
            if tick - since >= UNUSED {
                changes.push(CellChange::Store(*cell));
            }
        }
        let moves = self.moves.extract_if(.., |(from, ..)| *from <= tick);
        changes.extend(moves.map(|(_, cell, steps)| CellChange::MoveOrigin { cell, steps }));
        changes
    }

    fn failed(&mut self, cell: CellId, error: &str) {
        eprintln!("{cell:?}: {error}");
        self.cells.remove(&cell);
    }
}

/// A player: the client, and its link in both directions.
pub struct Guest {
    pub client: CellClient,
    peer: Peer,
    up: Shaper,
    down: Shaper,
    /// The link lets nothing through.
    pub cut: bool,
    /// Where the character goes to, in sim units along x from the beginning of
    /// the first cell. It walks in a lane of its own, so nobody is in its way.
    /// None: it stands.
    pub goal: Option<f32>,
    /// The whole command of a player who does not walk in a lane.
    pub steers: Option<Command>,
    /// What the player does besides walking.
    pub held: Command,
    /// What the player may not know of.
    pub hidden: BTreeSet<SimId>,
    /// The characters that are always in exactly one of the client's cells.
    pub watched: Vec<SimId>,
    /// The tick of the last snapshot of the classic form that was looked at.
    classic_at: Option<u64>,
    frame_at: NetTime,
    /// The snapshots of cells that the client rebuilt, how many of them are
    /// compared with the host's world, and how many were.
    made: u32,
    compares_every: u32,
    pub compared: u32,
    /// In how many of them the change of a row waited, and the most ticks that
    /// a row was old.
    pub waited: u32,
    pub oldest: u64,
    /// What was wrong in them.
    pub faults: BTreeMap<String, u32>,
    /// The cells whose snapshots the client was sent.
    pub sent_cells: BTreeSet<CellId>,
}

impl Guest {
    /// The entities that the client has in `cell`.
    pub fn sees(&self, cell: CellId) -> BTreeSet<SimId> {
        let newest = (self.client.cells.cells.get(&cell)).and_then(|cell| cell.ring.newest());
        let entities = newest.iter().flat_map(|made| &made.snapshot.entities);
        entities.map(|entity| entity.id).collect()
    }

    /// Whether the client's newest snapshot of a cell is the world `there` with
    /// everything in it.
    pub fn has_all_of(&self, cell: CellId, there: &Snapshot) -> bool {
        let newest = (self.client.cells.cells.get(&cell)).and_then(|cell| cell.ring.newest());
        newest.is_some_and(|made| *made.snapshot == *there)
    }

    /// Where the character is, in sim units along x from the beginning of the
    /// first cell.
    pub fn along(&self) -> Option<f32> {
        self.place().map(|at| at[0])
    }

    /// Where the character is in the first cell's units along x and y.
    fn place(&self) -> Option<[f32; 2]> {
        let (cell, at) = self.client.body()?;
        let begins = begins(cell.unwrap_or(CellId::ROOT));
        Some([begins + at[0] / UNIT, at[1] / UNIT])
    }

    /// The command of this frame: a step towards the goal in the player's lane.
    fn command(&self) -> Command {
        if let Some(command) = self.steers {
            return command;
        }
        let lane = self.client.seat.map_or(0.0, |seat| f32::from(seat.0 % 4));
        let way = (self.goal.zip(self.place()))
            .map_or([0.0; 2], |(goal, at)| [goal - at[0], lane * LANE - at[1]]);
        let there = way[0].abs() < NEAR && way[1].abs() < NEAR;
        Command {
            angles: sim::moves::view_angles(0.0, atan2_deg(way[1], way[0])),
            // The client sees the character where it was, so it slows down in time.
            forward: if there {
                0
            } else {
                way[0].hypot(way[1]).clamp(30.0, 127.0) as i8
            },
            ..self.held
        }
    }

    fn fault(&mut self, what: &str) {
        *self.faults.entry(what.into()).or_default() += 1;
    }

    /// Compares the snapshots that the client rebuilt with the host's worlds.
    fn compare(&mut self, past: &BTreeMap<CellId, World>) {
        for Made { cell, tick, .. } in self.client.take_made() {
            self.sent_cells.insert(cell);
            let here = self.client.cells.cells.get(&cell);
            let made = here.and_then(|here| here.ring.get(tick)).cloned();
            let (Some(made), Some(world)) = (made, past.get(&cell)) else {
                continue;
            };
            self.made += 1;
            if !self.made.is_multiple_of(self.compares_every) {
                continue;
            }
            self.compared += 1;
            let since = (0..made.state.parts.entities.len()).map(|at| made.state.since(at));
            let age = tick - since.min().unwrap_or(tick);
            self.waited += u32::from(age > 0);
            self.oldest = self.oldest.max(age);
            let from = match world.newest.as_ref() {
                Some(newest) if newest.seats() > 4 => {
                    (self.client.newest_classic()).map_or(0, |last| last.tick + 1)
                }
                _ => 0,
            };
            let hidden = &self.hidden;
            for what in world.past.faults(&made, from, |id| hidden.contains(&id)) {
                self.fault(what);
            }
            if self.names_hidden(&made.snapshot) {
                self.fault("a hidden entity in the rest of a snapshot");
            }
        }
        let newest = (self.client.newest_classic()).filter(|_| !self.client.switched);
        if let Some(newest) = newest.filter(|newest| Some(newest.tick) != self.classic_at) {
            self.classic_at = Some(newest.tick);
            self.compared += 1;
            if self.names_hidden(newest) {
                self.fault("a hidden entity in a snapshot of the classic form");
            }
        }
        let crossings = &self.client.cells.crossings;
        if crossings.entities().any(|id| self.hidden.contains(&id)) {
            self.fault("a hidden entity in a crossing");
        }
        for body in self.watched.clone() {
            if self.is_in_two_or_none(body) {
                self.fault("a character in two cells or in none");
            }
        }
    }

    /// Whether any part of `snapshot` names a hidden entity.
    fn names_hidden(&self, snapshot: &Snapshot) -> bool {
        if self.hidden.is_empty() {
            return false;
        }
        let text = format!("{snapshot:?}");
        self.hidden
            .iter()
            .any(|id| text.contains(&format!("{id:?}")))
    }

    /// Whether `body` is not in exactly one of the client's cells, when it has
    /// all of them in the same tick.
    fn is_in_two_or_none(&self, body: SimId) -> bool {
        let cells = &self.client.cells.cells;
        let newest = || cells.values().map(|cell| cell.ring.newest());
        let Some(Some(first)) = newest().next() else {
            return false;
        };
        let tick = |made: Option<&CellRebuilt>| made.map(|made| made.state.tick);
        let same = newest().all(|made| tick(made) == Some(first.state.tick));
        let there = newest()
            .flatten()
            .filter(|made| made.newest(body).is_some());
        cells.len() > 1 && same && there.count() != 1
    }
}

/// Changes the world of a cell that runs.
pub fn change_world(universe: &mut Universe, cell: CellId, change: impl FnOnce(&mut Snapshot)) {
    let cell = universe.cell_mut(cell).expect("it is active").sim_mut();
    let mut snapshot = cell.snapshot();
    change(&mut snapshot);
    let level = cell.level().clone();
    cell.restore_from(&snapshot, &level).expect("it restores");
}

/// The worlds of one cell on the host.
#[derive(Default)]
struct World {
    past: Past,
    state: Option<CellState>,
    newest: Option<Arc<Snapshot>>,
}

/// A second server that gets the same packets and the same ticks, but each tick
/// in the way of a session with one module (`Server::stepped_shared`). It has to
/// send the same bytes.
pub struct Mirror {
    server: Server,
    sent: u32,
    differ: u32,
}

/// What a tick took, in microseconds.
#[derive(Debug, Clone, Copy)]
pub struct Took {
    pub step_us: u64,
    pub view_us: u64,
}

/// A session.
pub struct Rig {
    pub now: NetTime,
    pub server: Server,
    pub host: UniverseHost,
    pub guests: Vec<Guest>,
    /// How many clients there were so far.
    joined: u32,
    pub link: Conditions,
    /// Only a session with one cell has it.
    pub mirror: Option<Mirror>,
    past: BTreeMap<CellId, World>,
    /// Whether the clients' snapshots are compared with the host's worlds. It
    /// takes longer than the host's own work, so a session that is timed at
    /// real speed turns it off before anybody joins.
    pub compares: bool,
    /// Where the cells are.
    frames: BTreeMap<CellId, CellFrame>,
    /// One for each universe of the session, with its levels.
    recordings: Vec<(UniverseRecording, Levels)>,
    pub took: Vec<Took>,
    /// The sends that were encoded: for how many players, and in how many
    /// microseconds. A session with a mirror has none.
    pub jobs: Vec<(usize, f64)>,
    pub host_events: Vec<HostEvent>,
    pub server_events: Vec<ServerEvent>,
    /// How often a player's character went to another cell.
    pub crossings: u32,
    /// What did not happen in time.
    missed: Vec<String>,
}

impl Rig {
    /// A session without players. `change` changes the universe before its first
    /// tick.
    pub fn new(setup: Setup, change: impl FnOnce(&mut Universe)) -> Rig {
        Self::begin(Begun {
            seats: setup.seats,
            link: setup.link,
            universe: setup.universe(change),
            levels: setup.levels(),
            cells: setup.cells(),
            added: setup.added,
        })
    }

    /// The same for a universe that was made elsewhere.
    pub fn begin(begun: Begun) -> Rig {
        let Begun {
            seats,
            link,
            mut universe,
            levels,
            cells,
            added,
        } = begun;
        let recording = UniverseRecording::start(&mut universe);
        let stage = LevelRequest::Stage(levels[&universe.primary_cell()].id());
        let mut server = Server::new(config_of(seats), stage.clone());
        let now = NetTime(1_000_000);
        let mirror = (levels.len() == 1).then(|| {
            let mut server = Server::new(config_of(seats), stage);
            let first = universe.cell_mut(universe.primary_cell());
            let first = first.expect("it is active").shared_snapshot();
            server.stepped_shared(now, &TickInput::default(), first);
            Mirror {
                server,
                sent: 0,
                differ: 0,
            }
        });
        let host = UniverseHost::start(now, &mut server, universe, cells, added);
        Rig {
            now,
            server,
            host,
            guests: Vec::new(),
            joined: 0,
            link,
            mirror,
            past: BTreeMap::new(),
            compares: true,
            frames: BTreeMap::new(),
            recordings: vec![(recording, levels)],
            took: Vec::new(),
            jobs: Vec::new(),
            host_events: Vec::new(),
            server_events: Vec::new(),
            crossings: 0,
            missed: Vec::new(),
        }
    }

    /// Another player joins. Returns its place in `guests`.
    pub fn join(&mut self) -> usize {
        let guest = self.newcomer(None);
        self.guests.push(guest);
        self.guests.len() - 1
    }

    /// A player with a seat of a server that stopped joins this one.
    pub fn join_with(&mut self, token: Option<u64>) {
        let guest = self.newcomer(token);
        self.guests.push(guest);
    }

    /// From now on `keeper` saves the universe.
    pub fn save_with(&mut self, keeper: Keeper) {
        let landed = self.host.save_with(self.now, &mut self.server, keeper);
        self.land(landed);
    }

    /// The world of `cell` on the host after `tick`.
    pub fn world_at(&self, cell: CellId, tick: u64) -> Option<&Snapshot> {
        self.past.get(&cell)?.past.world(tick)
    }

    /// The player `lost`, who lost the connection, joins again from another address and
    /// has the same place in `guests`. Returns what the old client was.
    pub fn join_again(&mut self, lost: usize) -> Guest {
        let guest = self.newcomer(self.guests[lost].client.token);
        std::mem::replace(&mut self.guests[lost], guest)
    }

    fn newcomer(&mut self, token: Option<u64>) -> Guest {
        self.joined += 1;
        let number = self.joined;
        Guest {
            client: CellClient::connect(self.now, number.into(), token),
            peer: Peer::Local(number),
            up: Shaper::new(self.link, u64::from(number) * 2),
            down: Shaper::new(self.link, u64::from(number) * 2 + 1),
            cut: false,
            goal: None,
            steers: None,
            held: Command::default(),
            hidden: BTreeSet::new(),
            watched: Vec::new(),
            classic_at: None,
            frame_at: self.now,
            made: 0,
            compares_every: match self.server.seats() {
                _ if !self.compares => u32::MAX,
                0..=16 => 1,
                _ => 8,
            },
            compared: 0,
            waited: 0,
            oldest: 0,
            faults: BTreeMap::new(),
            sent_cells: BTreeSet::new(),
        }
    }

    /// One turn of everybody's loop.
    fn turn(&mut self) {
        self.now = self.now.plus(TURN_US);
        let now = self.now;
        for guest in &mut self.guests {
            while let Some(packet) = guest.up.pop_due(now) {
                if !guest.cut {
                    self.server.receive(now, guest.peer, &packet.bytes);
                    if let Some(mirror) = &mut self.mirror {
                        mirror.server.receive(now, guest.peer, &packet.bytes);
                    }
                }
            }
        }
        self.step();
        self.encode();
        while let Some((peer, bytes)) = self.server.poll_transmit(now) {
            if let Some(mirror) = &mut self.mirror {
                let same = mirror.server.poll_transmit(now) == Some((peer, bytes.clone()));
                mirror.sent += 1;
                mirror.differ += u32::from(!same);
            }
            let guest = self.guests.iter_mut().find(|guest| guest.peer == peer);
            if let Some(guest) = guest.filter(|guest| !guest.cut) {
                guest.down.send(now, peer, &bytes);
            }
        }
        let ahead = LEAD + (self.link.delay_us + 2 * self.link.jitter_us).div_ceil(FRAME_US);
        let tick = self.host.tick() + ahead;
        for guest in &mut self.guests {
            while let Some(packet) = guest.down.pop_due(now) {
                if !guest.cut {
                    guest.client.receive(now, &packet.bytes);
                }
            }
            guest.compare(&self.past);
            if now >= guest.frame_at {
                guest.frame_at = now.plus(FRAME_US);
                let command = guest.command();
                guest.client.frame(now, tick, command);
            }
            while let Some(bytes) = guest.client.poll_transmit(now) {
                if !guest.cut {
                    guest.up.send(now, guest.peer, &bytes);
                }
            }
        }
        self.server_events
            .extend(std::iter::from_fn(|| self.server.poll_event()));
        self.host_events
            .extend(std::iter::from_fn(|| self.host.poll_event()));
    }

    /// Makes the sends that are due as the game's network thread does. With a
    /// mirror, `poll_transmit` makes them, so both servers do it in the same
    /// order.
    fn encode(&mut self) {
        if self.mirror.is_some() {
            return;
        }
        while let Some(job) = self.server.poll_encode_job(self.now) {
            let receivers = job.receivers();
            let begun = Instant::now();
            let done = job.run();
            self.jobs
                .push((receivers, begun.elapsed().as_secs_f64() * 1e6));
            self.server.finish_encode(self.now, done);
        }
    }

    /// Lets the host's loop run, and keeps what it stepped.
    fn step(&mut self) {
        let mut landed = self.host.turn(self.now, &mut self.server);
        landed.extend(self.host.wait(self.now, &mut self.server));
        self.land(landed);
    }

    /// Changes the universe between two ticks. Another recording begins.
    pub fn change<R>(&mut self, change: impl FnOnce(&mut Universe) -> R) -> R {
        let act = |universe: &mut Universe| {
            let changed = change(universe);
            (changed, UniverseRecording::start(universe))
        };
        let (done, landed) = (self.host).with_universe(self.now, &mut self.server, act);
        self.land(landed);
        let (changed, recording) = done.expect("no step panicked");
        let levels = self.recordings.last().expect("a universe").1.clone();
        self.recordings.push((recording, levels));
        changed
    }

    /// Changes what the host adds to the interest of its players.
    pub fn add_interest(&mut self, added: AddedInterest) {
        self.host.add_interest(&mut self.server, added);
    }

    /// The recording of the newest universe.
    pub fn recording(&self) -> &UniverseRecording {
        &self.recordings.last().expect("a universe").0
    }

    /// Keeps the ticks that the host stepped.
    fn land(&mut self, landed: Vec<Landed>) {
        for tick in landed {
            if let Some(mirror) = &mut self.mirror {
                let server = &mut mirror.server;
                assert!(server.can_step(self.now), "the mirror waits");
                server.commands_for(tick.tick);
                server.actions();
                let step = &tick.stepped.step;
                let snapshot = step.snapshots[&step.primary_cell].clone();
                server.stepped_shared(self.now, &tick.input, snapshot);
            }
            let stepped = tick.stepped;
            self.took.push(Took {
                step_us: stepped.step_us,
                view_us: stepped.view_us,
            });
            self.frames.extend(tick.frames);
            for (cell, snapshot) in &stepped.step.snapshots {
                let world = self.past.entry(*cell).or_default();
                world.newest = Some(snapshot.clone());
                if !self.compares {
                    continue;
                }
                let bytes = sim::cell_frame_bytes(&self.frames[cell]).into();
                let state = CellState::stepped(snapshot, bytes, world.state.as_ref());
                world.past.add(state.clone(), (**snapshot).clone());
                if tick.tick.is_multiple_of(PAST / 4) {
                    world.past.forget(tick.tick.saturating_sub(PAST), tick.tick);
                }
                world.state = Some(state);
            }
            let players = self.server.stats().connections.len();
            for entry in &stepped.step.crossings {
                let there = stepped.step.snapshots.get(&entry.target_cell);
                let body = |seat| Some(there?.body(Seat(seat))?.id);
                let is_player = (0..players as u8).any(|seat| body(seat) == Some(entry.sim_id));
                self.crossings += u32::from(is_player);
            }
            let (recording, _) = self.recordings.last_mut().expect("a universe");
            recording.push_tick(
                tick.tick,
                tick.msec,
                tick.input,
                stepped.lifecycle,
                &stepped.step,
            );
        }
    }

    /// Runs the session for so many seconds.
    pub fn run(&mut self, seconds: f64) {
        self.until(seconds, |_| false);
    }

    /// Runs the session until `is_so`, but not longer than `seconds`. Returns
    /// after how many seconds it was so.
    pub fn until(&mut self, seconds: f64, mut is_so: impl FnMut(&Rig) -> bool) -> Option<f64> {
        let begun = self.now;
        while self.now.since(begun) < (seconds * 1e6) as u64 {
            self.turn();
            if is_so(self) {
                return Some(self.now.since(begun) as f64 / 1e6);
            }
        }
        None
    }

    /// Lets `players` players join, and waits until each of them plays.
    pub fn gather(&mut self, players: usize) {
        for _ in 0..players {
            self.join();
        }
        self.wait_for("everybody plays", |rig| {
            rig.guests.iter().all(|guest| guest.client.plays())
        });
        // The one whose packet came first has the first seat.
        self.guests.sort_by_key(|guest| guest.client.seat);
    }

    /// Runs the session until `is_so`. After 30 seconds it is a fault that it is
    /// still not so.
    pub fn wait_for(&mut self, what: &str, is_so: impl Fn(&Rig) -> bool) -> f64 {
        self.until(30.0, is_so).unwrap_or_else(|| {
            self.missed.push(format!("not within 30 s: {what}"));
            30.0
        })
    }

    /// Waits until the client of `seat` has loaded `cell`.
    pub fn wait_live(&mut self, seat: u8, cell: CellId) -> f64 {
        let what = format!("cell {} is live for player {seat}", cell.0);
        self.wait_for(&what, |rig| rig.is_live(seat, cell))
    }

    /// Sends the character of `seat` to the middle of `cell`, and waits until it
    /// is there.
    pub fn walk(&mut self, seat: u8, cell: CellId) -> f64 {
        self.guests[usize::from(seat)].goal = Some(begins(cell));
        let what = format!("player {seat} is in cell {}", cell.0);
        self.wait_for(&what, |rig| rig.home(seat) == Some(cell))
    }

    /// The host stops the world for another module.
    pub fn begin_install(&mut self) {
        self.server.installing(InstallRequest {
            game: "kjk".into(),
            module: "another".into(),
            arrival: String::new(),
            seats: self.server.seats(),
            players: self.server.seats(),
        });
    }

    /// The other module is there. The session goes on in the universe of
    /// `setup`, whose first level must be a module.
    pub fn install(&mut self, setup: Setup) {
        let head = setup.universe(|_| {}).to_head();
        self.load(Saved {
            head,
            levels: setup.levels(),
            cells: setup.cells(),
            added: setup.added,
        });
    }

    /// The session goes on in a game that was saved. The level of its primary
    /// cell must be a module.
    pub fn load(&mut self, saved: Saved) {
        let Saved {
            mut head,
            levels,
            cells,
            added,
        } = saved;
        // The session's ticks go on in the new universe.
        head.tick = self.host.tick();
        let level = |cell| levels[&cell].clone();
        let loaded = Universe::from_head(&head, level, UniverseLoadPolicy::default());
        let mut universe = loaded
            .unwrap_or_else(|error| panic!("the new universe: {error}"))
            .universe;
        universe.set_portals_wait(true);
        let first = universe.cell_mut(head.primary_cell).expect("it is active");
        let after = first.snapshot();
        let level = &levels[&head.primary_cell];
        let announced = Announcement::new(level, None, &after).expect("a module");
        self.server.set_hidden(added.hidden.clone());
        self.server.installed(self.now, announced, &after);
        let recording = UniverseRecording::start(&mut universe);
        self.recordings.push((recording, levels));
        self.past.clear();
        self.frames.clear();
        let (now, server) = (self.now, &mut self.server);
        self.host = UniverseHost::start(now, server, universe, cells, added);
    }

    /// The time that the median tick and the slowest 1% of the ticks took, for
    /// the step and for the search for what each player needs.
    pub fn times(&self) -> String {
        let of = |us: fn(&Took) -> u64| {
            let [median, slow] = times(self.took.iter().map(|took| us(took) as f64));
            format!("{median} and {slow} us")
        };
        format!(
            "median and slowest 1%: step {}, interest {}",
            of(|took| took.step_us),
            of(|took| took.view_us)
        )
    }

    /// The newest world of `cell` on the host.
    pub fn world(&self, cell: CellId) -> Option<&Arc<Snapshot>> {
        self.past.get(&cell)?.newest.as_ref()
    }

    /// What the server knows of the connection of `seat`.
    pub fn connection(&self, seat: u8) -> Option<ConnectionView> {
        let connections = self.server.stats().connections;
        connections.into_iter().find(|view| view.seat == Seat(seat))
    }

    /// The cells of `seat` on the server.
    pub fn cells_of(&self, seat: u8) -> Vec<CellView> {
        self.connection(seat)
            .map_or_else(Vec::new, |view| view.cells)
    }

    /// Whether the client of `seat` has loaded `cell`.
    pub fn is_live(&self, seat: u8, cell: CellId) -> bool {
        self.cells_of(seat)
            .iter()
            .any(|has| has.cell == cell && has.live)
    }

    /// The cell of the character of `seat` on the host.
    pub fn home(&self, seat: u8) -> Option<CellId> {
        let tick = self.host.tick();
        let mut worlds = self.past.iter().filter_map(|(cell, world)| {
            let newest = world.newest.as_ref()?;
            (newest.tick == tick && newest.body(Seat(seat)).is_some()).then_some(*cell)
        });
        worlds.next()
    }

    /// Everything that was wrong for a client, in words.
    pub fn faults(&self) -> Vec<String> {
        let mut found = self.missed.clone();
        for (at, guest) in self.guests.iter().enumerate() {
            let errors = guest.client.cells.errors.iter();
            let errors = errors.map(|(what, times)| ((*what).to_string(), times));
            let faults = guest
                .faults
                .iter()
                .map(|(what, times)| (what.clone(), times));
            for (what, times) in errors.chain(faults) {
                found.push(format!("player {at}: {what} ({times} times)"));
            }
        }
        for event in &self.host_events {
            if let HostEvent::Failed { cell, error } = event {
                found.push(format!("cell {}: {error}", cell.0));
            }
        }
        if let Some(mirror) = self.mirror.as_ref().filter(|mirror| mirror.differ > 0) {
            let Mirror { sent, differ, .. } = mirror;
            found.push(format!(
                "{differ} of {sent} packets are not the classic ones"
            ));
        }
        found
    }

    /// Ends the session and checks it. `pass` and `detail` are what the caller
    /// saw. Besides, nothing may be wrong for any client, and the recording must
    /// replay to the same hashes without a server.
    pub fn end(self, probes: &mut Probes, name: &str, expect: &str, pass: bool, detail: &str) {
        let faults = self.faults();
        let compared: u32 = self.guests.iter().map(|guest| guest.compared).sum();
        let mut ticks = 0;
        let mut differ = Vec::new();
        for (recording, levels) in &self.recordings {
            ticks += recording.ticks.len();
            differ.extend(recording.replay(|cell| levels[&cell].clone()).err());
        }
        probes.check(
            &format!("sessions with cells: {name}"),
            expect,
            pass && faults.is_empty() && compared > 0 && differ.is_empty(),
            format!(
                "{detail}; {compared} snapshots compared, wrong: {faults:?}; \
                 {ticks} ticks replayed, wrong: {differ:?}"
            ),
        );
    }
}
