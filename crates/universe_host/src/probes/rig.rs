//! A whole session in virtual time: a universe in the host's loop, the server,
//! and players over links that lose, delay and reorder their packets.
//!
//! The players' clients are `CellClient`s. They walk with real commands. Every
//! snapshot that a client rebuilds is compared with the world that the host
//! stepped (`Past`), and not with what the server meant to send.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;
use std::time::Instant;

use collision::UNIT;
use collision::trig::atan2_deg;
use net::NetTime;
use net::codec::{CellRebuilt, CellState};
use net::netem::Conditions;
use net::probes::{Probes, worked_us};
use net::session::ClientConfig;
use net::session::cells_client::{CellClient, Made, Rings};
use net::session::cells_msg::CellPlace;
use net::session::cells_rows::MAX_STATE_AGE;
use net::session::msg::{InstallRequest, LevelRequest};
use net::session::probes::config_of;
use net::session::server::{CellAbout, CellView, ConnectionView, Server, ServerEvent};
use net::wire::frame;
use sim::combat::missiles::Missile;
use sim::combat::sheet::{Sheet, Weapon};
use sim::interest::AddedInterest;
use sim::{
    Announcement, CellFrame, CellId, CellKind, Command, DeferredModEvent, FrameMotion, Level,
    PortalSpec, Seat, SimId, SimWorld, Snapshot, TickInput, Universe, UniverseHead,
    UniverseLoadPolicy, UniverseRecording, WorldConfig,
};

use super::compared::{Compared, World};
use super::liar::Liar;
use super::player::{Line, Player};
use super::times::times;
use crate::host::{CellChange, Cells, HostEvent, Landed, NewCell, UniverseHost, Used};
use crate::keeper::Keeper;
use crate::storage::Gone;

/// The time between two turns of the session, and between two frames of a
/// client's game.
const TURN_US: u64 = 2_000;
pub const FRAME_US: u64 = 8_000;
/// A client's commands arrive this many ticks before their tick on a link
/// without jitter.
const LEAD: u64 = 3;
/// How many ticks of its world the host's past has. A row whose state is older
/// is a fault.
const PAST: u64 = 2 * MAX_STATE_AGE;
/// How near a character comes to the place where it goes, in sim units.
const NEAR: f32 = 6.0;
/// The distance between the lanes in which the characters walk, in sim units.
const LANE: f32 = 35.0;
/// A cell that no player uses is stored after so many ticks.
const UNUSED: u64 = 125;

/// Where the first character begins, in metres. The others begin beside it
/// along x, and all of them on the first cell's side of the doorway.
pub const SPAWN: [f32; 3] = [-5.0, 0.0, 0.0];

/// How far two neighbours are apart in the universe, in sim units along x.
const APART: i32 = 200;

/// One cell of a session's universe.
#[derive(Clone)]
pub struct Planned {
    pub id: CellId,
    /// Creatures that walk about.
    pub wanderers: u32,
    /// The tick from which the host can run it. The first cell runs at once.
    pub from: u64,
    pub level: Level,
    /// Its place in the universe, in sim units along x.
    pub begins: i32,
    /// The cell is the inside of this ship.
    pub ship: Option<Ship>,
}

/// A ship in the first cell. Its hull is a shot, because the sim moves a shot by
/// itself.
#[derive(Clone, Copy)]
pub struct Ship {
    /// How high the hull hangs over the first cell's floor while the ship is
    /// docked, in metres. The floor of its inside is as far below the hull.
    pub height: f32,
    /// None before the universe is made.
    pub hull: Option<SimId>,
}

impl Ship {
    /// The hull above a dock at `along`, in sim units along x. It flies upwards,
    /// in metres per second. `owner` is somebody in the first cell.
    pub fn shot(self, owner: SimId, along: f32, up: f32, now_ms: u64) -> Missile {
        Missile {
            owner,
            weapon: Weapon::plain(12, 1, 6, (20, 2), 1, [0, 0, 0]),
            cadence_ms: 400,
            share: 0,
            base: [along, 0.0, self.height / UNIT],
            from_ms: now_ms,
            velocity: [0.0, 0.0, up / UNIT],
            half_size: 0.0,
            blockable: false,
            until_ms: u64::MAX,
            lob: None,
            held: None,
            scripted: false,
            power: false,
        }
    }
}

impl Planned {
    /// The cell's frame before its origin moves.
    fn frame(&self) -> CellFrame {
        if let Some(entity) = self.ship.and_then(|ship| ship.hull) {
            let cell = CellId::ROOT;
            return CellFrame {
                motion: FrameMotion::Anchored { cell, entity },
                ..CellFrame::root(self.id).of_kind(CellKind::Interior)
            };
        }
        let kind = match self.level.is_open_space() {
            true => CellKind::Space,
            false => CellKind::Module,
        };
        CellFrame::at_units(self.id, [self.begins, 0, 0]).of_kind(kind)
    }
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
    /// What each character begins with.
    pub sheet: Sheet,
    /// How many cells run at most.
    pub room: usize,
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
                begins: APART * id as i32,
                ship: None,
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
            sheet: WorldConfig::one_seat().sheet,
            room: usize::MAX,
        }
    }

    /// The universe before its first tick, changed by `change`. Only the first
    /// cell is active. The others are stored until the host runs them. They have
    /// their creatures already.
    fn universe(&mut self, change: impl FnOnce(&mut Universe)) -> Universe {
        let mut universe = self.with_all(change);
        for planned in &self.cells[1..] {
            let stored = universe.demote_cell(planned.id);
            stored.unwrap_or_else(|error| panic!("cell {:?}: {error}", planned.id));
        }
        universe
    }

    /// The same with all cells active. A session with one cell has the universe
    /// that a module of KOTOR has.
    fn with_all(&mut self, change: impl FnOnce(&mut Universe)) -> Universe {
        let most = self.cells.len() as u8;
        let (seats, sheet) = (self.seats, self.sheet);
        let config = |planned: &Planned| WorldConfig {
            seats,
            wanderers: planned.wanderers,
            spawn: SPAWN,
            sheet,
            ..WorldConfig::one_seat()
        };
        let (first, others) = self.cells.split_first_mut().expect("a first cell");
        let (begun, level) = (config(first), first.level.clone());
        let universe = match most {
            1 => Universe::new_single_cell(begun, level),
            _ => Universe::new_multi_cell(most, first.id, first.frame(), begun, level),
        };
        let mut universe = universe.unwrap_or_else(|error| panic!("the first cell: {error}"));
        for planned in others {
            if let Some(ship) = &mut planned.ship {
                let world = universe
                    .cell_mut(first.id)
                    .expect("it is active")
                    .snapshot();
                let owner = world.body(Seat(0)).expect("a character for each seat").id;
                let hull = ship.shot(owner, planned.begins as f32, 0.0, world.time_ms);
                ship.hull = universe.spawn_bolt_in_cell(first.id, hull);
            }
            let (id, level) = (planned.id, planned.level.clone());
            (universe.activate_cell(id, planned.frame(), level, config(planned)))
                .unwrap_or_else(|error| panic!("cell {id:?}: {error}"));
        }
        for portal in &self.portals {
            (universe.add_portal(portal.clone())).expect("the probe's portals are allowed");
        }
        change(&mut universe);
        universe.set_portals_wait(true);
        universe
    }

    pub(super) fn cells(&self) -> Box<RigCells> {
        let cells = self.cells.iter().map(|cell| (cell.id, cell.clone()));
        Box::new(RigCells {
            cells: cells.collect(),
            unused: BTreeMap::new(),
            moves: self.moves.clone(),
            room: self.room,
            living: 0,
            max_active: usize::MAX,
            no_room: BTreeSet::new(),
            called: BTreeSet::new(),
        })
    }

    pub(super) fn levels(&self) -> Levels {
        let levels = self.cells.iter().map(|cell| (cell.id, cell.level.clone()));
        levels.collect()
    }

    /// This session as a save that was made before its first tick. All its cells
    /// ran when `ran` says so, and otherwise only the first one.
    pub fn saved(mut self, ran: bool) -> Saved {
        let mut universe = match ran {
            true => self.with_all(|_| {}),
            false => self.universe(|_| {}),
        };
        Saved {
            head: universe.to_head(),
            area: None,
            levels: self.levels(),
            cells: self.cells(),
            added: self.added,
        }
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
    /// The module that the players load first when the save was made in no module, as in open
    /// space. Its level is that of no cell.
    pub area: Option<Level>,
    pub levels: Levels,
    pub cells: Box<dyn Cells>,
    pub added: AddedInterest,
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
    room: usize,
    /// Active cells run by the universe itself (`Universe::living_cells`).
    living: usize,
    /// The universe's `max_active_cells` cap, as reported by the host.
    max_active: usize,
    /// The cells for which a character waits and that have no room.
    no_room: BTreeSet<CellId>,
    /// The cells of the modules that players wait for.
    called: BTreeSet<CellId>,
}

impl Cells for RigCells {
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        let known = self.cells.get(&cell)?;
        let level = &known.level;
        let announced = level.module().and_then(|_| {
            let world = SimWorld::new(WorldConfig::one_seat(), level.clone());
            Announcement::new(level, None, &world.ok()?.snapshot())
        });
        Some(CellAbout {
            place: CellPlace::Record(format!("arena {}", known.id.0)),
            level: announced,
        })
    }

    fn active_budget(&mut self, living: usize, max_active: usize) {
        self.living = living;
        self.max_active = max_active;
    }

    fn modules_wanted(&mut self, modules: &[String]) -> Vec<String> {
        let mut missing = modules.to_vec();
        missing.retain(|name| {
            let has = |cell: &&Planned| {
                let module = cell.level.module();
                module.is_some_and(|module| module.name.eq_ignore_ascii_case(name))
            };
            let cell = self.cells.values().find(has).map(|cell| cell.id);
            self.called.extend(cell);
            cell.is_none()
        });
        missing
    }

    fn choose(
        &mut self,
        tick: u64,
        used: &BTreeMap<CellId, Used>,
        active: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        let mut changes = Vec::new();
        // The cells for which a character waits come first. Without room, a
        // cell that is only near is stored for them.
        let called = std::mem::take(&mut self.called);
        let all: BTreeSet<&CellId> = used.keys().chain(&called).collect();
        let is_first = |cell: &CellId| {
            called.contains(cell) || used.get(cell).is_some_and(|used| used.waited_for)
        };
        let (first, others): (Vec<CellId>, Vec<CellId>) = (all.into_iter())
            .filter(|cell| !active.contains(cell))
            .partition(|cell| is_first(cell));
        let limit = self.room.min(self.max_active);
        let occupied = active.len().saturating_add(self.living);
        let free = limit.saturating_sub(occupied);
        self.no_room.clear();
        if free == 0 && !first.is_empty() {
            let near = |cell: &&CellId| used.get(cell).is_some_and(|used| used.is_only_near());
            match active.iter().find(near) {
                Some(cell) => changes.push(CellChange::Store(*cell)),
                None => self.no_room.extend(&first),
            }
        }
        for cell in first.iter().chain(&others).take(free) {
            let ready = self.cells.get(cell).filter(|cell| cell.from <= tick);
            changes.extend(ready.map(|planned| {
                CellChange::Activate(Box::new(NewCell {
                    cell: *cell,
                    frame: planned.frame(),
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
        if !error.contains("max_active_cells") {
            self.cells.remove(&cell);
        }
    }

    fn has_no_room(&self, cell: CellId) -> bool {
        self.no_room.contains(&cell)
    }
}

/// A player with the plain client, and its link.
pub struct Guest {
    pub client: CellClient,
    pub line: Line,
    /// Where the character goes to, in sim units along x from the beginning of
    /// the first cell. None: it stands.
    pub goal: Option<f32>,
    /// The whole command of a player who does not walk in a lane.
    pub steers: Option<Command>,
    /// What the player does besides walking.
    pub held: Command,
    /// The characters that are always in exactly one of the client's cells.
    pub watched: Vec<SimId>,
    /// The tick of the last snapshot of the classic form that was looked at.
    classic_at: Option<u64>,
    frame_at: NetTime,
    /// What the client rebuilt.
    pub seen: Compared,
    /// The player lies to the host. What the plain client makes of the host's
    /// answers is then no fault.
    pub liar: Option<Liar>,
}

impl Guest {
    /// The player starts the game again. What was wrong before is not forgotten.
    pub fn connect_again(&mut self, now: NetTime, nonce: u64) {
        let new = CellClient::connect(now, nonce, None);
        let old = std::mem::replace(&mut self.client, new);
        self.client.loads = old.loads;
        self.client.cells.errors = old.cells.errors;
        self.classic_at = None;
    }

    /// The packets that the player sends now.
    fn packets(&mut self, now: NetTime, tick: u64) -> Vec<Vec<u8>> {
        match &mut self.liar {
            Some(liar) => liar.packets(now, tick, &mut self.client),
            None => std::iter::from_fn(|| self.client.poll_transmit(now)).collect(),
        }
    }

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
        steer(self.client.seat, self.goal, self.place(), self.held)
    }

    /// Compares the snapshots that the client rebuilt with the host's worlds.
    fn compare(&mut self, past: &BTreeMap<CellId, World>) {
        let made = self.client.take_made();
        let classic = self.client.newest_classic();
        for Made { cell, tick, .. } in made {
            let here = self.client.cells.cells.get(&cell);
            let made = here.and_then(|here| here.ring.get(tick));
            let last = classic.map(|last| last.tick);
            (self.seen).look(self.client.seat, cell, made, past, last);
        }
        let newest = classic.filter(|_| !self.client.switched);
        if let Some(newest) = newest.filter(|newest| Some(newest.tick) != self.classic_at) {
            self.classic_at = Some(newest.tick);
            self.seen.look_classic(newest);
        }
        let crossings = &self.client.cells.crossings;
        if (crossings.entities()).any(|id| self.seen.hidden.contains(&id)) {
            self.seen.fault("a hidden entity in a crossing");
        }
        for body in self.watched.clone() {
            if self.is_in_two_or_none(body) {
                self.seen.fault("a character in two cells or in none");
            }
        }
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

/// The command that takes a character from `place` to `goal`. Each seat walks
/// in a lane of its own, so nobody is in its way.
pub fn steer(
    seat: Option<Seat>,
    goal: Option<f32>,
    place: Option<[f32; 2]>,
    held: Command,
) -> Command {
    let lane = seat.map_or(0.0, |seat| f32::from(seat.0 % 4));
    let way = (goal.zip(place)).map_or([0.0; 2], |(goal, at)| [goal - at[0], lane * LANE - at[1]]);
    let there = way[0].abs() < NEAR && way[1].abs() < NEAR;
    Command {
        angles: sim::moves::view_angles(0.0, atan2_deg(way[1], way[0])),
        // The client sees the character where it was, so it slows down in time.
        forward: if there {
            0
        } else {
            way[0].hypot(way[1]).clamp(30.0, 127.0) as i8
        },
        ..held
    }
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
    /// The work of the host's network thread since the tick before
    /// (`worked_us`). In a session with a mirror it has the mirror's too.
    pub serve_us: f64,
}

/// A session.
pub struct Rig {
    pub now: NetTime,
    pub server: Server,
    pub host: UniverseHost,
    pub guests: Vec<Guest>,
    /// The players with the game's client.
    pub players: Vec<Player>,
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
    /// The work for the network since the newest tick.
    serve_us: f64,
    /// The sends that were encoded: for how many players, and in how many
    /// microseconds. A session with a mirror has none.
    pub jobs: Vec<(usize, f64)>,
    pub host_events: Vec<HostEvent>,
    pub server_events: Vec<ServerEvent>,
    /// What the mods were told in the finished ticks. It stays empty until the universe keeps
    /// its events (`Universe::keep_mod_events`).
    pub mod_events: Vec<DeferredModEvent>,
    /// How often a player's character went to another cell.
    pub crossings: u32,
    /// What did not happen in time.
    missed: Vec<String>,
}

impl Rig {
    /// A session without players. `change` changes the universe before its first
    /// tick.
    pub fn new(mut setup: Setup, change: impl FnOnce(&mut Universe)) -> Rig {
        let universe = setup.universe(change);
        Self::begin(Begun {
            seats: setup.seats,
            link: setup.link,
            universe,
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
        // Open space is never in the classic form.
        let is_classic = !levels[&universe.primary_cell()].is_open_space();
        let mirror = (levels.len() == 1 && is_classic).then(|| {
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
            players: Vec::new(),
            joined: 0,
            link,
            mirror,
            past: BTreeMap::new(),
            compares: true,
            frames: BTreeMap::new(),
            recordings: vec![(recording, levels)],
            took: Vec::new(),
            serve_us: 0.0,
            jobs: Vec::new(),
            host_events: Vec::new(),
            server_events: Vec::new(),
            mod_events: Vec::new(),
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

    /// The player `guest` is not in this session any more, for example because the host sent
    /// the player to another server.
    pub fn let_go(&mut self, guest: usize) -> Guest {
        self.guests.remove(guest)
    }

    /// The universe has another cell with this level, for the replay of the recording.
    pub fn learn(&mut self, cell: CellId, level: Level) {
        let (_, levels) = self.recordings.last_mut().expect("a universe");
        levels.insert(cell, level);
    }

    /// From now on `keeper` saves the universe.
    pub fn save_with(&mut self, keeper: Keeper) {
        let landed = self.host.save_with(self.now, &mut self.server, keeper);
        self.land(landed);
    }

    /// The players `gone` had left with a ship before the server started again.
    pub fn remember_gone(&mut self, gone: &[Gone]) {
        (self.host).remember_gone(self.now, &mut self.server, gone);
    }

    /// The world of `cell` on the host after `tick`.
    pub fn world_at(&self, cell: CellId, tick: u64) -> Option<&Snapshot> {
        self.past.get(&cell)?.past.at(tick).map(|(_, world)| world)
    }

    /// The player `lost`, who lost the connection, joins again from another address and
    /// has the same place in `guests`. Returns what the old client was.
    pub fn join_again(&mut self, lost: usize) -> Guest {
        let guest = self.newcomer(self.guests[lost].client.token);
        std::mem::replace(&mut self.guests[lost], guest)
    }

    fn newcomer(&mut self, token: Option<u64>) -> Guest {
        let number = self.next_number();
        let mut client = CellClient::connect(self.now, number.into(), token);
        if self.is_crowd() {
            client.rings = Rings::SHORT;
        }
        Guest {
            client,
            line: Line::new(number, self.link),
            goal: None,
            steers: None,
            held: Command::default(),
            watched: Vec::new(),
            classic_at: None,
            frame_at: self.now,
            seen: Compared::new(self.compares_every()),
            liar: None,
        }
    }

    /// Whether so many can play that their snapshots need much memory.
    fn is_crowd(&self) -> bool {
        self.server.seats() > 16
    }

    /// One of so many snapshots of a client is compared.
    fn compares_every(&self) -> u32 {
        if !self.compares {
            u32::MAX
        } else if self.is_crowd() {
            8
        } else {
            1
        }
    }

    /// Another player joins with the game's client. Returns its place in
    /// `players`.
    pub fn join_player(&mut self, config: ClientConfig) -> usize {
        let number = self.next_number();
        let levels = self.recordings.last().expect("a universe").1.clone();
        let mut player = Player::connect(self.now, number, self.link, levels, config);
        player.seen = Compared::new(self.compares_every());
        self.players.push(player);
        self.players.len() - 1
    }

    /// The number of the next client. No two clients of a session have the same
    /// one.
    fn next_number(&mut self) -> u32 {
        self.joined += 1;
        self.joined
    }

    fn lines(&mut self) -> impl Iterator<Item = &mut Line> {
        let guests = self.guests.iter_mut().map(|guest| &mut guest.line);
        guests.chain(self.players.iter_mut().map(|player| &mut player.line))
    }

    /// One turn of everybody's loop.
    fn turn(&mut self) {
        self.now = self.now.plus(TURN_US);
        let now = self.now;
        let to_host = |line: &mut Line| (line.peer, line.at_host(now));
        let arrived = self.lines().map(to_host).collect::<Vec<_>>();
        let begun = worked_us();
        for (peer, packets) in arrived {
            for bytes in packets {
                self.server.receive(now, peer, &bytes);
                if let Some(mirror) = &mut self.mirror {
                    mirror.server.receive(now, peer, &bytes);
                }
            }
        }
        let mut landed = self.host.turn(now, &mut self.server);
        landed.extend(self.host.wait(now, &mut self.server));
        self.serve_us += worked_us() - begun;
        self.land(landed);
        let begun = worked_us();
        self.encode();
        self.transmit();
        self.serve_us += worked_us() - begun;
        let ahead = LEAD + (self.link.delay_us + 2 * self.link.jitter_us).div_ceil(FRAME_US);
        let tick = self.host.tick() + ahead;
        for guest in &mut self.guests {
            for bytes in guest.line.at_player(now) {
                guest.client.receive(now, &bytes);
            }
            guest.compare(&self.past);
            if now >= guest.frame_at {
                guest.frame_at = now.plus(FRAME_US);
                let command = guest.command();
                guest.client.frame(now, tick, command);
            }
            for bytes in guest.packets(now, tick) {
                guest.line.send_up(now, &bytes);
            }
        }
        for player in &mut self.players {
            player.turn(now, &self.past);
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

    /// Gives the server's packets to the players' links.
    fn transmit(&mut self) {
        let now = self.now;
        loop {
            let packet = self.server.poll_transmit(now);
            if let Some(mirror) = &mut self.mirror {
                // The last call of a turn sends nothing, but it can count
                // packets as lost.
                let is_same = mirror.server.poll_transmit(now) == packet;
                mirror.sent += u32::from(packet.is_some());
                mirror.differ += u32::from(!is_same);
            }
            let Some((peer, bytes)) = packet else {
                break;
            };
            if let Some(line) = self.lines().find(|line| line.peer == peer) {
                line.send_down(now, &bytes);
            }
        }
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

    /// The commands of the player in `seat` as the host used them, by tick.
    pub fn used_commands(&self, seat: Seat) -> BTreeMap<u64, Command> {
        let ticks = self.recordings.iter().flat_map(|(one, _)| &one.ticks);
        let used = ticks.filter_map(|tick| Some((tick.tick, *tick.input.get(seat)?)));
        used.collect()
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
                serve_us: std::mem::take(&mut self.serve_us),
            });
            self.frames.extend(tick.frames);
            self.mod_events.extend(tick.events);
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

    /// The player of `guest` leaves the game, so its seat is free at once.
    pub fn leave(&mut self, guest: usize) {
        let client = &mut self.guests[guest].client;
        let seat = client.seat.expect("it plays");
        client.send_frame(frame::DISCONNECT, &[]);
        self.wait_for("the player who leaves is gone", |rig| {
            rig.connection(seat.0).is_none()
        });
        self.guests[guest].line.cut = true;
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

    /// Notes something that went wrong, so that the session fails and says what it was.
    pub fn fault(&mut self, what: String) {
        self.missed.push(what);
    }

    /// Waits until the client of `seat` has loaded `cell`.
    pub fn wait_live(&mut self, seat: u8, cell: CellId) -> f64 {
        let what = format!("cell {} is live for player {seat}", cell.0);
        self.wait_for(&what, |rig| rig.is_live(seat, cell))
    }

    /// Lets `players` players join with the game's client, and waits until each
    /// of them plays.
    pub fn gather_players(&mut self, players: usize, config: &ClientConfig) {
        for _ in 0..players {
            self.join_player(config.clone());
        }
        self.wait_for("everybody plays", |rig| {
            (rig.players.iter()).all(|player| player.client.predicted().is_some())
        });
        self.players.sort_by_key(|player| player.client.seat());
    }

    /// Where the character of `seat` goes to.
    pub fn goal_of(&mut self, seat: u8) -> &mut Option<f32> {
        let has_seat = |player: &Player| player.client.seat() == Some(Seat(seat));
        match self.players.iter().position(has_seat) {
            Some(at) => &mut self.players[at].goal,
            None => &mut self.guests[usize::from(seat)].goal,
        }
    }

    /// Sends the character of `seat` to the middle of `cell`, and waits until it
    /// is there.
    pub fn walk(&mut self, seat: u8, cell: CellId) -> f64 {
        *self.goal_of(seat) = Some(begins(cell));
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
        self.load(setup.saved(false));
    }

    /// The session goes on in a game that was saved. The level of its primary
    /// cell must be a module, unless the save names an area.
    pub fn load(&mut self, saved: Saved) {
        let Saved {
            mut head,
            area,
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
        let mut after = first.snapshot();
        if let Some(area) = &area {
            let config = WorldConfig {
                seats: self.server.seats(),
                ..WorldConfig::one_seat()
            };
            let world = SimWorld::new(config, area.clone());
            after = world.unwrap_or_else(|why| panic!("{why}")).snapshot();
            after.tick = head.tick;
        }
        let level = area.as_ref().unwrap_or(&levels[&head.primary_cell]);
        let announced = Announcement::new(level, None, &after).expect("a module");
        self.server.set_hidden(added.hidden.clone());
        match &area {
            Some(_) => (self.server).reloaded_outside(self.now, announced, &after),
            None => self.server.installed(self.now, announced, &after),
        }
        let recording = UniverseRecording::start(&mut universe);
        for player in &mut self.players {
            player.levels.clone_from(&levels);
            player.installs = Some(level.clone());
        }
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
            let errors = errors.filter(|_| guest.liar.is_none());
            let errors = errors.map(|(what, times)| ((*what).to_string(), times));
            let faults = guest.seen.faults.iter();
            let faults = faults.map(|(what, times)| (what.clone(), times));
            for (what, times) in errors.chain(faults) {
                found.push(format!("player {at}: {what} ({times} times)"));
            }
        }
        for player in &self.players {
            let seat = player.client.seat().map_or(0, |seat| seat.0);
            let faults = player.faults().into_iter();
            found.extend(faults.map(|what| format!("player {seat}: {what}")));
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

    /// Checks the whole session. Nothing may be wrong for any client, and the
    /// recording must replay to the same hashes without a server.
    pub fn judge(&self) -> Judged {
        let guests = self.guests.iter().map(|guest| &guest.seen);
        let seen = guests.chain(self.players.iter().map(|player| &player.seen));
        let replays = self.recordings.iter().filter_map(|(recording, levels)| {
            let error = recording.replay(|cell| levels[&cell].clone()).err()?;
            Some(format!("{error:?}"))
        });
        Judged {
            compared: seen.map(|seen| seen.compared).sum(),
            faults: self.faults(),
            ticks: self.recordings.iter().map(|(one, _)| one.ticks.len()).sum(),
            differ: replays.collect(),
        }
    }

    /// Makes a recording of each cell alone and replays it. The answer has how many ticks the
    /// cells took, how many of them no recording of a cell has, and what was wrong.
    pub fn judge_cells(&self) -> (usize, usize, Vec<String>) {
        let (mut ticks, mut missing, mut wrong) = (0, 0, Vec::new());
        for (recording, levels) in &self.recordings {
            let level = |cell: CellId| levels[&cell].clone();
            let cells: BTreeSet<CellId> = (recording.ticks.iter())
                .flat_map(|tick| tick.step3_deltas.keys().copied())
                .collect();
            for cell in cells {
                let alone = match recording.alone(cell, level) {
                    Ok(alone) => alone,
                    Err(why) => {
                        wrong.push(format!("cell {}: {why}", cell.0));
                        continue;
                    }
                };
                let had = (recording.ticks.iter())
                    .filter(|tick| tick.step3_deltas.contains_key(&cell))
                    .count();
                if had != alone.ticks() + alone.missing.len() {
                    wrong.push(format!("cell {} has {had} ticks", cell.0));
                }
                ticks += had;
                missing += alone.missing.len();
                let replays = alone.parts.iter().map(|part| part.replay(level));
                wrong.extend(replays.filter_map(Result::err));
            }
        }
        (ticks, missing, wrong)
    }

    /// Ends the session and checks it (`judge`). `pass` and `detail` are what
    /// the caller saw.
    pub fn end(self, probes: &mut Probes, name: &str, expect: &str, pass: bool, detail: &str) {
        let judged = self.judge();
        probes.check(
            &format!("sessions with cells: {name}"),
            expect,
            pass && judged.is_right(),
            format!("{detail}; {judged}"),
        );
    }
}

/// What a whole session showed.
#[derive(Default)]
pub struct Judged {
    /// How many snapshots were compared with the host's worlds.
    pub compared: u32,
    /// What was wrong for a client.
    pub faults: Vec<String>,
    /// How many ticks were replayed.
    pub ticks: usize,
    /// The recordings that did not replay to the same hashes.
    pub differ: Vec<String>,
}

impl Judged {
    pub fn is_right(&self) -> bool {
        self.compared > 0 && self.faults.is_empty() && self.differ.is_empty()
    }
}

impl fmt::Display for Judged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} snapshots compared, wrong: {:?}; {} ticks replayed, wrong: {:?}",
            self.compared, self.faults, self.ticks, self.differ
        )
    }
}

pub fn probe_rig_cells_accounts_for_living_cells_and_max_active_budget() {
    let setup = Setup::row(1, Conditions::default(), &[(0, 0), (0, 0), (0, 0)]);
    let mut cells = setup.cells();
    let active = BTreeSet::from([CellId(0)]);

    // 2 living cells + 1 managed active cell fills max_active = 3.
    cells.active_budget(2, 3);
    let used = BTreeMap::from([
        (
            CellId(0),
            Used {
                occupied: true,
                waited_for: false,
                seen: true,
            },
        ),
        (
            CellId(1),
            Used {
                occupied: false,
                waited_for: true,
                seen: true,
            },
        ),
        (CellId(2), Used::default()),
    ]);
    let changes = cells.choose(0, &used, &active);
    assert!(changes.is_empty());
    assert!(cells.has_no_room(CellId(1)));

    // If the managed active cell is only near, store it to make room without over-activating.
    let mut evictable = used.clone();
    evictable.insert(CellId(0), Used::default());
    let changes = cells.choose(0, &evictable, &active);
    assert_eq!(changes.len(), 1);
    assert!(matches!(changes[0], CellChange::Store(CellId(0))));
    assert!(!cells.has_no_room(CellId(1)));

    // When one living cell leaves, only 1 free slot remains so only waited Cell(1) activates.
    cells.active_budget(1, 3);
    let changes = cells.choose(0, &used, &active);
    assert_eq!(changes.len(), 1);
    assert!(matches!(&changes[0], CellChange::Activate(new) if new.cell == CellId(1)));

    // Transient max_active_cells failure preserves the cell; other errors remove it.
    cells.failed(
        CellId(2),
        "cannot activate cell CellId(2): already at max_active_cells=3",
    );
    assert!(cells.about(CellId(2)).is_some());
    cells.failed(CellId(2), "broken level");
    assert!(cells.about(CellId(2)).is_none());
}
