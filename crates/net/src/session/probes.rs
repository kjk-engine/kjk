//! Whole sessions in one thread, in virtual time over `io::SimNet`, from a
//! seed: a host stepping a world at 125 Hz through a `Server`, clients
//! joining, predicting and drawing at their own frame rates, modules
//! installed through the D13 flow, all under `netem` conditions. The same
//! seed runs the same session, byte for byte. `kjk net session` runs these
//! and prints the checks.
//!
//! `run` takes a `Scenario` (the world, the pilots, how levels are built)
//! and a `Setup` (who joins when, the link, how long); `determinism` is
//! the pinned determinism world (the arena, the proving ground installed a
//! third of the way in); the launcher adds a KOTOR module.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use sim::determinism::{self as pinned, GROUND};
use sim::{
    Command, Level, Recorder, Seat, SimRng, SimWorld, Snapshot, SnapshotHash, StepReason,
    TickInput, TickRate, step,
};

use super::client::{
    Client, ClientConfig, ClientEvent, ClientStats, ClockView, Frame, Memory, REBASE_EVERY_US,
    RebaseOn,
};
use super::clock::Margins;
use super::crowd::ChurnMod;
use super::digest::{PacketDigest, PacketLog};
use super::msg::{
    ClockReport, Commands, CopyAssembly, Fragment, InstallRequest, LevelRequest, MAX_SAVE_PARTS,
    Message, Payload, SAVE_PART, SavePart,
};
use super::parts::{CellPart, PART, Part};
use super::server::{
    CopyRefusal, CopySent, EncodeJob, Server, ServerConfig, ServerEvent, ServerStats,
    TAKEOVER_QUIET_US,
};
use crate::handshake::{self, Credentials, Refusal};
use crate::io::SimNet;
use crate::link::{self, Config, Link};
use crate::netem::Conditions;
use crate::probes::quietly;
use crate::wire::{self, Class, HEADER_LEN, frame};
use crate::{NetTime, Peer};

mod transport;
pub(super) use transport::explored;

/// How far behind the next tick a client's view reads its predictions
/// whole (`Client::set_view_from`), as a game's view about does.
const VIEW_BEHIND: u64 = 4;
/// Going back less than this (ms) is rounding.
const VIEW_BACK_MS: f64 = 0.5;

/// What a session is played in and with.
pub trait Scenario {
    /// The host's world, the level it is in, and what joiners build.
    fn start(&mut self) -> (SimWorld, Level, LevelRequest);
    /// A seat's command for a tick, seeing what its client shows (`None`:
    /// it presses nothing and keeps its view).
    fn command(&mut self, seat: Seat, tick: u64, view: Option<&Snapshot>) -> Option<Command>;
    /// What a frame of a seat's client shows, right after its commands.
    fn shows(&mut self, _seat: Seat, _frame: &Frame<'_>) {}
    /// What the host tells a seat's client about the ships that its sensors found.
    fn hears(&mut self, _seat: Seat, _contacts: &super::contacts::SeatContacts) {}
    /// Builds the level a joiner is told to.
    fn level(&mut self, request: &LevelRequest) -> Result<Level, String>;
    /// Plans a module install (the host's and each client's).
    fn plan(&mut self, request: &InstallRequest) -> Result<Level, String>;
    /// Whether the host installs a module after this step.
    fn install_after(&mut self, snapshot: &Snapshot) -> Option<InstallRequest>;
    /// A save the host makes after this step, as the bytes it sends its
    /// players (`Server::save_copy`, I30 P17); none by default.
    fn save_after(&mut self, _snapshot: &Snapshot) -> Option<Vec<u8>> {
        None
    }
    /// The state a reload puts in place of this install's (I30 P13): the
    /// host makes its world from it, numbered from the tick it stopped at,
    /// and every client takes it whole; none (an install) by default.
    fn restored(&mut self, _request: &InstallRequest) -> Option<Snapshot> {
        None
    }
}

/// One client: when it joins, how often it draws, how long its plans take.
#[derive(Debug, Clone, Copy)]
pub struct Joiner {
    pub at_us: u64,
    pub frame_us: u64,
    pub plan_us: u64,
}

/// A session's shape.
#[derive(Debug, Clone)]
pub struct Setup {
    pub name: String,
    pub clients: Vec<Joiner>,
    /// The first client is the host's own, in the host's process: its link
    /// has no conditions and no send rate.
    pub own_first: bool,
    /// The host filters its snapshots (`filter_parts_for_seat`), so a client
    /// rebuilds the view made for its seat and not the host's own snapshot.
    pub filtered: bool,
    /// Each way, host to every client and back.
    pub conditions: Conditions,
    pub seconds: u64,
    /// Snapshots every this many ticks.
    pub every: u8,
    pub seed: u64,
    pub load_wait_us: u64,
    /// How long the host's own plan takes.
    pub host_plan_us: u64,
    /// The first client's datagrams to the host replaced by a corrupted
    /// copy, parts per million: a hostile client (`corrupt`). The host and
    /// the other clients must not notice.
    pub corrupt_ppm: u64,
    /// The second client's link cut, and how it comes back.
    pub cut: Option<Cut>,
    /// The host holds its world (a movie, a break: it steps no ticks)
    /// from and until these times (µs).
    pub hold: Option<(u64, u64)>,
    /// The host's frame, µs: it steps the ticks due at each frame, as a
    /// process stepping in its frames does (0: each on its tick).
    pub host_frame_us: u64,
    /// Frames that run long, the host's (when it has frames) and the
    /// clients'.
    pub hitches: Hitches,
    /// The clients' clock margins.
    pub margins: Margins,
    /// Where the clients' rewinds run and how often.
    pub rewinds: Rewinds,
    /// Every client's rewind and step threads die at this time (µs), as a
    /// panic in a step would (`Client::kill_threads`): it must go on.
    pub kill_threads_at_us: Option<u64>,
}

/// Where a client's rewinds run and how often (`ClientConfig::rebase_on`,
/// `rebase_every_us`): by default the game's cadence, in the caller, so a
/// seed plays the same session byte for byte. On a thread, a rewind lands
/// when the thread is done in wall time: the session's checks must hold
/// however late that is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rewinds {
    pub on: RebaseOn,
    pub every_us: u64,
}

impl Default for Rewinds {
    fn default() -> Self {
        Rewinds {
            on: RebaseOn::Caller,
            every_us: REBASE_EVERY_US,
        }
    }
}

/// The second client's link cut both ways from `from_us` until `until_us`;
/// it comes back from a new address (a new port), with its seat's token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut {
    pub from_us: u64,
    pub until_us: u64,
    pub comeback: Comeback,
}

/// How a cut client comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comeback {
    /// It times out and joins again by itself (`ClientConfig::rejoin_us`);
    /// past the host's timeout, its seat is kept for it.
    Rejoins,
    /// Its process starts again at `until_us`, a new client from the new
    /// address with the old one's token, before the host's timeout: the
    /// host hands it the seat of the connection still open.
    Restarts,
}

/// A client's session, measured.
#[derive(Debug, Clone)]
pub struct ClientReport {
    pub seat: Option<Seat>,
    pub joined_at_us: u64,
    pub stats: ClientStats,
    pub link: link::Stats,
    /// Bytes per second up (to the host) and down, over its time joined.
    pub up_bps: f64,
    pub down_bps: f64,
    /// Rebuilt snapshots compared with the host's, and those that differed.
    pub checked: u64,
    pub wrong: u64,
    /// Each time the clocks started (a join, each resume).
    pub starts: Vec<Start>,
    /// The largest error (ticks) after converging, lead and delay.
    pub worst_after: (f64, f64),
    /// Lead and delay (ticks), the mean over the frames after the first
    /// start converged.
    pub mean_after: (f64, f64),
    pub clock: Option<ClockView>,
    pub memory_max: Memory,
    pub memory_end: Memory,
    pub ended: Option<Refusal>,
    /// Installs this client took part in: agreed, and late (loaded after
    /// the resume).
    pub installs: u64,
    pub late_loads: u64,
    /// Times the host held this client.
    pub holds: u64,
    /// Its seat before its link was cut and after it came back, if it did.
    pub reconnected: Option<(Option<Seat>, Option<Seat>)>,
    /// Why the host ended its connection from the old address.
    pub old_left: Option<Refusal>,
    /// The host's save copies it received whole, in order (I30 P17).
    pub copies: Vec<Vec<u8>>,
    /// The longest from the host's `installing` to this client's
    /// `Installing` event, µs: how long a save copy held an install up.
    pub install_delay_max_us: u64,
    /// Its rewind or step thread died (`Setup::kill_threads_at_us`): the
    /// rest ran in the caller.
    pub threads_lost: bool,
    /// Frames that showed its own seat at an earlier sim time than the
    /// frame before while the clocks ran, and the most by which (ms).
    pub view_backs: u64,
    pub view_back_max_ms: f64,
    /// Every packet the host sent it, and every packet it sent the host.
    pub down: PacketDigest,
    pub up: PacketDigest,
}

/// One run of a client's clocks, from a start (a join, a resume) to the
/// next install or the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Start {
    /// How long the clocks ran, µs.
    pub lasted_us: u64,
    /// When lead and remote delay were first both within half a tick of
    /// their targets, µs after the start.
    pub converged_us: Option<u64>,
}

impl Start {
    /// Converged within `limit_us`, or stopped (an install) before it could
    /// be told.
    pub fn converged_within(&self, limit_us: u64) -> bool {
        self.converged_us.is_some_and(|us| us <= limit_us) || self.lasted_us < limit_us
    }
}

/// A few host states and the ticks after them, for timing restores and
/// re-steps (`bench`).
#[derive(Clone)]
pub struct Sample {
    pub level: Level,
    pub snapshot: Snapshot,
    pub inputs: Vec<TickInput>,
}

/// What a session did.
pub struct Report {
    pub name: String,
    /// The clients' threads were told to die, and when (µs).
    pub threads_killed: bool,
    pub threads_killed_at_us: u64,
    pub seconds: u64,
    pub ticks: u64,
    pub installs: u64,
    /// Steps that asked for a transition.
    pub asks: u64,
    /// Where the host's world ended: its module (empty: a stage), and each
    /// seat's avatar (metres).
    pub place: String,
    pub avatars: Vec<[f32; 3]>,
    /// The host's last snapshot, and its recording replayed.
    pub end: SnapshotHash,
    pub replay: Result<SnapshotHash, String>,
    pub clients: Vec<ClientReport>,
    pub server: ServerStats,
    pub server_ring_max: usize,
    pub events: Vec<String>,
    pub samples: Vec<Sample>,
    /// Datagrams delivered corrupted (`Setup::corrupt_ppm`).
    pub corrupted: u64,
    /// By seat: the view lags (ms) the host applied, with the ticks that
    /// had one: (seat, ticks, mean, max).
    pub lags: Vec<(u8, u64, f64, u16)>,
    /// The saves the host sent its players, in order (`Scenario::save_after`).
    pub saves: Vec<Vec<u8>>,
    /// Of `installs`, the reloads (`Scenario::restored`).
    pub reloads: u64,
    /// How often a client told the host it has another state after an
    /// install.
    pub differed: u64,
    /// How the cut client came back, if one was cut.
    pub comeback: Option<Comeback>,
    /// The session is the same each time, so its packet digests can be
    /// compared. It is not when the clients rewind on threads.
    pub repeats: bool,
    /// The host filtered its snapshots (`Setup::filtered`).
    pub filtered: bool,
}

impl Report {
    /// Every client's rebuilt snapshots matched the host's (and there were
    /// some), and no rebuild failed its check. A filtered snapshot differs
    /// from the host's, so there only the frames' own checks count.
    pub fn exact(&self) -> bool {
        self.clients.iter().all(|c| {
            c.checked > 0 && (c.wrong == 0 || self.filtered) && c.stats.check_failures == 0
        })
    }

    pub fn replayed(&self) -> bool {
        self.replay.as_ref().is_ok_and(|hash| *hash == self.end)
    }
}

enum Host {
    Stepping {
        next: NetTime,
    },
    Planning {
        due: NetTime,
        request: InstallRequest,
    },
    Waiting,
}

#[allow(clippy::large_enum_variant)]
enum Pending {
    Join(LevelRequest),
    Install(InstallRequest),
}

/// Starts building a level, `plan_us` long, once the levels asked for
/// before it are built.
fn plan(plans: &mut VecDeque<(NetTime, Pending)>, plan_us: u64, now: NetTime, pending: Pending) {
    let from = plans.back().map_or(now, |(due, _)| (*due).max(now));
    plans.push_back((from.plus(plan_us), pending));
}

struct Player {
    joiner: Joiner,
    at: Peer,
    client: Option<Client>,
    next_frame: NetTime,
    /// The levels asked for, each due when built: built one after another,
    /// in the order asked, as the game builds them.
    plans: VecDeque<(NetTime, Pending)>,
    last_angles: [i16; 3],
    /// The clocks' current start, while they run.
    start: Option<NetTime>,
    starts: Vec<Start>,
    worst_after: (f64, f64),
    /// Lead and delay summed over the frames after converging, and the
    /// frames.
    sum_after: (f64, f64, u64),
    memory_max: Memory,
    checked: u64,
    wrong: u64,
    installs: u64,
    late_loads: u64,
    holds: u64,
    ended: Option<Refusal>,
    /// The address it sent from before a cut.
    old_at: Option<Peer>,
    reconnected: Option<(Option<Seat>, Option<Seat>)>,
    old_left: Option<Refusal>,
    copies: Vec<Vec<u8>>,
    install_delay_max_us: u64,
    /// Its threads were told to die (`Setup::kill_threads_at_us`).
    killed: bool,
    /// The sim time last shown of its own seat (ms), the frames that
    /// showed an earlier one, and the most by which.
    view_last: Option<f64>,
    view_backs: u64,
    view_back_max_ms: f64,
    down: PacketLog,
    up: PacketLog,
}

/// A client's clocks stop (an install, a new start, the end).
fn stop(start: &mut Option<NetTime>, starts: &mut [Start], now: NetTime) {
    if let (Some(start), Some(run)) = (start.take(), starts.last_mut()) {
        run.lasted_us = now.since(start);
    }
}

const SAMPLES: usize = 12;
/// How long a cut client tries to join again: inside the host's
/// `RECONNECT_US`.
const REJOIN_US: u64 = 30_000_000;
const SAMPLE_TICKS: usize = 25;

pub fn credentials(name: &str) -> Credentials {
    Credentials {
        build: "session-probe".to_string(),
        rules_edition: 0,
        combat_modes: Vec::new(),
        sync_capable: false,
        games: Vec::new(),
        name: name.to_string(),
        reconnect: None,
        client_mods: crate::wire::ClientModsSummary::default(),
        target: Default::default(),
    }
}

pub(super) fn wider(max: &mut Memory, now: Memory) {
    max.ring = max.ring.max(now.ring);
    max.seat_commands = max.seat_commands.max(now.seat_commands);
    max.reassembly = max.reassembly.max(now.reassembly);
    max.own = max.own.max(now.own);
    max.history = max.history.max(now.history);
    max.held_bytes = max.held_bytes.max(now.held_bytes);
    max.window_bytes = max.window_bytes.max(now.window_bytes);
}

/// Frames that run long (a loaded machine, a hitch): each frame, with
/// `ppm` in a million, lasts up to `max_us` longer (uniformly).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hitches {
    pub ppm: u32,
    pub max_us: u32,
}

impl Hitches {
    /// How much longer the next frame lasts.
    fn extra(&self, rng: &mut SimRng) -> u64 {
        if self.ppm > 0 && rng.below(1_000_000) < self.ppm {
            u64::from(rng.below(self.max_us.max(1)))
        } else {
            0
        }
    }
}

/// A host stepping in its frames: each frame steps the ticks due by its
/// start. Without a frame length, each tick is stepped when due.
struct HostFrames {
    frame_us: u64,
    hitches: Hitches,
    rng: SimRng,
    /// The current frame's start, and the next's.
    at: NetTime,
    next: NetTime,
}

impl HostFrames {
    /// A frame starts if one is due at `now`.
    fn advance(&mut self, now: NetTime) {
        if self.frame_us > 0 && now >= self.next {
            self.at = now;
            self.next = now.plus(self.frame_us + self.hitches.extra(&mut self.rng));
        }
    }

    /// Whether the tick due at `due` is stepped at `now`.
    fn steps(&self, due: NetTime, now: NetTime) -> bool {
        if self.frame_us == 0 {
            now >= due
        } else {
            due <= self.at
        }
    }

    /// When the host next steps the tick due at `due`.
    fn when(&self, due: NetTime, now: NetTime) -> NetTime {
        if self.steps(due, now) {
            now
        } else if self.frame_us == 0 {
            due
        } else {
            self.next
        }
    }
}

/// Plays `setup` in `scenario` (see the module docs).
pub fn run(scenario: &mut dyn Scenario, setup: &Setup) -> Report {
    let rate = TickRate::default();
    let (mut world, start_level, request) = scenario.start();
    let mut net = SimNet::new(setup.seed);
    let host_at = net.endpoint();
    let seats = world.snapshot().seats();
    let mut server = Server::new(
        ServerConfig {
            seats,
            rate,
            every: setup.every,
            link: Config::default(),
            load_wait_us: setup.load_wait_us,
            secret: [setup.seed as u8 ^ 0x5a; 32],
            join_key: None,
            credentials: credentials("host"),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: if seats > 4 { 80 } else { 100 },
        },
        request,
    );
    let mut last = world.snapshot();
    let recording_from = |world: &SimWorld, start: &Snapshot, level: &Level| {
        Recorder::new(rate.hz(), start.clone(), level, 100, world.stance_ids())
            .with_script(world.script_state().clone())
    };
    let mut recorder = recording_from(&world, &last, &start_level);
    // A reload ends a recording (it does not replay) and starts the next:
    // each with the level it starts in, and its end.
    let mut recordings: Vec<(sim::Recording, Level)> = Vec::new();
    let mut recording_level = start_level.clone();
    let (mut reloads, mut differed) = (0, 0);
    let mut level_now = start_level.clone();
    let mut installed_levels: Vec<Level> = Vec::new();
    let mut epoch = 0u16;
    let mut hashes: BTreeMap<(u16, u64), SnapshotHash> = BTreeMap::new();
    hashes.insert((epoch, last.tick), last.hash());
    server.stepped(NetTime(0), &TickInput::default(), &last);
    let mut host = Host::Stepping {
        next: NetTime(rate.msec(last.tick + 1) as u64 * 1000),
    };
    let mut host_frames = HostFrames {
        frame_us: setup.host_frame_us,
        hitches: setup.hitches,
        rng: SimRng::new(setup.seed, 0x4057),
        at: NetTime(0),
        next: NetTime(0),
    };
    let mut hitches = SimRng::new(setup.seed, 0x417c);
    let mut players: Vec<Player> = setup
        .clients
        .iter()
        .enumerate()
        .map(|(index, joiner)| {
            let at = net.endpoint();
            if setup.own_first && index == 0 {
                server.in_process(at);
            } else {
                net.set_link(host_at, at, setup.conditions);
            }
            Player {
                joiner: *joiner,
                at,
                client: None,
                next_frame: NetTime(joiner.at_us),
                plans: VecDeque::new(),
                last_angles: [0; 3],
                start: None,
                starts: Vec::new(),
                worst_after: (0.0, 0.0),
                sum_after: (0.0, 0.0, 0),
                memory_max: Memory::default(),
                checked: 0,
                wrong: 0,
                installs: 0,
                late_loads: 0,
                holds: 0,
                ended: None,
                old_at: None,
                reconnected: None,
                old_left: None,
                copies: Vec::new(),
                install_delay_max_us: 0,
                killed: false,
                view_last: None,
                view_backs: 0,
                view_back_max_ms: 0.0,
                down: PacketLog::default(),
                up: PacketLog::default(),
            }
        })
        .collect();
    let end = NetTime(setup.seconds * 1_000_000);
    let mut events = Vec::new();
    let mut installs = 0;
    let mut asks = 0;
    let mut lags: BTreeMap<u8, (u64, u64, u16)> = BTreeMap::new();
    let mut ring_max = 0;
    let mut samples: Vec<Sample> = Vec::new();
    let sample_every = (setup.seconds * u64::from(rate.hz()) / SAMPLES as u64).max(1);
    let mut now = NetTime(0);
    let ms = |at: NetTime| at.0 as f64 / 1000.0;
    let mut spoiler = SimRng::new(setup.seed, 0xc0ff);
    let mut corrupted = 0;
    let hostile = players.first().map(|player| player.at);
    let cut = setup.cut.filter(|_| players.len() > 1);
    let mut cut_state = 0;
    let client_config = ClientConfig {
        link: Config::default(),
        audit: true,
        keep: false,
        margins: setup.margins,
        rejoin_us: if cut.is_some() { REJOIN_US } else { 0 },
        key: None,
        nonce_key: [7; 32],
        rebase_on: setup.rewinds.on,
        rebase_every_us: setup.rewinds.every_us,
        rebuild_beside: false,
        ..ClientConfig::default()
    };
    let mut saves: Vec<Vec<u8>> = Vec::new();
    let mut installing_at: Option<NetTime> = None;
    let mut holding = false;

    while now < end {
        // The second client's link, cut; it comes back from a new address.
        if let Some(cut) = cut {
            let state = u8::from(now.0 >= cut.from_us) + u8::from(now.0 >= cut.until_us);
            if state != cut_state {
                cut_state = state;
                let player = &mut players[1];
                if state == 1 {
                    let lost = Conditions {
                        loss_ppm: 1_000_000,
                        ..setup.conditions
                    };
                    net.set_link(host_at, player.at, lost);
                    player.old_at = Some(player.at);
                    player.reconnected =
                        Some((player.client.as_ref().and_then(Client::seat), None));
                } else {
                    player.at = net.endpoint();
                    net.set_link(host_at, player.at, setup.conditions);
                    if cut.comeback == Comeback::Restarts {
                        let token = player.client.as_ref().and_then(Client::token);
                        let mut credentials = credentials("client 1");
                        credentials.reconnect = token;
                        player.client = Client::connect(
                            credentials,
                            host_at,
                            setup.seed ^ 0x7e57,
                            now,
                            client_config.clone(),
                        )
                        .ok();
                        player.ended = None;
                    }
                }
                events.push(format!(
                    "{:.0} ms: client 1's link {}",
                    ms(now),
                    if state == 1 {
                        "cut"
                    } else {
                        "back, from a new address"
                    }
                ));
            }
        }
        // The host holds its world, and lets it go.
        if let Some((from, until)) = setup.hold {
            let held = now.0 >= from && now.0 < until;
            if held != holding {
                holding = held;
                if held {
                    server.hold();
                } else {
                    server.release(now);
                    host = Host::Stepping {
                        next: now.plus(u64::from(rate.msec(last.tick + 1)) * 1000),
                    };
                }
                events.push(format!(
                    "{:.0} ms: host {} after tick {}",
                    ms(now),
                    if held { "holds" } else { "lets go" },
                    last.tick
                ));
            }
        }
        net.advance_to(now);
        while let Some(datagram) = net.recv(host_at) {
            let ppm = if Some(datagram.from) == hostile {
                setup.corrupt_ppm
            } else {
                0
            };
            let bytes = corrupt(&mut spoiler, ppm, datagram.bytes, &mut corrupted);
            server.receive(datagram.at, datagram.from, &bytes);
        }
        for player in &mut players {
            if let Some(client) = &mut player.client {
                while let Some(datagram) = net.recv(player.at) {
                    client.receive(datagram.at, datagram.from, &datagram.bytes);
                }
            }
        }

        // The host.
        host_frames.advance(now);
        match &host {
            Host::Stepping { next } if !holding && host_frames.steps(*next, now) => {
                let next = *next;
                let tick = last.tick + 1;
                let input = server.commands_for(tick);
                for (seat, _) in input.iter() {
                    let lag = input.view_lag(seat);
                    if lag > 0 {
                        let entry = lags.entry(seat.0).or_insert((0u64, 0u64, 0u16));
                        entry.0 += 1;
                        entry.1 += u64::from(lag);
                        entry.2 = entry.2.max(lag);
                    }
                }
                last = step(
                    &mut world,
                    tick,
                    &input,
                    rate.msec(tick),
                    StepReason::Authority,
                );
                recorder.record(rate.msec(tick), &input, &last);
                asks += u64::from(last.transition.is_some());
                hashes.insert((epoch, tick), last.hash());
                server.stepped(now, &input, &last);
                server.tell_contacts(now, &last);
                if let Some(blob) = scenario.save_after(&last) {
                    let to = server.save_copy(&blob, None).map(|sent| sent.to);
                    events.push(format!(
                        "{:.0} ms: host saves, {} bytes, a copy for seats {to:?}",
                        ms(now),
                        blob.len()
                    ));
                    saves.push(blob);
                }
                for sample in samples.iter_mut() {
                    if sample.inputs.len() < SAMPLE_TICKS && sample.snapshot.tick < tick {
                        sample.inputs.push(input.clone());
                    }
                }
                if tick % sample_every == 0 && samples.len() < SAMPLES {
                    samples.push(Sample {
                        level: level_now.clone(),
                        snapshot: last.clone(),
                        inputs: Vec::new(),
                    });
                }
                host = match scenario.install_after(&last) {
                    Some(request) => {
                        events.push(format!(
                            "{:.0} ms: host installs {} after tick {tick}",
                            ms(now),
                            request.module
                        ));
                        server.installing(request.clone());
                        installing_at = Some(now);
                        Host::Planning {
                            due: now.plus(setup.host_plan_us),
                            request,
                        }
                    }
                    None => Host::Stepping {
                        next: next.plus(u64::from(rate.msec(tick + 1)) * 1000),
                    },
                };
            }
            Host::Planning { due, request } if now >= *due => {
                let request = request.clone();
                let restored = scenario.restored(&request);
                let reload = restored.is_some();
                let committed = scenario.plan(&request).and_then(|level| {
                    let (made, after) = match restored {
                        Some(mut snapshot) => {
                            snapshot.tick = last.tick;
                            world = SimWorld::from_snapshot(&snapshot, level.clone())
                                .map_err(|error| error.to_string())?;
                            let after = world.snapshot();
                            (after.clone(), after)
                        }
                        None => {
                            let made = world
                                .install(level.clone(), request.arrival())
                                .map_err(|error| error.to_string())?;
                            (made, world.snapshot())
                        }
                    };
                    let announcement = sim::Announcement::new(&level, request.arrival(), &made)
                        .ok_or("the plan has no module")?;
                    Ok((level, after, announcement))
                });
                match committed {
                    Ok((level, after, announcement)) => {
                        if reload {
                            let next = recording_from(&world, &after, &level);
                            let ended = std::mem::replace(&mut recorder, next).finish(&last);
                            recordings.push((
                                ended,
                                std::mem::replace(&mut recording_level, level.clone()),
                            ));
                            reloads += 1;
                            events.push(format!(
                                "{:.0} ms: host reloads after tick {}",
                                ms(now),
                                after.tick
                            ));
                        } else {
                            recorder.install(announcement.clone());
                        }
                        epoch = epoch.wrapping_add(1);
                        hashes.insert((epoch, after.tick), after.hash());
                        if reload {
                            server.reloaded(now, announcement, &after);
                        } else {
                            server.installed(now, announcement, &after);
                        }
                        installed_levels.push(level.clone());
                        level_now = level;
                        last = after;
                        installs += 1;
                        host = Host::Waiting;
                    }
                    Err(error) => {
                        events.push(format!("{:.0} ms: host install failed: {error}", ms(now)));
                        break;
                    }
                }
            }
            Host::Waiting if server.can_step(now) => {
                host = Host::Stepping {
                    next: now.plus(u64::from(rate.msec(last.tick + 1)) * 1000),
                };
            }
            _ => {}
        }
        while let Some(event) = server.poll_event() {
            match event {
                ServerEvent::Resumed { tick, late } => {
                    events.push(format!(
                        "{:.0} ms: resumed after tick {tick}, {} late loader(s)",
                        ms(now),
                        late.len()
                    ));
                    for player in &mut players {
                        if late.contains(&player.at) {
                            player.late_loads += 1;
                        }
                    }
                }
                ServerEvent::Joined { peer, seat, .. } => {
                    events.push(format!("{:.0} ms: {peer:?} took seat {}", ms(now), seat.0));
                }
                ServerEvent::InstallDiffers { peer, epoch } => {
                    differed += 1;
                    events.push(format!(
                        "{:.0} ms: {peer:?}'s install of epoch {epoch} differs",
                        ms(now)
                    ));
                }
                ServerEvent::Left { peer, why, .. } => {
                    events.push(format!("{:.0} ms: {peer:?} left: {why}", ms(now)));
                    for player in &mut players {
                        if player.old_at == Some(peer) {
                            player.old_left = Some(why.clone());
                        }
                    }
                }
                ServerEvent::Refused { peer, refusal } => {
                    events.push(format!("{:.0} ms: {peer:?} refused: {refusal}", ms(now)));
                }
                ServerEvent::ModComponentBudget {
                    mod_id,
                    bytes,
                    limit,
                    count,
                } => {
                    events.push(format!(
                        "{:.0} ms: mod {mod_id} component budget warning ({bytes} B > {limit} B, #{count})",
                        ms(now)
                    ));
                }
                ServerEvent::ModNoticesDropped {
                    peer,
                    seat,
                    dropped,
                } => {
                    events.push(format!(
                        "{:.0} ms: dropped {dropped} mod notices for seat {} ({peer})",
                        ms(now),
                        seat.0
                    ));
                }
                // This harness has no lobby, so its host never moves seat. It has
                // one cell.
                ServerEvent::Loaded { .. }
                | ServerEvent::CellRefused { .. }
                | ServerEvent::Asked { .. }
                | ServerEvent::LobbyJoined { .. }
                | ServerEvent::LobbyLeft { .. }
                | ServerEvent::LobbyChoose { .. }
                | ServerEvent::LobbyReady { .. }
                | ServerEvent::LobbyClientMods { .. }
                | ServerEvent::Moved { .. } => {}
            }
        }
        ring_max = ring_max.max(server.held());

        // The clients.
        for (index, player) in players.iter_mut().enumerate() {
            if player.client.is_none() && now.0 >= player.joiner.at_us {
                player.client = Client::connect(
                    credentials(&format!("client {index}")),
                    host_at,
                    setup.seed.wrapping_mul(31).wrapping_add(index as u64 + 1),
                    now,
                    client_config.clone(),
                )
                .ok();
                if let Some(client) = &mut player.client
                    && setup.own_first
                    && index == 0
                {
                    client.in_process();
                }
            }
            let Some(client) = &mut player.client else {
                continue;
            };
            for (tick_epoch, tick, hash) in client.take_audit() {
                player.checked += 1;
                if hashes.get(&(tick_epoch, tick)) != Some(&hash) {
                    player.wrong += 1;
                }
            }
            while let Some(event) = client.poll_event() {
                match event {
                    ClientEvent::NeedLevel(request) => {
                        plan(
                            &mut player.plans,
                            player.joiner.plan_us,
                            now,
                            Pending::Join(request),
                        );
                    }
                    ClientEvent::Installing(request) => {
                        plan(
                            &mut player.plans,
                            player.joiner.plan_us,
                            now,
                            Pending::Install(request),
                        );
                        stop(&mut player.start, &mut player.starts, now);
                        let delay = installing_at.map_or(0, |at| now.since(at));
                        player.install_delay_max_us = player.install_delay_max_us.max(delay);
                    }
                    ClientEvent::SaveCopy(copy) => player.copies.push(copy),
                    ClientEvent::Contacts(contacts) => {
                        if let Some(seat) = client.seat() {
                            scenario.hears(seat, &contacts);
                        }
                    }
                    ClientEvent::Installed { agreed, .. } => {
                        player.installs += u64::from(agreed);
                    }
                    ClientEvent::Held { .. } => {
                        player.holds += 1;
                        stop(&mut player.start, &mut player.starts, now);
                    }
                    ClientEvent::Playing { .. } => {
                        stop(&mut player.start, &mut player.starts, now);
                        player.start = Some(now);
                        player.view_last = None;
                        player.starts.push(Start {
                            lasted_us: 0,
                            converged_us: None,
                        });
                    }
                    ClientEvent::Rejoining { .. } => {
                        events.push(format!("{:.0} ms: client {index} rejoins", ms(now)));
                    }
                    ClientEvent::Ended(why) => {
                        events.push(format!("{:.0} ms: client {index} ended: {why}", ms(now)));
                        player.ended = Some(why);
                    }
                    ClientEvent::Welcome(welcome) => {
                        if let Some((_, after)) = &mut player.reconnected {
                            *after = Some(welcome.seat);
                        }
                    }
                    _ => {}
                }
            }
            if let Some((due, _)) = player.plans.front()
                && now >= *due
                && let Some((_, pending)) = player.plans.pop_front()
            {
                let level = match &pending {
                    Pending::Join(request) => scenario.level(request),
                    Pending::Install(request) => scenario.plan(request),
                };
                client.provide_level(now, level);
            }
            if now >= player.next_frame {
                player.next_frame = player
                    .next_frame
                    .plus(player.joiner.frame_us + setup.hitches.extra(&mut hitches));
                let command = client.seat().zip(client.next_tick()).map(|(seat, tick)| {
                    scenario
                        .command(seat, tick, client.predicted())
                        .unwrap_or(Command {
                            angles: player.last_angles,
                            ..Command::default()
                        })
                });
                let command = command.unwrap_or(Command::default());
                player.last_angles = command.angles;
                if setup
                    .kill_threads_at_us
                    .is_some_and(|at| now.0 >= at && !player.killed)
                {
                    player.killed = true;
                    client.kill_threads();
                }
                // As a view does: whole snapshots from a few ticks back,
                // this seat's body alone before (`Client::set_view_from`).
                if let Some(next) = client.next_tick() {
                    client.set_view_from(next.saturating_sub(VIEW_BEHIND));
                }
                let seat = client.seat();
                let shown = client.frame(now, command).map(|frame| {
                    if let Some(seat) = seat {
                        scenario.shows(seat, &frame);
                    }
                    let (previous, current) =
                        (frame.predicted.previous(), frame.predicted.current());
                    previous.time_ms as f64
                        + f64::from(frame.predicted.alpha())
                            * (current.time_ms as f64 - previous.time_ms as f64)
                });
                // While the clocks run, what is shown of this seat goes
                // forward, never back (a rewind moves where, not when).
                match (shown, client.clock().is_some()) {
                    (Some(at), true) => {
                        if let Some(last) = player.view_last
                            && at + VIEW_BACK_MS < last
                        {
                            player.view_backs += 1;
                            player.view_back_max_ms = player.view_back_max_ms.max(last - at);
                        }
                        player.view_last = Some(at);
                    }
                    _ => player.view_last = None,
                }
                if let (Some(view), Some(start), Some(run)) =
                    (client.clock(), player.start, player.starts.last_mut())
                {
                    let within = view.lead_error.abs() < 0.5 && view.delay_error.abs() < 0.5;
                    match run.converged_us {
                        None if within => run.converged_us = Some(now.since(start)),
                        Some(_) => {
                            let worst = &mut player.worst_after;
                            worst.0 = worst.0.max(view.lead_error.abs());
                            worst.1 = worst.1.max(view.delay_error.abs());
                            let sum = &mut player.sum_after;
                            *sum = (sum.0 + view.lead, sum.1 + view.delay, sum.2 + 1);
                        }
                        None => {}
                    }
                }
                wider(&mut player.memory_max, client.memory());
            }
        }

        // Sending.
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if let Some(player) = players
                .iter_mut()
                .find(|player| player.at == to || player.old_at == Some(to))
            {
                player.down.sent(now, &bytes);
            }
            net.send(host_at, to, &bytes);
        }
        for player in &mut players {
            if let Some(client) = &mut player.client {
                while let Some((to, bytes)) = client.poll_transmit(now) {
                    player.up.sent(now, &bytes);
                    net.send(player.at, to, &bytes);
                }
            }
        }

        // The next moment anything happens.
        let mut next = end;
        let mut consider = |at: Option<NetTime>| {
            if let Some(at) = at {
                next = next.min(at);
            }
        };
        consider(match &host {
            Host::Stepping { next } => Some(host_frames.when(*next, now)),
            Host::Planning { due, .. } => Some(*due),
            Host::Waiting => Some(now.plus(1000)),
        });
        consider(net.next_arrival());
        consider(server.next_deadline());
        for player in &players {
            match &player.client {
                None => consider(Some(NetTime(player.joiner.at_us))),
                Some(client) => {
                    consider(Some(player.next_frame));
                    consider(client.next_deadline());
                    consider(player.plans.front().map(|(due, _)| *due));
                }
            }
        }
        now = next.max(now.plus(1));
    }

    for player in &mut players {
        stop(&mut player.start, &mut player.starts, now);
    }
    let end_hash = last.hash();
    recordings.push((recorder.finish(&last), recording_level));
    // Each recording replays to its own end; the last one's is the report's.
    let mut replay = Err("no recording".to_string());
    for (recording, level) in &recordings {
        replay = recording
            .play_with(level, &mut |announcement| {
                installed_levels
                    .iter()
                    .find(|level| announcement.check(level).is_ok())
                    .cloned()
                    .ok_or_else(|| format!("no level for {}", announcement.module))
            })
            .map(|snapshot| snapshot.hash())
            .map_err(|divergence| {
                format!(
                    "diverged at tick {}{}",
                    divergence.tick,
                    divergence
                        .reason
                        .map_or_else(String::new, |reason| format!(": {reason}"))
                )
            })
            .and_then(|hash| {
                if hash == recording.end {
                    Ok(hash)
                } else {
                    Err(format!(
                        "a recording ends at {}, not {}",
                        hash.short(),
                        recording.end.short()
                    ))
                }
            });
        if replay.is_err() {
            break;
        }
    }

    let seconds_of =
        |player: &Player| (setup.seconds as f64 - player.joiner.at_us as f64 / 1e6).max(1e-3);
    let clients = players
        .iter()
        .map(|player| {
            let client = player.client.as_ref();
            let link = client
                .and_then(Client::link_stats)
                .unwrap_or(link::Stats::default());
            ClientReport {
                seat: client.and_then(Client::seat),
                joined_at_us: player.joiner.at_us,
                stats: client.map_or_else(ClientStats::default, Client::stats),
                link,
                up_bps: link.bytes_sent as f64 / seconds_of(player),
                down_bps: link.bytes_received as f64 / seconds_of(player),
                checked: player.checked,
                wrong: player.wrong,
                starts: player.starts.clone(),
                worst_after: player.worst_after,
                mean_after: {
                    let (lead, delay, frames) = player.sum_after;
                    let frames = frames.max(1) as f64;
                    (lead / frames, delay / frames)
                },
                clock: client.and_then(Client::clock),
                memory_max: player.memory_max,
                memory_end: client.map_or(Memory::default(), Client::memory),
                ended: player.ended.clone(),
                reconnected: player.reconnected,
                old_left: player.old_left.clone(),
                installs: player.installs,
                late_loads: player.late_loads,
                copies: player.copies.clone(),
                install_delay_max_us: player.install_delay_max_us,
                holds: player.holds,
                threads_lost: client.is_some_and(Client::threads_lost),
                view_backs: player.view_backs,
                view_back_max_ms: player.view_back_max_ms,
                down: player.down.clone().finish(now),
                up: player.up.clone().finish(now),
            }
        })
        .collect();
    Report {
        name: setup.name.clone(),
        threads_killed: setup.kill_threads_at_us.is_some(),
        threads_killed_at_us: setup.kill_threads_at_us.unwrap_or(0),
        seconds: setup.seconds,
        ticks: recordings
            .iter()
            .map(|(recording, _)| recording.ticks.len() as u64)
            .sum(),
        installs,
        asks,
        place: last
            .place
            .as_ref()
            .map_or_else(String::new, |place| place.module.clone()),
        avatars: last
            .entities
            .iter()
            .filter(|entity| matches!(entity.kind, sim::Kind::Avatar(_)))
            .map(|entity| entity.position)
            .collect(),
        end: end_hash,
        replay,
        clients,
        server: server.stats(),
        server_ring_max: ring_max,
        events,
        samples,
        corrupted,
        lags: lags
            .into_iter()
            .map(|(seat, (ticks, sum, max))| (seat, ticks, sum as f64 / ticks.max(1) as f64, max))
            .collect(),
        saves,
        reloads,
        differed,
        comeback: cut.map(|cut| cut.comeback),
        repeats: setup.rewinds.on == RebaseOn::Caller,
        filtered: setup.filtered,
    }
}

/// With `ppm` chance, a corrupted copy of `bytes` in their place (counted):
/// flipped bits, a cut, or random bytes spliced in; half the time the
/// session header is kept, so the corruption reaches the frames behind it
/// (with a fresh packet number, so the link does not drop it as a
/// duplicate).
fn corrupt(rng: &mut SimRng, ppm: u64, bytes: Vec<u8>, count: &mut u64) -> Vec<u8> {
    if ppm == 0 || u64::from(rng.below(1_000_000)) >= ppm || bytes.is_empty() {
        return bytes;
    }
    *count += 1;
    let mut out = bytes;
    let keep = if rng.below(2) == 0 && out.len() > HEADER_LEN {
        let seq = rng.below(65_536) as u16;
        out[9..11].copy_from_slice(&seq.to_le_bytes());
        HEADER_LEN
    } else {
        0
    };
    mutate(rng, &mut out, keep);
    out
}

/// One seeded mutation of `bytes` after the first `keep`.
fn mutate(rng: &mut SimRng, bytes: &mut Vec<u8>, keep: usize) {
    let span = |rng: &mut SimRng, len: usize| keep + rng.below((len - keep).max(1) as u32) as usize;
    match rng.below(4) {
        0 => {
            for _ in 0..1 + rng.below(4) {
                if bytes.len() > keep {
                    let at = span(rng, bytes.len());
                    bytes[at] ^= 1 << rng.below(8);
                }
            }
        }
        1 => {
            let at = span(rng, bytes.len());
            bytes.truncate(at);
        }
        2 => {
            let at = span(rng, bytes.len()).min(bytes.len());
            let noise: Vec<u8> = (0..1 + rng.below(16))
                .map(|_| rng.below(256) as u8)
                .collect();
            bytes.splice(at..at, noise);
        }
        _ => {
            if bytes.len() > keep {
                let at = span(rng, bytes.len());
                bytes[at] = rng.below(256) as u8;
            }
        }
    }
}

/// What the decoder mutation run found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mutations {
    pub tried: u64,
    /// Must be 0.
    pub panics: u64,
    /// Corrupted inputs a decoder still took (legal bytes by chance).
    pub accepted: u64,
    /// Commands frames taken whose ticks do not run one by one up to their
    /// newest (the edges unmutated too). Must be 0.
    pub broken: u64,
}

/// Seeded corruptions of valid session bytes (every message, a commands
/// frame of `MAX_COMMANDS`, frames whose ticks end at the last `u64`, a
/// clock report, a snapshot payload with its seat commands, a fragment)
/// through their decoders, `count` in all, each under `catch_unwind`
/// (`quietly`: other threads' panics still print).
/// Commands frames also go, in session packets, to a host with a player
/// loaded, which takes them for the next tick.
pub fn decoder_mutations(count: u64, seed: u64) -> Mutations {
    let mut corpus = corpus();
    let mut rng = SimRng::new(seed, 0xdec0);
    let mut found = Mutations::default();
    let base = {
        let mut base = TickInput::default();
        base.insert(Seat(0), Command::default());
        base
    };
    let mut host = loaded_host();
    if let Some((_, _, snapshot)) = &host {
        corpus.push((Decoder::Commands, commands_from(0, snapshot.tick + 1)));
    }
    let edges: Vec<Vec<u8>> = [u64::MAX, u64::MAX - super::msg::MAX_COMMANDS as u64 + 1]
        .into_iter()
        .map(|first| commands_from(0, first))
        .collect();
    for bytes in &edges {
        match quietly(|| Commands::decode(bytes).map(|c| ticks_hold(&c))) {
            Ok(Ok(false)) => found.broken += 1,
            Ok(_) => {}
            Err(_) => found.panics += 1,
        }
        corpus.push((Decoder::Commands, bytes.clone()));
    }
    let mut seq = 1000u16;
    for _ in 0..count {
        let (kind, original) = &corpus[rng.below(corpus.len() as u32) as usize];
        let mut bytes = original.clone();
        mutate(&mut rng, &mut bytes, 0);
        let mut broken = false;
        let result = quietly(std::panic::AssertUnwindSafe(|| match kind {
            Decoder::Message => Message::decode(&bytes).is_ok(),
            Decoder::Commands => {
                if let Some((server, hand, snapshot)) = &mut host {
                    seq = seq.wrapping_add(1);
                    let mut packet = Vec::new();
                    wire::Header {
                        session: hand.link.session(),
                        seq,
                        ack: None,
                    }
                    .encode(&mut packet);
                    wire::put_frame(&mut packet, frame::COMMANDS, &bytes);
                    server.receive(NetTime(0), hand.at, &packet);
                    let _ = server.commands_for(snapshot.tick + 1);
                }
                let decoded = Commands::decode(&bytes);
                broken = decoded.as_ref().is_ok_and(|commands| !ticks_hold(commands));
                decoded.is_ok()
            }
            Decoder::Clock => ClockReport::decode(&bytes).is_ok(),
            Decoder::Payload => Payload::read(&bytes)
                .and_then(|payload| payload.read_seats(&base))
                .is_ok(),
            Decoder::Cell => Payload::read_cell(0, 1, &bytes)
                .and_then(|payload| {
                    let _ = payload.form.rebuild(&payload.header, payload.packed, None);
                    payload.read_behind(&base)
                })
                .is_ok(),
            Decoder::Fragment => Fragment::decode(&bytes).is_ok(),
        }));
        found.tried += 1;
        found.broken += u64::from(broken);
        match result {
            Ok(accepted) => found.accepted += u64::from(accepted),
            Err(_) => {
                found.panics += 1;
                host = loaded_host();
            }
        }
    }
    found
}

/// A commands frame of `epoch`: `MAX_COMMANDS` ticks from `first`, as far
/// as they go before the last `u64`.
fn commands_from(epoch: u16, first: u64) -> Vec<u8> {
    let mut commands = Commands::new(epoch, first.checked_sub(1));
    let mut tick = Some(first);
    while let Some(at) = tick.filter(|_| commands.len() < super::msg::MAX_COMMANDS) {
        let command = pinned::pilot(7, at % 1000, 1)
            .get(Seat(0))
            .copied()
            .unwrap_or(Command::default());
        commands.push(at, command, 60);
        tick = at.checked_add(1);
    }
    let mut bytes = Vec::new();
    commands.encode(&mut bytes);
    bytes
}

/// Whether a commands frame's ticks run one by one up to its newest.
fn ticks_hold(commands: &Commands) -> bool {
    let ticks: Vec<u64> = commands.iter().map(|(tick, _, _)| tick).collect();
    ticks
        .windows(2)
        .all(|pair| pair[0].checked_add(1) == Some(pair[1]))
        && ticks.last().is_none_or(|last| *last == commands.newest)
}

/// Which decoder a corpus entry is for.
#[derive(Debug, Clone, Copy)]
enum Decoder {
    Message,
    Commands,
    Clock,
    Payload,
    /// The joined parts of a large snapshot of tick 1.
    Cell,
    Fragment,
}

/// Valid encodings of everything the session sends.
fn corpus() -> Vec<(Decoder, Vec<u8>)> {
    let ground = pinned::proving_ground();
    let mut world = SimWorld::new(pinned::Setup::pinned().world, Level::arena())
        .unwrap_or_else(|error| panic!("the determinism world: {error}"));
    let before = world.snapshot();
    let mut input = TickInput::default();
    for seat in 0..4 {
        input.insert(
            Seat(seat),
            pinned::pilot(7, 1, 4)
                .get(Seat(seat))
                .copied()
                .unwrap_or(Command::default()),
        );
    }
    let after = step(&mut world, 1, &input, 8, StepReason::Authority);
    let installed = world.install(ground.clone(), None).ok();
    let announcement = installed
        .as_ref()
        .and_then(|after| sim::Announcement::new(&ground, None, after));
    let (a, b) = (
        crate::codec::Stepped::new(&before),
        crate::codec::Stepped::new(&after),
    );
    let mut payloads = Vec::new();
    for base in [None, Some(&a)] {
        let mut frame = Vec::new();
        crate::codec::encode_frame(0, &b, base, &mut frame);
        let mut payload = Vec::new();
        super::msg::put_payload_head(&mut payload, 1234, 2);
        super::msg::put_payload_body(&mut payload, &frame, &input, &TickInput::default());
        payloads.push(payload);
    }
    let request = InstallRequest {
        game: "kjk".into(),
        module: GROUND.into(),
        arrival: String::new(),
        seats: 4,
        players: 2,
    };
    let mut messages = vec![
        Message::Welcome(super::msg::Welcome {
            seat: Seat(1),
            seats: 4,
            hz: 125,
            every: 2,
            tick: 1234,
            epoch: 3,
            token: 99,
            stances: true,
            collision: 0,
            allow_client_mods: true,
            ja_assets: true,
            host_target: crate::wire::PeerTarget::current(),
        }),
        Message::Level(LevelRequest::Stage(Level::arena().id())),
        Message::Snapshot(&payloads[0]),
        Message::Installing {
            request,
            payload: &payloads[1],
        },
        Message::Hold {
            payload: &payloads[1],
        },
        Message::Resume { tick: 99 },
        Message::Loaded {
            epoch: 1,
            tick: 7,
            check: crate::codec::Check([9; 8]),
        },
        Message::Resync,
        Message::Action(sim::action::Action::Take {
            container: 3,
            item: 0x7c00_0001,
            count: None,
        }),
        Message::Action(sim::action::Action::Put {
            container: 3,
            item: 0x7c00_0002,
            count: Some(2),
        }),
        Message::Action(sim::action::Action::TakeAll(12)),
        Message::Notice("taken by Carth".into()),
        Message::Screen(sim::notice::Screen::Store {
            store: 7,
            markup: -10,
            markdown: 25,
        }),
        Message::Screen(sim::notice::Screen::Upgrade { item: None }),
        Message::Screen(sim::notice::Screen::MessageBox { strref: 42 }),
        Message::Sound(sim::notice::Sound::new(7, "c_tach_bat1")),
        Message::SaveCopy(SavePart {
            copy: 3,
            part: 0,
            parts: 2,
            bytes: &[7; SAVE_PART],
        }),
        Message::SaveCopy(SavePart {
            copy: 3,
            part: 1,
            parts: 2,
            bytes: &[9; 10],
        }),
    ];
    messages.extend(
        super::notice_probes::every_notice()
            .into_iter()
            .map(Message::Told),
    );
    if let Some(announcement) = &announcement {
        messages.push(Message::Level(LevelRequest::Module(announcement.clone())));
        messages.extend([false, true].map(|keyframe| Message::Installed {
            epoch: 1,
            keyframe,
            announcement: announcement.clone(),
        }));
    }
    let none: &[u32] = &[];
    let cells = [
        (None, none),
        (Some((a.tick, a.parts())), none),
        (Some((a.tick, a.parts())), &[0, 1, 5, 300]),
    ]
    .map(|(base, waiting)| {
        let mut bytes = Vec::new();
        crate::codec::encode_cell(b.tick, b.parts(), base, &mut bytes);
        let waiting = waiting.iter().copied();
        super::msg::put_cell_seats(
            &mut bytes,
            &input,
            &TickInput::default(),
            None,
            waiting,
            &[],
        );
        bytes
    });
    let large = vec![7; PART + 10];
    messages.extend((0..).map_while(|part| Part::of(&large, part)).map(|part| {
        Message::CellSnapshot(CellPart {
            cell: 0,
            epoch: 1,
            tick: 300,
            part,
        })
    }));
    let mut corpus: Vec<(Decoder, Vec<u8>)> = messages
        .iter()
        .map(|message| (Decoder::Message, message.to_bytes()))
        .collect();
    let mut commands = Commands::new(2, Some(40));
    for tick in 41..41 + super::msg::MAX_COMMANDS as u64 {
        let command = pinned::pilot(7, tick, 1)
            .get(Seat(0))
            .copied()
            .unwrap_or(Command::default());
        commands.push(tick, command, 60 + (tick % 3) as u16);
    }
    let mut bytes = Vec::new();
    commands.encode(&mut bytes);
    corpus.push((Decoder::Commands, bytes));
    let mut bytes = Vec::new();
    ClockReport {
        least: Some((77, -1500)),
        late: 2,
        substituted: 3,
        miss: Some(75),
    }
    .encode(&mut bytes);
    corpus.push((Decoder::Clock, bytes));
    corpus.extend(cells.map(|cell| (Decoder::Cell, cell)));
    for payload in &payloads {
        corpus.push((Decoder::Payload, payload.clone()));
        let chunk = &payload[..payload.len().min(super::msg::FRAGMENT)];
        let mut bytes = Vec::new();
        Fragment {
            tick: 1,
            index: 0,
            count: 1,
            bytes: chunk,
        }
        .encode(&mut bytes);
        corpus.push((Decoder::Fragment, bytes));
    }
    corpus
}

// ---------------------------------------------------------------------------
// Save copies.

/// Save copies in parts (I30 P17). A copy is split, coded, decoded and
/// joined again. A copy cut short is dropped whole when the next begins. A
/// part out of turn is not held. The decoder refuses malformed parts. A
/// host refuses an empty copy and one over the cap, and sends one to no one
/// when no player has joined.
pub fn copy_probes() -> crate::probes::Probes {
    let mut probes = crate::probes::Probes::default();
    let blob: Vec<u8> = (0..SAVE_PART * 3 + SAVE_PART / 2)
        .map(|at| (at * 7 % 251) as u8)
        .collect();
    let coded = |copy: u32, blob: &[u8]| -> Vec<Vec<u8>> {
        SavePart::split(copy, blob)
            .map(|part| Message::SaveCopy(part).to_bytes())
            .collect()
    };
    // The copies the messages join to, and the bytes still held after.
    let joined = |messages: &[Vec<u8>]| -> (Vec<Vec<u8>>, usize) {
        let mut assembly = CopyAssembly::default();
        let out = messages
            .iter()
            .filter_map(|bytes| match Message::decode(bytes) {
                Ok(Message::SaveCopy(part)) => assembly.take(&part),
                _ => None,
            })
            .collect();
        (out, assembly.held())
    };
    let whole = coded(1, &blob);
    let (out, held) = joined(&whole);
    probes.check(
        "save copies: joined",
        "four parts decode and join to the same bytes",
        whole.len() == 4 && out == [blob.clone()] && held == 0,
        format!(
            "{} parts, {} copies out, {held} bytes held",
            whole.len(),
            out.len()
        ),
    );
    let short = &blob[..SAVE_PART + 10];
    let mut cut = coded(7, &blob)[..2].to_vec();
    cut.extend(coded(8, short));
    let (out, held) = joined(&cut);
    probes.check(
        "save copies: cut copy dropped",
        "a copy cut short is dropped whole when the next begins",
        out == [short.to_vec()] && held == 0,
        format!("{} copies out, {held} bytes held", out.len()),
    );
    let (out, held) = joined(&whole[2..]);
    probes.check(
        "save copies: part out of turn",
        "parts without their first are not held",
        out.is_empty() && held == 0,
        format!("{} out, {held} bytes held", out.len()),
    );
    // (what, part, parts, bytes)
    let malformed = [
        ("a short middle part", 0, 2, 10),
        ("a part past the count", 2, 2, 10),
        ("too many parts", 0, MAX_SAVE_PARTS + 1, 10),
        ("an empty part", 0, 1, 0),
        ("a part too long", 0, 1, SAVE_PART + 1),
    ];
    let accepted: Vec<&str> = malformed
        .iter()
        .filter(|(_, part, parts, len)| {
            let bytes = vec![1; *len];
            let message = Message::SaveCopy(SavePart {
                copy: 1,
                part: *part,
                parts: *parts,
                bytes: &bytes,
            });
            Message::decode(&message.to_bytes()).is_ok()
        })
        .map(|(what, ..)| *what)
        .collect();
    probes.check(
        "save copies: decode rules",
        "malformed parts are refused",
        accepted.is_empty(),
        format!("accepted: {accepted:?}"),
    );
    let mut server = Server::new(
        ServerConfig {
            seats: 2,
            rate: TickRate::default(),
            every: 2,
            link: Config::default(),
            load_wait_us: 1_000_000,
            secret: [1; 32],
            join_key: None,
            credentials: credentials("Ana"),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 100,
        },
        LevelRequest::Stage(Level::arena().id()),
    );
    let over = server.save_copy(&vec![0; SAVE_PART * MAX_SAVE_PARTS + 1], None);
    let empty = server.save_copy(&[], None);
    let alone = server.save_copy(&blob, None);
    probes.check(
        "save copies: caps",
        "over 32 MiB and empty refused; with no player joined, sent to no one",
        matches!(over, Err(CopyRefusal::TooLarge { .. }))
            && empty == Err(CopyRefusal::Empty)
            && alone == Ok(CopySent::default())
            && server.name() == "Ana",
        format!("{over:?}, {empty:?}, {alone:?}"),
    );
    probes
}

// ---------------------------------------------------------------------------
// Seats and actions, by hand.

/// Where a hand-driven peer's host is (its handshake checks replies come
/// from it).
const HOST: Peer = Peer::Local(0);

/// A peer driven by hand: its handshake, then a link of its own; what the
/// host's welcome said.
pub(super) struct Hand {
    at: Peer,
    link: Link,
    seat: Option<Seat>,
    token: Option<u64>,
    /// The clock reports heard.
    reports: usize,
}

impl Hand {
    /// Joins `server` from `at` at `now`, naming `token`; the refusal if
    /// it is refused.
    fn join(
        server: &mut Server,
        now: NetTime,
        at: Peer,
        token: Option<u64>,
    ) -> Result<Hand, Option<Refusal>> {
        let credentials = Credentials {
            reconnect: token,
            ..credentials("hand")
        };
        let nonce = match at {
            Peer::Local(index) => u64::from(index) + 1,
            Peer::Addr(_) | Peer::Steam(_) | Peer::Relay(_) => 1,
        };
        let mut handshake =
            handshake::Client::new(now, HOST, nonce, credentials, None).map_err(|_| None)?;
        let mut early = Vec::new();
        for _ in 0..4 {
            if let Some(bytes) = handshake.poll_transmit(now) {
                server.receive(now, at, &bytes);
            }
            while let Some((to, bytes)) = server.poll_transmit(now) {
                if to != at {
                    continue;
                }
                match wire::classify(&bytes) {
                    Class::Handshake => handshake.receive(now, HOST, &bytes),
                    _ => early.push(bytes),
                }
            }
        }
        let session = match handshake.outcome() {
            Some(Ok(session)) => *session,
            Some(Err(refusal)) => return Err(Some(refusal.clone())),
            None => return Err(None),
        };
        let mut hand = Hand {
            at,
            link: Link::new(session, now),
            seat: None,
            token: None,
            reports: 0,
        };
        for bytes in early {
            hand.take(now, &bytes);
        }
        hand.pump(server, now);
        Ok(hand)
    }

    /// Takes what the host sends it (the rest is dropped) and reads the
    /// welcome.
    fn pump(&mut self, server: &mut Server, now: NetTime) {
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == self.at {
                self.take(now, &bytes);
            }
        }
    }

    /// Takes one of the host's packets and reads what it is told.
    fn take(&mut self, now: NetTime, bytes: &[u8]) {
        if let Ok(received) = self.link.receive(now, bytes) {
            let is_report = |frame: &wire::Frame<'_>| frame.kind == frame::CLOCK;
            self.reports += received.frames().filter(is_report).count();
        }
        for message in self.link.take_messages() {
            if let Ok(Message::Welcome(welcome)) = Message::decode(&message) {
                self.seat = Some(welcome.seat);
                self.token = Some(welcome.token);
            }
        }
    }

    /// Sends `message` reliably, straight into `server`.
    pub(super) fn send(&mut self, server: &mut Server, now: NetTime, message: &Message<'_>) {
        let _ = self.link.send_reliable(&message.to_bytes());
        self.keep(server, now);
    }

    /// Sends a frame of `kind`, straight into `server`, and hears what the
    /// host answers.
    pub(super) fn send_frame(
        &mut self,
        server: &mut Server,
        now: NetTime,
        kind: u8,
        payload: &[u8],
    ) {
        let _ = self.link.queue_unreliable(kind, payload);
        self.keep(server, now);
        self.pump(server, now);
    }

    /// Sends what its link has due at `now` (a keepalive when idle).
    fn keep(&mut self, server: &mut Server, now: NetTime) {
        while let Some(bytes) = self.link.poll_transmit(now) {
            server.receive(now, self.at, &bytes);
        }
    }
}

/// A handshake from `at` naming `token` whose Accept never arrives (nor
/// what follows it): the host opens a connection its joiner never hears
/// of. Whether the host opened it.
fn unanswered(server: &mut Server, now: NetTime, at: Peer, token: Option<u64>) -> bool {
    let credentials = Credentials {
        reconnect: token,
        ..credentials("hand")
    };
    let Ok(mut handshake) = handshake::Client::new(now, HOST, 99, credentials, None) else {
        return false;
    };
    for _ in 0..2 {
        if let Some(bytes) = handshake.poll_transmit(now) {
            server.receive(now, at, &bytes);
        }
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == at
                && matches!(
                    wire::Handshake::decode(&bytes),
                    Ok(wire::Handshake::Challenge { .. })
                )
            {
                handshake.receive(now, HOST, &bytes);
            }
        }
    }
    server
        .stats()
        .connections
        .iter()
        .any(|connection| connection.peer == at)
}

/// Moves datagrams between `server` and the real client at `at` for
/// `steps` steps of 10 ms of virtual time. The client is given `start` when
/// it asks for the host's level, and `next` when it hears of an install.
fn exchange(
    (server, client, at): (&mut Server, &mut Client, Peer),
    now: &mut NetTime,
    (start, next): (&Level, &Level),
    steps: usize,
) {
    for _ in 0..steps {
        *now = now.plus(10_000);
        while let Some((_, bytes)) = client.poll_transmit(*now) {
            server.receive(*now, at, &bytes);
        }
        while let Some((to, bytes)) = server.poll_transmit(*now) {
            if to == at {
                client.receive(*now, HOST, &bytes);
            }
        }
        while let Some(event) = client.poll_event() {
            let level = match event {
                ClientEvent::NeedLevel(_) => start,
                ClientEvent::Installing(_) => next,
                _ => continue,
            };
            client.provide_level(*now, Ok(level.clone()));
        }
    }
}

/// The actions a real client makes before the host hears it loaded the
/// world they name (`Client::act`). The host's own player acts before its
/// client has even joined, and the host takes that action once the client
/// loaded. An action made while an install comes in is dropped. One made
/// after the client committed the install, while it holds back telling the
/// host (`hold_loaded`), does not reach the host then, and the host takes it
/// once the client tells it.
fn held_actions(probes: &mut crate::probes::Probes) {
    let ground = pinned::proving_ground();
    let arena = Level::arena();
    let take = |container| vec![sim::action::Action::TakeAll(container)];
    let at = Peer::Local(1);
    let (mut server, snapshot) = one_seat();
    server.in_process(at);
    let mut now = NetTime(0);
    let client = Client::connect(credentials("own"), HOST, 5, now, ClientConfig::default());
    let seen = client.ok().and_then(|mut client| {
        client.in_process();
        let taken = |server: &mut Server| {
            (server.actions().into_iter())
                .map(|(_, action)| action)
                .collect::<Vec<_>>()
        };
        client.act(sim::action::Action::TakeAll(1));
        let levels = (&arena, &ground);
        exchange((&mut server, &mut client, at), &mut now, levels, 20);
        let early = taken(&mut server);
        server.installing(InstallRequest {
            game: "kjk".into(),
            module: GROUND.into(),
            arrival: String::new(),
            seats: 1,
            players: 1,
        });
        exchange((&mut server, &mut client, at), &mut now, levels, 5);
        client.act(sim::action::Action::TakeAll(2));
        client.hold_loaded(true);
        let mut world = SimWorld::from_snapshot(&snapshot, arena.clone()).ok()?;
        let after = world.install(ground.clone(), None).ok()?;
        let announcement = sim::Announcement::new(&ground, None, &after)?;
        server.installed(now, announcement, &after);
        exchange((&mut server, &mut client, at), &mut now, levels, 5);
        client.act(sim::action::Action::TakeAll(3));
        exchange((&mut server, &mut client, at), &mut now, levels, 5);
        let withheld = taken(&mut server);
        client.hold_loaded(false);
        exchange((&mut server, &mut client, at), &mut now, levels, 5);
        let told = taken(&mut server);
        Some((early, withheld, told))
    });
    probes.check(
        "actions: held until the host hears the player loaded",
        "the host's own player's action from before its client joined is taken once it loaded; one made while an install comes in is dropped; one made while the client holds back that it loaded the install is taken once it tells the host",
        seen.as_ref().is_some_and(|(early, withheld, told)| {
            *early == take(1) && withheld.is_empty() && *told == take(3)
        }),
        format!("{seen:?}"),
    );
}

/// Who can pause the game and end a pause, by the rule of the project
/// (`Server::set_pause_rule`): the player whose program runs the server, and a guest. Then who
/// can move the clock (`Server::refuse_waits`) and who does what only the host can (`Server::without_host`).
fn pause_rules(probes: &mut crate::probes::Probes) {
    use sim::PauseRule;
    use sim::action::{Action, CheatOrder};
    use sim::cheats::Rule;
    let own = Peer::Local(9);
    // What reaches the simulation of a break, a resume and another action of each player.
    let reached = |rule: PauseRule| -> Option<Vec<(u8, Action)>> {
        let (mut server, snapshot) = host_of(2);
        server.in_process(own);
        server.set_pause_rule(rule);
        let host = Hand::join(&mut server, NetTime(0), own, None).ok()?;
        let guest = Hand::join(&mut server, NetTime(0), Peer::Local(1), None).ok()?;
        let loaded = Message::Loaded {
            epoch: 0,
            tick: snapshot.tick,
            check: crate::codec::Stepped::new(&snapshot).check(),
        };
        for mut hand in [host, guest] {
            hand.send(&mut server, NetTime(0), &loaded);
            for action in [Action::Break, Action::Resume, Action::Holster] {
                hand.send(&mut server, NetTime(0), &Message::Action(action));
            }
        }
        let actions = server.actions().into_iter();
        Some(actions.map(|(seat, action)| (seat.0, action)).collect())
    };
    let all = [Action::Break, Action::Resume, Action::Holster];
    let of = |seat: u8, from: usize| all[from..].iter().map(move |action| (seat, action.clone()));
    let rules = [PauseRule::Anyone, PauseRule::Host, PauseRule::Nobody];
    let found = rules.map(reached);
    let wanted: [Vec<(u8, Action)>; 3] = [
        of(0, 0).chain(of(1, 0)).collect(),
        of(0, 0).chain(of(1, 2)).collect(),
        of(0, 1).chain(of(1, 1)).collect(),
    ];
    probes.check(
        "actions: who can pause the game",
        "each player asks for a break, for the end of it and for another action; with the rule for everybody all of it reaches the simulation; with the rule for the host the guest's break and its end do not; with the rule for nobody no break does, but the end of one does",
        found.iter().zip(&wanted).all(|(found, wanted)| found.as_ref() == Some(wanted)),
        format!("{found:?}"),
    );
    // A wait and another action of a player.
    let waits = |is_refused: bool| -> Option<Vec<Action>> {
        let (mut server, snapshot) = host_of(1);
        if is_refused {
            server.refuse_waits();
        }
        let mut hand = Hand::join(&mut server, NetTime(0), Peer::Local(1), None).ok()?;
        let loaded = Message::Loaded {
            epoch: 0,
            tick: snapshot.tick,
            check: crate::codec::Stepped::new(&snapshot).check(),
        };
        hand.send(&mut server, NetTime(0), &loaded);
        for action in [Action::SkipTime { seconds: 60 }, Action::Holster] {
            hand.send(&mut server, NetTime(0), &Message::Action(action));
        }
        let actions = server.actions().into_iter();
        Some(actions.map(|(_, action)| action).collect())
    };
    let found = [false, true].map(waits);
    probes.check(
        "actions: who can move the clock",
        "a player asks for a wait and for another action; both reach the simulation, but on a server that refuses waits only the other one does",
        found
            == [
                Some(vec![Action::SkipTime { seconds: 60 }, Action::Holster]),
                Some(vec![Action::Holster]),
            ],
        format!("{found:?}"),
    );
    // The first player of a server without a host does what only the host can. This is the seat
    // that the simulation takes for the host's.
    let asked = [
        Action::Cheat(CheatOrder::Policy(Rule::All)),
        Action::Cheat(CheatOrder::Credits(1_000)),
        Action::SetModMode {
            mod_index: 0,
            active: true,
        },
        Action::Force,
        Action::Holster,
    ];
    let reached = |is_refused: bool| -> Option<Vec<(u8, Action)>> {
        let (mut server, snapshot) = host_of(1);
        if is_refused {
            server.without_host();
        }
        let mut hand = Hand::join(&mut server, NetTime(0), Peer::Local(1), None).ok()?;
        let loaded = Message::Loaded {
            epoch: 0,
            tick: snapshot.tick,
            check: crate::codec::Stepped::new(&snapshot).check(),
        };
        hand.send(&mut server, NetTime(0), &loaded);
        for action in &asked {
            hand.send(&mut server, NetTime(0), &Message::Action(action.clone()));
        }
        let actions = server.actions().into_iter();
        Some(actions.map(|(seat, action)| (seat.0, action)).collect())
    };
    let found = [false, true].map(reached);
    let all = |actions: &[Action]| actions.iter().map(|own| (0, own.clone())).collect();
    probes.check(
        "actions: a server without a host",
        "the player in the first seat allows cheats, takes credits, turns on a mod, makes the others leave the area and asks for another action; all of it reaches the simulation, but on a server without a host only the other action does",
        found == [Some(all(&asked)), Some(all(&asked[4..]))],
        format!("{found:?}"),
    );
}

/// `try_start` respects `hold_loaded(true)` (withholding `Message::Loaded`
/// until released), and timing out into `rejoin_attempt` clears any withheld
/// `Loaded` bytes so an old epoch's `Loaded` never reaches a new session.
fn rejoin_withheld_loaded(probes: &mut crate::probes::Probes) {
    let arena = Level::arena();
    let ground = pinned::proving_ground();
    let at = Peer::Local(1);
    let (mut server, _) = one_seat();
    let mut now = NetTime(0);
    let config = ClientConfig {
        rejoin_us: REJOIN_US,
        ..ClientConfig::default()
    };
    let client = Client::connect(credentials("own"), HOST, 9, now, config);
    let ok = client.ok().map(|mut client| {
        client.hold_loaded(true);
        let levels = (&arena, &ground);
        exchange((&mut server, &mut client, at), &mut now, levels, 20);
        // With `hold_loaded(true)`, `try_start` must withhold `Loaded` so
        // `act` stays queued until `hold_loaded(false)`.
        client.act(sim::action::Action::TakeAll(11));
        exchange((&mut server, &mut client, at), &mut now, levels, 5);
        let held_while_locked = server.actions().is_empty();
        // Now let the link time out while `withheld` is still set.
        let mut timed_out = false;
        for _ in 0..80 {
            now = now.plus(100_000);
            while client.poll_transmit(now).is_some() {}
            while let Some(ev) = client.poll_event() {
                if matches!(ev, ClientEvent::Rejoining { .. }) {
                    timed_out = true;
                }
            }
            if timed_out {
                break;
            }
        }
        // Drain any reconnect handshake packet, then release `hold_loaded`:
        // no stale `Loaded` packet should be queued.
        while client.poll_transmit(now).is_some() {}
        client.hold_loaded(false);
        let stale_unsent = client.poll_transmit(now);
        (held_while_locked, timed_out, stale_unsent.is_none())
    });
    probes.check(
        "rejoin: try_start holds Loaded and timeout clears withheld Loaded",
        "try_start withholds Loaded while hold_loaded is true, and rejoin_attempt clears withheld Loaded on timeout",
        ok == Some((true, true, true)),
        format!("{ok:?}"),
    );
}

/// An install the host abandons, as it does when the module fails to load,
/// leaves the world as it was. The host's own player then switches the
/// party's leader, and the host takes that action at once. Before, the
/// client went on holding every action as if it had not loaded the world,
/// and the main character could not switch characters or open doors.
fn abandoned_install_actions(probes: &mut crate::probes::Probes) {
    let ground = pinned::proving_ground();
    let arena = Level::arena();
    let at = Peer::Local(1);
    let (mut server, _) = one_seat();
    server.in_process(at);
    let mut now = NetTime(0);
    let client = Client::connect(credentials("own"), HOST, 5, now, ClientConfig::default());
    let taken = client.ok().map(|mut client| {
        client.in_process();
        let levels = (&arena, &ground);
        exchange((&mut server, &mut client, at), &mut now, levels, 20);
        server.installing(InstallRequest {
            game: "kjk".into(),
            module: GROUND.into(),
            arrival: String::new(),
            seats: 1,
            players: 1,
        });
        exchange((&mut server, &mut client, at), &mut now, levels, 5);
        server.abandon_install(now);
        exchange((&mut server, &mut client, at), &mut now, levels, 5);
        client.act(sim::action::Action::SetLeader(1));
        exchange((&mut server, &mut client, at), &mut now, levels, 5);
        (server.actions().into_iter())
            .map(|(_, action)| action)
            .collect::<Vec<_>>()
    });
    probes.check(
        "actions: taken again after an abandoned install",
        "the host's own player's leader switch, made after the host abandoned an install, reaches the host",
        taken.as_ref() == Some(&vec![sim::action::Action::SetLeader(1)]),
        format!("{taken:?}"),
    );
}

/// A host of one seat, its world stepped once.
fn one_seat() -> (Server, Snapshot) {
    host_of(1)
}

/// What a probe's host of `seats` seats is set to.
pub fn config_of(seats: u8) -> ServerConfig {
    ServerConfig {
        seats,
        rate: TickRate::default(),
        every: 2,
        link: Config::default(),
        load_wait_us: 1_000_000,
        secret: [3; 32],
        join_key: None,
        credentials: credentials("host"),
        stances: Vec::new(),
        collision: 1,
        quorum_percent: if seats > 4 { 80 } else { 100 },
    }
}

/// A host of `seats` seats, its world stepped once.
fn host_of(seats: u8) -> (Server, Snapshot) {
    let mut world = SimWorld::new(pinned::Setup::pinned().world, Level::arena())
        .unwrap_or_else(|error| panic!("the determinism world: {error}"));
    let snapshot = world.snapshot();
    let mut server = Server::new(config_of(seats), LevelRequest::Stage(Level::arena().id()));
    server.stepped(NetTime(0), &TickInput::default(), &snapshot);
    (server, snapshot)
}

/// A one-seat host with a player in it, loaded in its epoch.
pub(super) fn loaded_host() -> Option<(Server, Hand, Snapshot)> {
    let (mut server, snapshot) = one_seat();
    let mut hand = Hand::join(&mut server, NetTime(0), Peer::Local(1), None).ok()?;
    let check = crate::codec::Stepped::new(&snapshot).check();
    let loaded = Message::Loaded {
        epoch: 0,
        tick: snapshot.tick,
        check,
    };
    hand.send(&mut server, NetTime(0), &loaded);
    let joined = server.stats().connections.first()?.loaded == Some(0);
    joined.then_some((server, hand, snapshot))
}

/// Why the host ended connections, by peer, from its events.
fn left(server: &mut Server) -> Vec<(Peer, Refusal)> {
    std::iter::from_fn(|| server.poll_event())
        .filter_map(|event| match event {
            ServerEvent::Left { peer, why, .. } => Some((peer, why)),
            _ => None,
        })
        .collect()
}

/// The host's seat rules on a host of one seat, peers driven by hand: a
/// protocol break frees its seat at once; a timeout keeps it for the
/// token (another player is refused, the token from a new address gets
/// it); a token from a new address takes over a connection still open
/// once it has gone quiet, and is refused while it is heard; a rejoin
/// whose accept was lost leaves the next attempt the same token and seat.
/// And players' actions do not cross a module change.
pub fn seat_probes() -> crate::probes::Probes {
    let mut probes = crate::probes::Probes::default();
    let seat = |result: &Result<Hand, Option<Refusal>>| match result {
        Ok(hand) => format!("seat {:?}", hand.seat.map(|seat| seat.0)),
        Err(refusal) => format!("refused: {refusal:?}"),
    };
    let full = |result: &Result<Hand, Option<Refusal>>| {
        matches!(result, Err(Some(Refusal::Full { seats: 1 })))
    };
    let seated = |result: &Result<Hand, Option<Refusal>>| {
        result.as_ref().is_ok_and(|hand| hand.seat == Some(Seat(0)))
    };

    // A protocol break: a reliable slice far past the window.
    let (mut server, _) = one_seat();
    let a = Hand::join(&mut server, NetTime(0), Peer::Local(1), None);
    if let Ok(a) = &a {
        let mut packet = Vec::new();
        wire::Header {
            session: a.link.session(),
            seq: 1,
            ack: None,
        }
        .encode(&mut packet);
        wire::Slice {
            id: 2000,
            part: 0,
            count: 1,
            data: &[],
        }
        .put_frame(&mut packet);
        server.receive(NetTime(1000), a.at, &packet);
    }
    let _ = server.poll_transmit(NetTime(1000));
    let why = left(&mut server);
    let b = Hand::join(&mut server, NetTime(2000), Peer::Local(2), None);
    probes.check(
        "seats: a protocol break frees the seat",
        "a player whose link broke the protocol is ended as such, and its seat is free at once for another",
        seated(&a)
            && matches!(why.as_slice(), [(Peer::Local(1), Refusal::Kicked(_))])
            && seated(&b),
        format!("ended {why:?}; another player: {}", seat(&b)),
    );

    // A timeout: the seat waits for the token.
    let (mut server, _) = one_seat();
    let a = Hand::join(&mut server, NetTime(0), Peer::Local(1), None);
    let token = a.as_ref().ok().and_then(|a| a.token);
    let later = NetTime(link::TIMEOUT_US + 1_000_000);
    while server.poll_transmit(later).is_some() {}
    let why = left(&mut server);
    let b = Hand::join(&mut server, later, Peer::Local(2), None);
    let back = Hand::join(&mut server, later, Peer::Local(3), token);
    probes.check(
        "seats: a timeout keeps the seat for its token",
        "a player who went quiet times out; another player is refused (the seat is kept), and the token from a new address takes it back",
        token.is_some()
            && why == [(Peer::Local(1), Refusal::Timeout)]
            && full(&b)
            && seated(&back),
        format!("ended {why:?}; another player: {}; the token: {}", seat(&b), seat(&back)),
    );

    // The token while the old connection is still open, and quiet.
    let (mut server, _) = one_seat();
    let a = Hand::join(&mut server, NetTime(0), Peer::Local(1), None);
    let token = a.as_ref().ok().and_then(|a| a.token);
    let soon = NetTime(2 * TAKEOVER_QUIET_US);
    let wrong = Hand::join(
        &mut server,
        soon,
        Peer::Local(4),
        token.map(|token| token ^ 1),
    );
    let back = Hand::join(&mut server, soon, Peer::Local(3), token);
    let why = left(&mut server);
    let b = Hand::join(&mut server, soon, Peer::Local(2), None);
    probes.check(
        "seats: a token takes over a quiet connection",
        "before the host timed the old connection out, but 2 s after it last heard it, its token from a new address ends it and takes its seat; a wrong token and another player are refused",
        token.is_some()
            && full(&wrong)
            && seated(&back)
            && matches!(why.as_slice(), [(Peer::Local(1), Refusal::Kicked(_))])
            && full(&b),
        format!(
            "wrong token: {}; the token: {}; ended {why:?}; another player: {}",
            seat(&wrong),
            seat(&back),
            seat(&b)
        ),
    );

    // The token while the old connection is still heard: refused, until
    // the old one has been quiet `TAKEOVER_QUIET_US`.
    let (mut server, _) = one_seat();
    let mut a = Hand::join(&mut server, NetTime(0), Peer::Local(1), None);
    let token = a.as_ref().ok().and_then(|a| a.token);
    let heard = NetTime(1_500_000);
    if let Ok(a) = &mut a {
        a.keep(&mut server, heard);
    }
    let early = Hand::join(&mut server, heard.plus(500_000), Peer::Local(3), token);
    let kept = left(&mut server);
    let late = Hand::join(
        &mut server,
        heard.plus(TAKEOVER_QUIET_US),
        Peer::Local(3),
        token,
    );
    let why = left(&mut server);
    probes.check(
        "seats: a token is refused while its connection is heard",
        "0.5 s after the host last heard the seat's player, its token from another address is refused (in use) and nothing ends; 1 s after, it takes the seat",
        token.is_some()
            && matches!(early, Err(Some(Refusal::InUse)))
            && kept.is_empty()
            && seated(&late)
            && matches!(why.as_slice(), [(Peer::Local(1), Refusal::Kicked(_))]),
        format!(
            "0.5 s: {}, ended {kept:?}; 1 s: {}, ended {why:?}",
            seat(&early),
            seat(&late)
        ),
    );

    // A rejoin whose accept is lost: the host opened the connection, the
    // joiner gave up on it and tries again from yet another address, just
    // before the host times that connection out, or just after.
    for (when, gap, timed) in [
        ("before", handshake::GIVE_UP_US - handshake::RETRY_US, false),
        ("after", handshake::GIVE_UP_US + handshake::RETRY_US, true),
    ] {
        let (mut server, _) = one_seat();
        let a = Hand::join(&mut server, NetTime(0), Peer::Local(1), None);
        let token = a.as_ref().ok().and_then(|a| a.token);
        let later = NetTime(link::TIMEOUT_US + 1_000_000);
        while server.poll_transmit(later).is_some() {}
        let timed_out = left(&mut server);
        let opened = unanswered(&mut server, later, Peer::Local(3), token);
        let again = later.plus(gap);
        let back = Hand::join(&mut server, again, Peer::Local(4), token);
        let why = left(&mut server);
        let other = Hand::join(&mut server, again, Peer::Local(2), None);
        let same_token = back.as_ref().is_ok_and(|back| back.token == token);
        let ended = match why.as_slice() {
            [(Peer::Local(3), Refusal::Timeout)] => timed,
            [(Peer::Local(3), Refusal::Kicked(_))] => !timed,
            _ => false,
        };
        probes.check(
            &format!("seats: a rejoin whose accept was lost ({when} the host's timeout)"),
            "the player timed out; its first rejoin is opened by the host but the accept never arrives; the next attempt, from another address with the same token, gets the seat and the same token back (taking over the quiet connection, or its seat kept after it timed out); another player is still refused",
            token.is_some()
                && timed_out == [(Peer::Local(1), Refusal::Timeout)]
                && opened
                && seated(&back)
                && same_token
                && ended
                && full(&other),
            format!(
                "first attempt opened {opened}; the next: {} (same token {same_token}); ended {why:?}; another player: {}",
                seat(&back),
                seat(&other)
            ),
        );
    }

    // Actions around a module change.
    let ground = pinned::proving_ground();
    let taken = loaded_host().and_then(|(mut server, mut hand, snapshot)| {
        let now = NetTime(1000);
        let act = |server: &mut Server, hand: &mut Hand, container: u32| {
            let action = sim::action::Action::TakeAll(container);
            hand.send(server, now, &Message::Action(action));
            server
                .actions()
                .into_iter()
                .map(|(_, action)| action)
                .collect::<Vec<_>>()
        };
        let running = act(&mut server, &mut hand, 1);
        let action = sim::action::Action::TakeAll(2);
        hand.send(&mut server, now, &Message::Action(action));
        server.installing(InstallRequest {
            game: "kjk".into(),
            module: GROUND.into(),
            arrival: String::new(),
            seats: 1,
            players: 1,
        });
        let queued = server.actions();
        let installing = act(&mut server, &mut hand, 3);
        let mut world = SimWorld::from_snapshot(&snapshot, Level::arena()).ok()?;
        let after = world.install(ground.clone(), None).ok()?;
        let announcement = sim::Announcement::new(&ground, None, &after)?;
        server.installed(now, announcement, &after);
        let unloaded = act(&mut server, &mut hand, 4);
        let loaded = Message::Loaded {
            epoch: 1,
            tick: after.tick,
            check: crate::codec::Stepped::new(&after).check(),
        };
        hand.send(&mut server, now, &loaded);
        let reloaded = act(&mut server, &mut hand, 5);
        Some((running, queued.len(), installing, unloaded, reloaded))
    });
    let take = |container| vec![sim::action::Action::TakeAll(container)];
    probes.check(
        "actions: not across a module change",
        "an action is taken while the world runs; one waiting when an install starts is dropped, as are those sent while it loads and before the player loaded the new module; after, they are taken again",
        taken.as_ref().is_some_and(|(running, queued, installing, unloaded, reloaded)| {
            *running == take(1)
                && *queued == 0
                && installing.is_empty()
                && unloaded.is_empty()
                && *reloaded == take(5)
        }),
        format!("{taken:?}"),
    );
    held_actions(&mut probes);
    pause_rules(&mut probes);
    abandoned_install_actions(&mut probes);
    rejoin_withheld_loaded(&mut probes);

    // A slow player still builds the level it joined in when the host
    // installs the next one.
    let hz = u64::from(TickRate::default().hz());
    let report = run(&mut Determinism::new(6 * hz), &slow_first_level());
    let slow = report.clients.last();
    probes.check(
        "installs: a player still building the level it joined in",
        "a player joins at 4 s and builds each level in 3 s; the host installs the proving ground at 6 s, before that player's first level is built; the player hands its first level over, then the install's, and plays on in the new module",
        report.installs == 1
            && slow.is_some_and(|client| {
                client.ended.is_none()
                    && client.installs + client.stats.installs_differed == 1
                    && client.starts.iter().any(|start| start.lasted_us > 0)
            }),
        slow.map_or("no such player".into(), |client| {
            format!(
                "ended: {}; installs agreed {}, differed {}; starts {}; the host's installs {}",
                client
                    .ended
                    .as_ref()
                    .map_or("no".to_string(), ToString::to_string),
                client.installs,
                client.stats.installs_differed,
                client.starts.len(),
                report.installs
            )
        }),
    );

    // The host's own player, in this process, joins after a guest.
    let (mut server, _) = host_of(2);
    let own = Peer::Local(9);
    server.in_process(own);
    let guest = Hand::join(&mut server, NetTime(0), Peer::Local(1), None);
    let host = Hand::join(&mut server, NetTime(1000), own, None);
    probes.check(
        "seats: the host's own seat waits for it",
        "a guest whose request comes before the host's own player first connects takes the second seat; the host's own player then takes the first",
        guest.as_ref().is_ok_and(|hand| hand.seat == Some(Seat(1)))
            && seated(&host),
        format!("the guest: {}; the host's own player: {}", seat(&guest), seat(&host)),
    );

    // The host's own player's first request goes out after a frame far
    // longer than a network join waits.
    let (mut server, _) = host_of(1);
    server.in_process(own);
    let late = NetTime(6 * handshake::GIVE_UP_US);
    let joined = handshake::Client::new(NetTime(0), HOST, 9, credentials("own"), None)
        .ok()
        .and_then(|mut joining| {
            joining.in_process();
            for _ in 0..4 {
                if let Some(bytes) = joining.poll_transmit(late) {
                    server.receive(late, own, &bytes);
                }
                while let Some((to, bytes)) = server.poll_transmit(late) {
                    if to == own && matches!(wire::classify(&bytes), Class::Handshake) {
                        joining.receive(late, HOST, &bytes);
                    }
                }
            }
            joining.outcome().cloned()
        });
    probes.check(
        "seats: the host's own player never gives up joining",
        "the host's own player, in this process, first asks to join 30 s after its attempt began, and the host accepts it",
        matches!(joined, Some(Ok(_))),
        format!("{joined:?}"),
    );

    // Hold when the client already confirmed newest: emits a tiny stub, never a keyframe.
    let hold_stub = loaded_host().and_then(|(mut server, mut hand, snapshot)| {
        let now = NetTime(10_000);
        while server.poll_transmit(now).is_some() {}
        let before_kf = server.stats().connections.first()?.stats.keyframes;
        let before_bytes = server.stats().connections.first()?.link.bytes_sent;
        server.hold();
        let mut saw_hold = false;
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == hand.at {
                let _ = hand.link.receive(now, &bytes);
            }
        }
        for msg in hand.link.take_messages() {
            if let Ok(Message::Hold { payload }) = Message::decode(&msg) {
                saw_hold = !payload.is_empty();
            }
        }
        let after_kf = server.stats().connections.first()?.stats.keyframes;
        let after_bytes = server.stats().connections.first()?.link.bytes_sent;
        let sent = after_bytes.saturating_sub(before_bytes);
        Some((saw_hold, sent, after_kf - before_kf, snapshot.tick))
    });
    probes.check(
        "hold: confirmed client receives stub without keyframe",
        "issuing Hold when a client already confirmed newest sends < 128 B and 0 keyframes",
        hold_stub
            .as_ref()
            .is_some_and(|&(saw_hold, sent, kf, _)| saw_hold && sent < 128 && kf == 0),
        format!("{hold_stub:?}"),
    );
    probes
}

/// Regression probes for PR #830 review findings #1–#6: paced fragments
/// completing across ticks, >4-seat large-entity convergence, stale encode job
/// rejection, batched step-time slack reporting, staggered/adapted `sends_on`,
/// and idle detection at non-zero view angles.
pub fn transport_fix_probes() -> crate::probes::Probes {
    let mut probes = crate::probes::Probes::default();
    probe_paced_fragments(&mut probes);
    probe_large_entity_convergence(&mut probes);
    probe_stale_encode_jobs(&mut probes);
    probe_stepped_at_slack(&mut probes);
    probe_sends_on_stagger_and_adapt(&mut probes);
    probe_idle_nonzero_angles(&mut probes);
    probe_short_presses(&mut probes);
    probe_late_presses(&mut probes);
    probe_presses_while_the_clock_stands(&mut probes);
    probe_look_of_a_save(&mut probes);
    probe_rebuild_beside_install_resumes(&mut probes);
    probe_hold_before_keyframe_resumes(&mut probes);
    probe_in_process_unpaced_on_hosted_server(&mut probes);
    transport::run(&mut probes);
    probes
}

fn probe_paced_fragments(probes: &mut crate::probes::Probes) {
    let arena = Level::arena();
    let mut cfg = pinned::Setup::pinned().world;
    cfg.seats = 2;
    cfg.wanderers = 950;
    let Ok(mut world) = SimWorld::new(cfg, arena.clone()) else {
        probes.check("paced fragments", "world builds", false, "err".into());
        return;
    };
    let snap1 = world.snapshot();
    let mut server = Server::new(
        ServerConfig {
            seats: 2,
            rate: TickRate::default(),
            every: 2,
            link: Config::default(),
            load_wait_us: 1_000_000,
            secret: [3; 32],
            join_key: None,
            credentials: credentials("host"),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 100,
        },
        LevelRequest::Stage(arena.id()),
    );
    server.stepped(NetTime(0), &TickInput::default(), &snap1);
    let at = Peer::Local(1);
    let mut now = NetTime(0);
    let Ok(mut client) =
        Client::connect(credentials("guest"), HOST, 11, now, ClientConfig::default())
    else {
        probes.check(
            "paced fragments",
            "client connects",
            false,
            "connect err".into(),
        );
        return;
    };
    let levels = (&arena, &arena);
    exchange((&mut server, &mut client, at), &mut now, levels, 30);
    // Build a 10–14 fragment delta by mutating all 200 real wanderers.
    let mut rng = SimRng::new(42, 0);
    let mut snap2 = snap1.clone();
    snap2.tick = 2;
    snap2.time_ms = 16;
    for ent in &mut snap2.entities {
        if !matches!(ent.kind, sim::Kind::Wanderer) {
            continue;
        }
        ent.position = [
            (rng.below(10_000) as f32) * 0.01,
            (rng.below(10_000) as f32) * 0.01,
            (rng.below(1_000) as f32) * 0.01,
        ];
        if let Some(p) = ent.player.as_mut() {
            p.origin = ent.position;
            p.velocity = [
                (rng.below(500) as f32) * 0.1,
                (rng.below(500) as f32) * 0.1,
                0.0,
            ];
            p.view = [rng.below(65_535) as f32, rng.below(65_535) as f32, 0.0];
        }
        if let Some(f) = ent.fighter.as_mut() {
            f.hp = 10 + rng.below(200) as i32;
            f.fp = 10 + rng.below(200) as i32;
        }
    }

    let input = TickInput::default();
    let mut snap_t1 = snap1.clone();
    snap_t1.tick = 1;
    snap_t1.time_ms = 8;
    server.stepped_shared(now, &input, Arc::new(snap_t1));
    now = now.plus(8_000);
    server.stepped_shared(now, &input, Arc::new(snap2.clone()));
    // Advance 16 ms (8 ticks of 2 ms), shorter than 10+ fragments * 2 ms, then drain up to step 45.
    for step_idx in 1..=45 {
        now = now.plus(2_000);
        if step_idx == 8 {
            let mut snap3 = snap2.clone();
            snap3.tick = 3;
            snap3.time_ms = 24;
            server.stepped_shared(now, &input, Arc::new(snap3));
            let mut snap4 = snap2.clone();
            snap4.tick = 4;
            snap4.time_ms = 32;
            server.stepped_shared(now, &input, Arc::new(snap4));
        }
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == at {
                client.receive(now, HOST, &bytes);
            }
        }
        while let Some(event) = client.poll_event() {
            if let ClientEvent::NeedLevel(_) = event {
                client.provide_level(now, Ok(arena.clone()));
            }
        }
        if step_idx % 4 == 0 {
            let _ = client.frame(now, Command::default());
        }
        while let Some((_, bytes)) = client.poll_transmit(now) {
            server.receive(now, at, &bytes);
        }
    }
    let stats = server.stats();
    let conn = stats.connections.first();
    let confirmed_tick = client.authority().map_or(0, |s| s.tick);
    let cstats = client.stats();
    let pass = conn.is_some_and(|c| {
        c.stats.reliable_deltas == 0 && c.stats.fragments >= 8 && c.stats.snapshots >= 2
    }) && confirmed_tick >= 4;
    probes.check(
        "paced fragments: 10+ fragment delta finishes without next snapshot discarding it",
        "reliable_deltas == 0, fragments >= 8, snapshots >= 2, client reaches tick >= 4",
        pass,
        format!(
            "confirmed_tick={confirmed_tick}, conn={:?}, cstats={:?}",
            conn.map(|c| (
                c.stats.snapshots,
                c.stats.fragments,
                c.stats.reliable_deltas
            )),
            (
                cstats.rebuilt,
                cstats.keyframes,
                cstats.no_baseline,
                cstats.stale,
                cstats.malformed,
                cstats.check_failures,
            )
        ),
    );
}

fn probe_large_entity_convergence(probes: &mut crate::probes::Probes) {
    let arena = Level::arena();
    let mut cfg = pinned::Setup::pinned().world;
    cfg.seats = 5;
    cfg.wanderers = 0;
    cfg.guests = sim::Guests::Avatars;
    let Ok(mut world) = SimWorld::new(cfg, arena.clone()) else {
        probes.check("large entity >4 seats", "world builds", false, "err".into());
        return;
    };
    let mut snap0 = world.snapshot();
    // Place seat 1 near seat 0 (2 m) and seat 4 far away (50 m).
    let near_id = snap0.own(Seat(1)).map(|e| e.id);
    let far_id = snap0.own(Seat(4)).map(|e| e.id);
    if let Some(e) = snap0.entities.iter_mut().find(|e| Some(e.id) == near_id) {
        e.position = [2.0, 0.0, 0.0];
        if let Some(p) = e.player.as_mut() {
            p.origin = [2.0, 0.0, 0.0];
        }
    }
    if let Some(e) = snap0.entities.iter_mut().find(|e| Some(e.id) == far_id) {
        e.position = [50.0, 0.0, 0.0];
        if let Some(p) = e.player.as_mut() {
            p.origin = [50.0, 0.0, 0.0];
        }
    }

    let mut server = Server::new(
        ServerConfig {
            seats: 5,
            rate: TickRate::default(),
            every: 2,
            link: Config::default(),
            load_wait_us: 1_000_000,
            secret: [4; 32],
            join_key: None,
            credentials: credentials("host"),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 80,
        },
        LevelRequest::Stage(arena.id()),
    );
    let mut now = NetTime(0);
    server.stepped_shared(now, &TickInput::default(), Arc::new(snap0.clone()));
    let at = Peer::Local(1);
    let Ok(mut client) =
        Client::connect(credentials("guest"), HOST, 12, now, ClientConfig::default())
    else {
        probes.check("large entity >4 seats", "connects", false, "err".into());
        return;
    };
    let levels = (&arena, &arena);
    exchange((&mut server, &mut client, at), &mut now, levels, 30);

    // Mutate `far_id`'s cold sheet once on tick 2 (~500 B), while `near_id`
    // mutates its cold sheet on every snapshot (~500 B), exhausting the 900 B
    // budget before `far_id` can fit without skip-promotion.
    let mut current = snap0;
    for tick in 1..=40u64 {
        current.tick = tick;
        current.time_ms = tick * 8;
        if tick.is_multiple_of(2)
            && let Some(e) = current.entities.iter_mut().find(|e| Some(e.id) == near_id)
            && let Some(sheet) = e.sheet.as_mut()
        {
            sheet.level = ((tick / 2) as u8).saturating_add(1);
            sheet.max_hp = 100 + (tick / 2) as u16;
        }
        if tick == 2
            && let Some(e) = current.entities.iter_mut().find(|e| Some(e.id) == far_id)
            && let Some(sheet) = e.sheet.as_mut()
        {
            sheet.level = 19;
            sheet.max_hp = 999;
        }
        now = now.plus(8_000);
        server.stepped_shared(now, &TickInput::default(), Arc::new(current.clone()));
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == at {
                client.receive(now, HOST, &bytes);
            }
        }
        if tick.is_multiple_of(2) {
            let _ = client.frame(now, Command::default());
        }
        while let Some((_, bytes)) = client.poll_transmit(now) {
            server.receive(now, at, &bytes);
        }
    }
    let far_hp = client
        .authority()
        .and_then(|s| far_id.and_then(|id| s.get(id)))
        .and_then(|e| e.sheet.as_ref())
        .map(|s| s.max_hp);
    let keyframes = server
        .stats()
        .connections
        .first()
        .map_or(99, |c| c.stats.keyframes);
    probes.check(
        "large entity >4 seats: overdue entity converges without starving",
        "far entity sheet updates within <= 20 snapshots with no extra keyframe",
        far_hp == Some(999) && keyframes <= 1,
        format!("far_hp={far_hp:?}, keyframes={keyframes}"),
    );
}

fn probe_stale_encode_jobs(probes: &mut crate::probes::Probes) {
    // Subcase A: peer reconnects from same Peer while an EncodeJob is in flight.
    let (mut server, snap) = host_of(2);
    let mut now = NetTime(0);
    let peer = Peer::Local(1);
    let mut hand = match Hand::join(&mut server, now, peer, None) {
        Ok(h) => h,
        Err(e) => {
            probes.check("stale encode: reconnect", "joins", false, format!("{e:?}"));
            return;
        }
    };
    let check = crate::codec::Stepped::new(&snap).check();
    hand.send(
        &mut server,
        now,
        &Message::Loaded {
            epoch: 0,
            tick: snap.tick,
            check,
        },
    );
    while server.poll_transmit(now).is_some() {}
    let mut snap2 = snap.clone();
    snap2.tick = 2;
    snap2.time_ms = 16;
    now = now.plus(16_000);
    server.stepped_shared(now, &TickInput::default(), Arc::new(snap2));
    let job_old = server.poll_encode_job(now);

    // Reconnect from the exact same `peer` without calling `poll_transmit` yet.
    now = now.plus(10_000);
    let mut hs = handshake::Client::new(now, HOST, 77, credentials("new"), None).expect("hs");
    for _ in 0..4 {
        if let Some(bytes) = hs.poll_transmit(now) {
            server.receive(now, peer, &bytes);
        }
        while let Some((to, bytes)) = server.poll_transmit_prepared(now, None) {
            if to == peer && matches!(wire::classify(&bytes), Class::Handshake) {
                hs.receive(now, HOST, &bytes);
            }
        }
    }
    if let Some(done) = job_old.map(EncodeJob::run) {
        server.finish_encode(now, done);
    }
    let reconnect_clean = server
        .stats()
        .connections
        .iter()
        .find(|c| c.peer == peer)
        .is_some_and(|c| c.stats.keyframes == 0 && c.stats.snapshots == 0);

    // Subcase B: Hold/Resume starts a second job while an older job is still in flight.
    let (mut server, snap) = host_of(2);
    let mut now = NetTime(0);
    let peer2 = Peer::Local(2);
    let mut hand2 = Hand::join(&mut server, now, peer2, None).expect("hand2");
    hand2.send(
        &mut server,
        now,
        &Message::Loaded {
            epoch: 0,
            tick: snap.tick,
            check,
        },
    );
    while server.poll_transmit(now).is_some() {}
    let mut s2 = snap.clone();
    s2.tick = 2;
    s2.time_ms = 16;
    now = now.plus(16_000);
    server.stepped_shared(now, &TickInput::default(), Arc::new(s2));
    let job_before_hold = server.poll_encode_job(now);
    let snaps_before = server
        .stats()
        .connections
        .first()
        .map_or(0, |c| c.stats.snapshots);
    server.hold();
    now = now.plus(10_000);
    server.release(now);
    while server.poll_transmit_prepared(now, None).is_some() {}
    let mut s4 = snap.clone();
    s4.tick = 4;
    s4.time_ms = 32;
    now = now.plus(16_000);
    server.stepped_shared(now, &TickInput::default(), Arc::new(s4));
    let job_after_resume = server.poll_encode_job(now);
    if let Some(done) = job_before_hold.map(EncodeJob::run) {
        server.finish_encode(now, done);
    }
    // `job_before_hold` must neither emit a snapshot nor clear `job_after_resume`'s encoding lock.
    let still_locked = server.poll_encode_job(now).is_none()
        && server
            .stats()
            .connections
            .first()
            .map_or(99, |c| c.stats.snapshots)
            == snaps_before;
    if let Some(done) = job_after_resume.map(EncodeJob::run) {
        server.finish_encode(now, done);
    }
    let after_new_snaps = server
        .stats()
        .connections
        .first()
        .map_or(0, |c| c.stats.snapshots);
    let hold_clean = still_locked && after_new_snaps == snaps_before + 1;
    probes.check(
        "stale encode: ignored across reconnect and overlapping Hold/Resume",
        "reconnect ignores old job; Hold/Resume keeps new encoding lock until new job finishes",
        reconnect_clean && hold_clean,
        format!("reconnect_clean={reconnect_clean}, hold_clean={hold_clean}, still_locked={still_locked}, snaps={snaps_before}->{after_new_snaps}"),
    );
}

fn probe_stepped_at_slack(probes: &mut crate::probes::Probes) {
    let Some((mut server, mut hand, snap)) = loaded_host() else {
        probes.check("batched slack", "loaded host", false, "init err".into());
        return;
    };
    while server.poll_transmit(NetTime(0)).is_some() {}
    let arrived = NetTime(10_000);
    let mut cmd_frame = Commands::new(0, Some(0));
    cmd_frame.push(2, Command::default(), 0);
    let mut payload = Vec::new();
    cmd_frame.encode(&mut payload);
    let _ = hand.link.queue_unreliable(frame::COMMANDS, &payload);
    hand.keep(&mut server, arrived);

    let stepped_at = NetTime(13_000);
    let input = server.commands_for(2);
    let mut snap2 = snap.clone();
    snap2.tick = 2;
    snap2.time_ms = 16;
    // Land the batched tick 16 ms later than `stepped_at`, as a 60 FPS frame does.
    let landed_at = NetTime(29_000);
    server.stepped_shared(stepped_at, &input, Arc::new(snap2));
    let mut reported: Option<ClockReport> = None;
    while let Some((to, bytes)) = server.poll_transmit(landed_at) {
        if to == hand.at
            && let Ok(received) = hand.link.receive(landed_at, &bytes)
        {
            for f in received.frames() {
                if f.kind == frame::CLOCK
                    && let Ok(report) = ClockReport::decode(f.payload)
                {
                    reported = Some(report);
                }
            }
        }
    }
    let slack_sum = server
        .stats()
        .connections
        .first()
        .map(|c| c.stats.slack_sum_us);
    let pass = reported
        .as_ref()
        .is_some_and(|r| r.least == Some((2, 3_000)))
        && slack_sum == Some(3_000);
    probes.check(
        "batched slack: uses step time rather than frame landing time",
        "ClockReport least == (2, 3000) us even when landed 16 ms later",
        pass,
        format!("reported={reported:?}, slack_sum={slack_sum:?}"),
    );
}

fn probe_sends_on_stagger_and_adapt(probes: &mut crate::probes::Probes) {
    let arena = Level::arena();
    let mut server = Server::new(
        ServerConfig {
            seats: 6,
            rate: TickRate::default(),
            every: 4,
            link: Config::default(),
            load_wait_us: 1_000_000,
            secret: [5; 32],
            join_key: None,
            credentials: credentials("host"),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 80,
        },
        LevelRequest::Stage(arena.id()),
    );
    let snap = SimWorld::new(pinned::Setup::pinned().world, arena)
        .expect("arena")
        .snapshot();
    server.stepped_shared(NetTime(0), &TickInput::default(), Arc::new(snap.clone()));
    let check = crate::codec::Stepped::new(&snap).check();
    for peer_id in [1u32, 2u32] {
        let mut h = Hand::join(&mut server, NetTime(0), Peer::Local(peer_id), None).expect("join");
        h.send(
            &mut server,
            NetTime(0),
            &Message::Loaded {
                epoch: 0,
                tick: 0,
                check,
            },
        );
    }
    let stagger_ok = server.sends_on(4) && server.sends_on(7) && !server.sends_on(5);

    // Adapted interval: trigger >10% loss across a 2 s window so `every` steps 2 -> 3.
    let Some((mut srv, mut hand, base_snap)) = loaded_host() else {
        probes.check(
            "sends_on stagger and adapt",
            "loaded host",
            false,
            "err".into(),
        );
        return;
    };
    let mut now = NetTime(0);
    while srv.poll_transmit(now).is_some() {}
    let mut seq = 0u64;
    for tick in 1..=350u64 {
        now = now.plus(8_000);
        let mut s = base_snap.clone();
        s.tick = tick;
        s.time_ms = tick * 8;
        srv.stepped_shared(now, &TickInput::default(), Arc::new(s));
        while let Some((to, bytes)) = srv.poll_transmit(now) {
            if to == hand.at {
                seq += 1;
                // Drop half the server's packets so loss > 10% triggers `adapt`.
                if seq.is_multiple_of(2) {
                    let _ = hand.link.receive(now, &bytes);
                }
            }
        }
        hand.keep(&mut srv, now);
    }
    let adapted_every = srv.stats().connections.first().map_or(0, |c| c.every);
    let idle_sends_ok = srv.sends_on(8);
    // Wake out of idle on tick 351 so `sends_on` tests the adapted active interval.
    now = now.plus(8_000);
    let mut wake_snap = base_snap;
    wake_snap.tick = 351;
    wake_snap.time_ms = 351 * 8;
    let mut wake_input = TickInput::default();
    wake_input.insert(
        Seat(0),
        Command {
            angles: [10, 0, 0],
            ..Command::default()
        },
    );
    srv.stepped_shared(now, &wake_input, Arc::new(wake_snap));
    let active_tick = u64::from(adapted_every) * ((352 / u64::from(adapted_every)) + 1);
    let adapt_ok = adapted_every >= 3 && idle_sends_ok && srv.sends_on(active_tick);
    probes.check(
        "sends_on: honours seat stagger and adapted snapshot intervals",
        "6-seat stagger sends_on(7) == true and adapted every >= 3 matches sends_on(every)",
        stagger_ok && adapt_ok,
        format!("stagger_ok={stagger_ok}, adapted_every={adapted_every}, adapt_ok={adapt_ok}"),
    );
}

fn probe_idle_nonzero_angles(probes: &mut crate::probes::Probes) {
    let arena = Level::arena();
    let (mut server, snap0) = host_of(2);
    let at = Peer::Local(1);
    let mut now = NetTime(0);
    let Ok(mut client) =
        Client::connect(credentials("guest"), HOST, 13, now, ClientConfig::default())
    else {
        probes.check("idle nonzero angles", "connects", false, "err".into());
        return;
    };
    let levels = (&arena, &arena);
    exchange((&mut server, &mut client, at), &mut now, levels, 30);

    let idle_cmd = Command {
        angles: [1234, -5678, 0],
        ..Command::default()
    };
    let mut snap = snap0;
    let mut snaps_during_idle = 0u64;
    let mut cmds_during_idle = 0u64;
    for tick in 1..=96u64 {
        now = now.plus(8_000);
        snap.tick = tick;
        snap.time_ms = tick * 8;
        let _ = client.frame(now, idle_cmd);
        while let Some((_, bytes)) = client.poll_transmit(now) {
            if tick >= 72 {
                cmds_during_idle += 1;
            }
            server.receive(now, at, &bytes);
        }
        let mut input = TickInput::default();
        input.insert(Seat(0), idle_cmd);
        input.insert(Seat(1), idle_cmd);
        server.stepped_shared(now, &input, Arc::new(snap.clone()));
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == at {
                client.receive(now, HOST, &bytes);
            }
        }
        if tick == 72 {
            snaps_during_idle = server
                .stats()
                .connections
                .first()
                .map_or(0, |c| c.stats.snapshots);
        }
    }
    let snaps_after_idle = server
        .stats()
        .connections
        .first()
        .map_or(0, |c| c.stats.snapshots);
    let idle_delta_snaps = snaps_after_idle - snaps_during_idle;

    // Turning the camera must immediately wake out of idle.
    now = now.plus(8_000);
    snap.tick = 97;
    snap.time_ms = 97 * 8;
    let turn_cmd = Command {
        angles: [1235, -5678, 0],
        ..Command::default()
    };
    let mut input = TickInput::default();
    input.insert(Seat(0), turn_cmd);
    input.insert(Seat(1), turn_cmd);
    server.stepped_shared(now, &input, Arc::new(snap));
    while server.poll_transmit(now).is_some() {}
    let snaps_after_turn = server
        .stats()
        .connections
        .first()
        .map_or(0, |c| c.stats.snapshots);

    let pass =
        idle_delta_snaps <= 4 && cmds_during_idle < 20 && snaps_after_turn == snaps_after_idle + 1;
    probes.check(
        "idle detection: throttles stationary non-zero view angles and wakes on look",
        "<= 4 server snapshots and < 20 client command packets across 24 idle ticks; wakes on tick 97",
        pass,
        format!(
            "idle_delta_snaps={idle_delta_snaps}, cmds_during_idle={cmds_during_idle}, wake={}->{}",
            snaps_after_idle, snaps_after_turn
        ),
    );
}

/// A key that is down for only one frame reaches the host, also when this frame
/// makes no command because no tick began in it. The frames here take a quarter
/// of a tick, so most of them make none.
fn probe_short_presses(probes: &mut crate::probes::Probes) {
    const PRESSES: u64 = 40;
    /// Frames from one press to the next. The presses come at each part of a tick.
    const APART: u64 = 41;
    let arena = Level::arena();
    let (mut server, mut snap) = one_seat();
    let at = Peer::Local(1);
    let mut now = NetTime(0);
    let config = ClientConfig::default();
    let Ok(mut client) = Client::connect(credentials("own"), HOST, 13, now, config) else {
        probes.check("short presses", "connects", false, "err".into());
        return;
    };
    let levels = (&arena, &arena);
    exchange((&mut server, &mut client, at), &mut now, levels, 30);
    let pressed = Command {
        buttons: sim::buttons::USE,
        holds: sim::holds::KICK,
        extra: 1 << 40,
        ..Command::default()
    };
    let is_down = |command: Command| {
        [
            command.buttons == pressed.buttons,
            command.holds == pressed.holds,
            command.extra == pressed.extra,
        ]
    };
    let (mut had, mut arrived, mut empty) = ([false; 3], [0; 3], 0);
    let first = 400;
    for frame in 0..first + PRESSES * APART {
        now = now.plus(2_000);
        let is_pressed = frame >= first && (frame - first) % APART == 0;
        let input = if is_pressed {
            pressed
        } else {
            Command::default()
        };
        let made = client.frame(now, input).map_or(0, |frame| frame.stepped);
        empty += u64::from(is_pressed && made == 0);
        while let Some((_, bytes)) = client.poll_transmit(now) {
            server.receive(now, at, &bytes);
        }
        if frame % 4 == 0 {
            (snap.tick, snap.time_ms) = (snap.tick + 1, snap.time_ms + 8);
            let input = server.commands_for(snap.tick);
            let command = (input.get(Seat(0)).copied()).unwrap_or_else(Command::default);
            let is = is_down(command);
            for (nth, count) in arrived.iter_mut().enumerate() {
                *count += u64::from(is[nth] && !had[nth]);
            }
            had = is;
            server.stepped_shared(now, &input, Arc::new(snap.clone()));
        }
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == at {
                client.receive(now, HOST, &bytes);
            }
        }
    }
    probes.check(
        "commands: a key that is down for one short frame",
        "every press reaches the host once, also when no tick began in its frame",
        empty > PRESSES / 2 && arrived == [PRESSES; 3],
        format!("{PRESSES} presses, {empty} of them in a frame without a tick; the host saw {arrived:?} (buttons, holds, extra)"),
    );
}

/// A key that goes down while the clock of the player's game stands still. The host makes no step
/// for a while, and the clock waits for it. This happens on a slow PC. When the host is on another
/// PC and says nothing meanwhile, the connection is held up, and the press is too old.
fn probe_presses_while_the_clock_stands(probes: &mut crate::probes::Probes) {
    const PRESSES: u64 = 6;
    /// Frames of 100 ms from one press to the next. The host makes no step in the first ones.
    const APART: u64 = 60;
    const STANDS: u64 = 14;
    /// The frame of the press. The clock stands from the fifth one on.
    const PRESSED: u64 = 7;
    let arena = Level::arena();
    let at = Peer::Local(1);
    let cases = [
        (
            "commands: a key while the clock of a slow PC stands still",
            true,
            PRESSES,
        ),
        (
            "commands: a key while the host says nothing for 1.4 s",
            false,
            0,
        ),
    ];
    for (name, is_own_host, counts) in cases {
        let expect =
            "a press counts once on the PC of the host, and never when the connection was held up";
        let (mut server, mut snap) = one_seat();
        let mut now = NetTime(0);
        let config = ClientConfig::default();
        let Ok(mut client) = Client::connect(credentials("own"), HOST, 13, now, config) else {
            probes.check(name, expect, false, "no client".into());
            continue;
        };
        if is_own_host {
            server.in_process(at);
            client.in_process();
        }
        let levels = (&arena, &arena);
        exchange((&mut server, &mut client, at), &mut now, levels, 30);
        let pressed = Command {
            extra: 1 << 40,
            ..Command::default()
        };
        let (mut had, mut arrived, mut empty) = (false, 0, 0);
        for frame in 0..(PRESSES + 1) * APART {
            // The clock settles before the first press.
            let of_press = (frame >= APART).then_some(frame % APART);
            let is_pressed = of_press == Some(PRESSED);
            let stands = of_press.is_some_and(|frame| frame < STANDS);
            let input = if is_pressed {
                pressed
            } else {
                Command::default()
            };
            let made = client.frame(now, input).map_or(0, |frame| frame.stepped);
            empty += u64::from(is_pressed && made == 0);
            for part in 0..25 {
                now = now.plus(4_000);
                if stands {
                    continue;
                }
                while let Some((_, bytes)) = client.poll_transmit(now) {
                    server.receive(now, at, &bytes);
                }
                if part % 2 == 0 {
                    (snap.tick, snap.time_ms) = (snap.tick + 1, snap.time_ms + 8);
                    let input = server.commands_for(snap.tick);
                    let is_down = input.get(Seat(0)).is_some_and(|command| command.extra != 0);
                    arrived += u64::from(is_down && !had);
                    had = is_down;
                    server.stepped_shared(now, &input, Arc::new(snap.clone()));
                }
                while let Some((to, bytes)) = server.poll_transmit(now) {
                    if to == at {
                        client.receive(now, HOST, &bytes);
                    }
                }
            }
        }
        probes.check(
            name,
            expect,
            empty == PRESSES && arrived == counts,
            format!("{PRESSES} presses, {empty} of them in a frame without a tick; the host saw {arrived}"),
        );
    }
}

/// Commands that come after the step of their tick began.
struct LateKeys {
    name: &'static str,
    expect: &'static str,
    /// Ticks in a frame of the player's game. Each frame sends its commands.
    ticks: u64,
    /// The key goes down in the first frame of a press and stays down for so
    /// many of them.
    down: u64,
    /// How many ticks the client's clock is behind the host in a frame of a
    /// press.
    behind: fn(u64) -> i64,
    /// The packet of every second frame, which is the one in which the key goes
    /// down, comes after the packet of the next frame.
    swaps: bool,
    /// How many ticks a packet of the player is on its way.
    on_way: u64,
    /// How often the host may press each button for one press of the key.
    counts: u64,
}

const LATE_KEYS: [LateKeys; 10] = [
    LateKeys {
        name: "commands: a key in a command that comes while its tick is stepped",
        expect: "every press counts once",
        ticks: 1,
        down: 1,
        behind: |_| 0,
        swaps: false,
        on_way: 0,
        counts: 1,
    },
    LateKeys {
        name: "commands: a key in late commands",
        expect: "a press counts once, also when the key stays down over several late packets",
        ticks: 3,
        down: 5,
        behind: |_| 6,
        swaps: false,
        on_way: 0,
        counts: 1,
    },
    LateKeys {
        name: "commands: a key that is still down when the commands come in time again",
        expect: "a press counts once",
        ticks: 3,
        down: 8,
        behind: |frame| if (4..25).contains(&frame) { -8 } else { 6 },
        swaps: false,
        on_way: 0,
        counts: 1,
    },
    LateKeys {
        name: "commands: a key in commands that are on their way for 320 ms",
        expect: "no press counts",
        ticks: 3,
        down: 1,
        behind: |_| 0,
        swaps: false,
        on_way: 40,
        counts: 0,
    },
    LateKeys {
        name: "commands: a key of a player whose clock is 320 ms behind",
        expect: "a press counts once, because it was made just now",
        ticks: 3,
        down: 1,
        behind: |_| 40,
        swaps: false,
        on_way: 0,
        counts: 1,
    },
    // As it was on a busy PC: 7 frames in a second, and a clock 1.3 s behind.
    LateKeys {
        name: "commands: a tap of a key on a slow PC",
        expect: "a press counts once",
        ticks: 18,
        down: 1,
        behind: |_| 160,
        swaps: false,
        on_way: 0,
        counts: 1,
    },
    LateKeys {
        name: "commands: a long press of a key on a slow PC",
        expect: "a press counts once",
        ticks: 18,
        down: 4,
        behind: |_| 160,
        swaps: false,
        on_way: 0,
        counts: 1,
    },
    LateKeys {
        name: "commands: a short press in late packets that change their order",
        expect: "a press counts once, also when the packet after it comes first",
        ticks: 3,
        down: 1,
        behind: |_| 6,
        swaps: true,
        on_way: 0,
        counts: 1,
    },
    LateKeys {
        name: "commands: a long press in late packets that change their order",
        expect: "a press counts once",
        ticks: 3,
        down: 6,
        behind: |_| 6,
        swaps: true,
        on_way: 0,
        counts: 1,
    },
    LateKeys {
        name: "commands: a press in a late packet after one that came in time",
        expect: "a press counts once",
        ticks: 3,
        down: 1,
        behind: |_| -3,
        swaps: true,
        on_way: 0,
        counts: 1,
    },
];

/// Where a seat looks from the first tick after an install, before a command
/// of its player is there. A save has its own look. On the way to another area
/// the player keeps the one from before.
fn probe_look_of_a_save(probes: &mut crate::probes::Probes) {
    const BEFORE: [i16; 3] = [2_000, 16_000, 0];
    const SAVED: [i16; 3] = [-3_000, -9_000, 0];
    let ground = pinned::proving_ground();
    let looks = |reload: bool| -> Option<[i16; 3]> {
        let (mut server, mut hand, snapshot) = loaded_host()?;
        let mut commands = Commands::new(0, Some(0));
        let looking = Command {
            angles: BEFORE,
            ..Command::default()
        };
        commands.push(2, looking, 0);
        let mut payload = Vec::new();
        commands.encode(&mut payload);
        hand.send_frame(&mut server, NetTime(8_000), frame::COMMANDS, &payload);
        let input = server.commands_for(2);
        let now = NetTime(16_000);
        let mut world = SimWorld::from_snapshot(&snapshot, Level::arena()).ok()?;
        let mut stepped = snapshot;
        (stepped.tick, stepped.time_ms) = (2, 16);
        server.stepped(now, &input, &stepped);
        server.installing(InstallRequest {
            game: "kjk".into(),
            module: GROUND.into(),
            arrival: String::new(),
            seats: 1,
            players: 1,
        });
        let mut after = world.install(ground.clone(), None).ok()?;
        after.tick = 2;
        let own = |entity: &&mut sim::EntityState| entity.kind == sim::Kind::Avatar(Seat(0));
        let player = after.entities.iter_mut().find(own)?.player.as_mut()?;
        player.command_angles = SAVED;
        let announcement = sim::Announcement::new(&ground, None, &after)?;
        if reload {
            server.reloaded(now, announcement, &after);
        } else {
            server.installed(now, announcement, &after);
        }
        let loaded = Message::Loaded {
            epoch: 1,
            tick: 2,
            check: crate::codec::Stepped::new(&after).check(),
        };
        hand.send(&mut server, now, &loaded);
        server.can_step(now).then_some(())?;
        let input = server.commands_for(3);
        Some(input.get(Seat(0))?.angles)
    };
    let [saved, walked] = [true, false].map(looks);
    probes.check(
        "the look after a load",
        "until its first command for the loaded world, a seat looks where the save has it look, and after a way to another area where the player looked before",
        saved == Some(SAVED) && walked == Some(BEFORE),
        format!("after a load {saved:?}, and after a way to another area {walked:?}"),
    );
}

/// The host makes up for what was pressed in late commands (`SeatState`). A
/// press of a key counts once, or never when it comes too late.
fn probe_late_presses(probes: &mut crate::probes::Probes) {
    const PRESSES: u64 = 10;
    /// Frames from one press to the next.
    const APART: u64 = 40;
    let pressed = Command {
        buttons: sim::buttons::USE,
        holds: sim::holds::KICK,
        extra: 1 << 40,
        ..Command::default()
    };
    for case in LATE_KEYS {
        let Some((mut server, mut hand, mut snap)) = loaded_host() else {
            probes.check(case.name, case.expect, false, "no host".into());
            continue;
        };
        let (mut made, mut sent, mut waits) = (1, 0, None);
        let mut on_way = VecDeque::new();
        let (mut had, mut counted) = ([false; 3], [0; 3]);
        // The first press comes after a while, and time passes after the last one.
        for frame in 0..PRESSES * APART + APART / 2 {
            let of_press = (frame + APART / 2) % APART;
            let is_down = frame >= APART / 2 && of_press < case.down;
            for nth in 0..case.ticks {
                let tick = 2 + frame * case.ticks + nth;
                let now = NetTime(tick * 8_000);
                let input = server.commands_for(tick);
                let target = tick.saturating_add_signed(-(case.behind)(of_press));
                if nth == 0 && target > made {
                    let mut commands = Commands::new(0, Some(0));
                    // The client makes none for ticks that its clock jumped over.
                    for tick in (made + 1).max(target.saturating_sub(7))..=target {
                        let command = if is_down { pressed } else { Command::default() };
                        sent += u64::from(commands.push(tick, command, 0));
                    }
                    made = target;
                    let mut payload = Vec::new();
                    commands.encode(&mut payload);
                    let mut packets = vec![payload];
                    if case.swaps && frame.is_multiple_of(2) {
                        waits = packets.pop();
                    } else {
                        packets.extend(waits.take());
                    }
                    for payload in packets {
                        let _ = hand.link.queue_unreliable(frame::COMMANDS, &payload);
                        while let Some(bytes) = hand.link.poll_transmit(now) {
                            on_way.push_back((tick + case.on_way, bytes));
                        }
                    }
                }
                while let Some((_, bytes)) = on_way.pop_front_if(|(comes, _)| *comes <= tick) {
                    server.receive(now, hand.at, &bytes);
                }
                hand.pump(&mut server, now);
                let command = input.get(Seat(0)).copied().unwrap_or_else(Command::default);
                let is = [
                    command.buttons & pressed.buttons != 0,
                    command.holds & pressed.holds != 0,
                    command.extra & pressed.extra != 0,
                ];
                for (button, count) in counted.iter_mut().enumerate() {
                    *count += u64::from(is[button] && !had[button]);
                }
                had = is;
                (snap.tick, snap.time_ms) = (tick, tick * 8);
                server.stepped_shared(now.plus(2_000), &input, Arc::new(snap.clone()));
            }
        }
        let late = (server.stats().connections.first()).map_or(0, |seat| seat.stats.late);
        probes.check(
            case.name,
            case.expect,
            counted == [PRESSES * case.counts; 3] && late > 0,
            format!("{PRESSES} presses in {sent} commands, {late} of them late; the host pressed {counted:?} times (buttons, holds, extra)"),
        );
    }
}

/// Regression probe for the v0.23.0 co-op module transition deadlock:
/// when `rebuild_beside` is enabled on a client (both `Solo`'s local client
/// and `net_join`), an install whose wire snapshot carries `Stash::DigestOnly`
/// clears `session.play` and relies on the post-`Resume` reliable keyframe.
/// If `poll_transmit` / `poll_event` never land a finished background rebuild,
/// a host client that gates stepping on `next_tick().is_some() && running()`
/// deadlocks forever (black screen, stuck tick).
fn probe_rebuild_beside_install_resumes(probes: &mut crate::probes::Probes) {
    let first = pinned::proving_ground_named(STASHED_GROUND);
    let second = pinned::proving_ground();
    let mut cfg = pinned::Setup::pinned().world;
    cfg.seats = 2;
    cfg.wanderers = 8;
    let Ok(mut world) = SimWorld::new(cfg, first.clone()) else {
        probes.check(
            "rebuild_beside install resumes",
            "world builds",
            false,
            "world err".into(),
        );
        return;
    };
    let rate = TickRate::default();
    // Install `second` once so `world` has a populated stash entry, then
    // start the session in `second` so the next transition carries
    // `Stash::DigestOnly` on the wire (just like KOTOR area transitions).
    let Ok(snap0) = world.install(second.clone(), None) else {
        probes.check(
            "rebuild_beside install resumes",
            "initial install",
            false,
            "install err".into(),
        );
        return;
    };
    let mut server = Server::new(
        ServerConfig {
            seats: 2,
            rate,
            every: 2,
            link: Config::loopback(),
            load_wait_us: 5_000_000,
            secret: [9; 32],
            join_key: None,
            credentials: credentials("host"),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 100,
        },
        LevelRequest::Stage(second.id()),
    );
    let host_peer = Peer::Local(1);
    let guest_peer = Peer::Local(2);
    server.in_process(host_peer);
    let mut now = NetTime(0);
    server.stepped(now, &TickInput::default(), &snap0);

    let beside_cfg = ClientConfig {
        link: Config::loopback(),
        rebuild_beside: true,
        ..ClientConfig::default()
    };
    let Ok(mut host_client) =
        Client::connect(credentials("host"), HOST, 21, now, beside_cfg.clone())
    else {
        probes.check(
            "rebuild_beside install resumes",
            "host client connects",
            false,
            "connect err".into(),
        );
        return;
    };
    host_client.in_process();
    let Ok(mut guest_client) = Client::connect(credentials("guest"), HOST, 22, now, beside_cfg)
    else {
        probes.check(
            "rebuild_beside install resumes",
            "guest client connects",
            false,
            "connect err".into(),
        );
        return;
    };

    let pump_pair = |server: &mut Server,
                     host_client: &mut Client,
                     guest_client: &mut Client,
                     now: &mut NetTime,
                     provide: Option<&Level>,
                     provide_guest: bool| {
        for _ in 0..8 {
            server.can_step(*now);
            while let Some((to, bytes)) = server.poll_transmit(*now) {
                if to == host_peer {
                    host_client.receive(*now, HOST, &bytes);
                } else if to == guest_peer {
                    guest_client.receive(*now, HOST, &bytes);
                }
            }
            while let Some((_, bytes)) = host_client.poll_transmit(*now) {
                server.receive(*now, host_peer, &bytes);
            }
            while let Some((_, bytes)) = guest_client.poll_transmit(*now) {
                server.receive(*now, guest_peer, &bytes);
            }
            if let Some(level) = provide {
                while let Some(ev) = host_client.poll_event() {
                    if matches!(ev, ClientEvent::NeedLevel(_)) {
                        host_client.provide_level(*now, Ok(level.clone()));
                    }
                }
                if host_client.awaits_level() {
                    host_client.provide_level(*now, Ok(level.clone()));
                }
                if provide_guest {
                    while let Some(ev) = guest_client.poll_event() {
                        if matches!(ev, ClientEvent::NeedLevel(_)) {
                            guest_client.provide_level(*now, Ok(level.clone()));
                        }
                    }
                    if guest_client.awaits_level() {
                        guest_client.provide_level(*now, Ok(level.clone()));
                    }
                }
            }
            while server.poll_event().is_some() {}
            *now = now.plus(1_000);
        }
    };

    // Join both clients, waiting for background rebuilds as frames would.
    for _ in 0..100 {
        pump_pair(
            &mut server,
            &mut host_client,
            &mut guest_client,
            &mut now,
            Some(&second),
            true,
        );
        if host_client.next_tick().is_some()
            && host_client.running()
            && guest_client.next_tick().is_some()
            && guest_client.running()
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let joined_ok = host_client.next_tick().is_some()
        && host_client.running()
        && guest_client.next_tick().is_some()
        && guest_client.running();

    // Start module transition back to `first`: host loads immediately while
    // guest lags behind, so `server.phase` stays `Waiting` until guest loads.
    let req = InstallRequest {
        game: "kjk".into(),
        module: STASHED_GROUND.into(),
        arrival: String::new(),
        seats: 2,
        players: 1,
    };
    server.installing(req);
    pump_pair(
        &mut server,
        &mut host_client,
        &mut guest_client,
        &mut now,
        None,
        false,
    );
    let Ok(after) = world.install(first.clone(), None) else {
        probes.check(
            "rebuild_beside install resumes",
            "second install",
            false,
            "install err".into(),
        );
        return;
    };
    let Some(announcement) = sim::Announcement::new(&first, None, &after) else {
        probes.check(
            "rebuild_beside install resumes",
            "announcement",
            false,
            "announcement err".into(),
        );
        return;
    };
    server.installed(now, announcement, &after);
    // Host loads first (without guest loading yet).
    pump_pair(
        &mut server,
        &mut host_client,
        &mut guest_client,
        &mut now,
        Some(&first),
        false,
    );
    let host_waiting_for_guest = !host_client.running() && host_client.next_tick().is_none();

    // Now guest finishes loading -> server resumes and sends keyframes.
    // Pump ONLY poll_transmit/receive/poll_event (as `Solo::pump` does) — NO
    // `hold()`, NO `frame_to()`, NO `settle()`, NO further server steps!
    let mut resumed_ok = false;
    for _ in 0..100 {
        pump_pair(
            &mut server,
            &mut host_client,
            &mut guest_client,
            &mut now,
            Some(&first),
            true,
        );
        if host_client.next_tick().is_some()
            && host_client.running()
            && guest_client.next_tick().is_some()
            && guest_client.running()
        {
            resumed_ok = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    probes.check(
        "rebuild_beside install: host and guest resume without deadlock",
        "both clients reach next_tick().is_some() && running() via poll_transmit/poll_event",
        joined_ok && host_waiting_for_guest && resumed_ok,
        format!(
            "joined_ok={joined_ok}, host_waiting_for_guest={host_waiting_for_guest}, \
             host=({:?}, running={}), guest=({:?}, running={})",
            host_client.next_tick(),
            host_client.running(),
            guest_client.next_tick(),
            guest_client.running()
        ),
    );
}

/// Regression probe: if `Server::hold()` fires after an install with
/// `InstallDiffers` before the post-install keyframe is sent, `Message::Hold`
/// carries the keyframe and clears `connection.due`; the client must start
/// `session.play` from that held snapshot so `release()` resumes play.
fn probe_hold_before_keyframe_resumes(probes: &mut crate::probes::Probes) {
    let first = pinned::proving_ground_named(STASHED_GROUND);
    let second = pinned::proving_ground();
    let mut cfg = pinned::Setup::pinned().world;
    cfg.seats = 1;
    cfg.wanderers = 8;
    let Ok(mut world) = SimWorld::new(cfg, first.clone()) else {
        probes.check(
            "hold before keyframe resumes",
            "world builds",
            false,
            "world err".into(),
        );
        return;
    };
    let rate = TickRate::default();
    let Ok(snap0) = world.install(second.clone(), None) else {
        probes.check(
            "hold before keyframe resumes",
            "initial install",
            false,
            "install err".into(),
        );
        return;
    };
    let mut server = Server::new(
        ServerConfig {
            seats: 1,
            rate,
            every: 2,
            link: Config::loopback(),
            load_wait_us: 5_000_000,
            secret: [10; 32],
            join_key: None,
            credentials: credentials("host"),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 100,
        },
        LevelRequest::Stage(second.id()),
    );
    let peer = Peer::Local(1);
    server.in_process(peer);
    let mut now = NetTime(0);
    server.stepped(now, &TickInput::default(), &snap0);
    let Ok(mut client) = Client::connect(
        credentials("host"),
        HOST,
        23,
        now,
        ClientConfig {
            link: Config::loopback(),
            rebuild_beside: false,
            ..ClientConfig::default()
        },
    ) else {
        probes.check(
            "hold before keyframe resumes",
            "client connects",
            false,
            "connect err".into(),
        );
        return;
    };
    client.in_process();
    exchange(
        (&mut server, &mut client, peer),
        &mut now,
        (&second, &second),
        20,
    );

    // Install `first` (carries `Stash::DigestOnly` -> `InstallDiffers`, `play = None`).
    server.installing(InstallRequest {
        game: "kjk".into(),
        module: STASHED_GROUND.into(),
        arrival: String::new(),
        seats: 1,
        players: 1,
    });
    exchange(
        (&mut server, &mut client, peer),
        &mut now,
        (&first, &first),
        10,
    );
    let Ok(after) = world.install(first.clone(), None) else {
        probes.check(
            "hold before keyframe resumes",
            "second install",
            false,
            "install err".into(),
        );
        return;
    };
    let Some(announcement) = sim::Announcement::new(&first, None, &after) else {
        probes.check(
            "hold before keyframe resumes",
            "announcement",
            false,
            "announcement err".into(),
        );
        return;
    };
    server.installed(now, announcement, &after);
    // Deliver Installed -> client commits -> sends Loaded(Check([0; 8])) ->
    // server receives Loaded (InstallDiffers, due=true) and can_step resumes,
    // THEN hold() fires BEFORE server.poll_transmit sends the keyframe!
    while let Some((_, bytes)) = server.poll_transmit(now) {
        client.receive(now, HOST, &bytes);
    }
    if client.awaits_level() {
        client.provide_level(now, Ok(first.clone()));
    }
    while let Some((_, bytes)) = client.poll_transmit(now) {
        server.receive(now, peer, &bytes);
    }
    server.can_step(now);
    server.hold();
    // Deliver Message::Resume + Message::Hold (with full keyframe).
    exchange(
        (&mut server, &mut client, peer),
        &mut now,
        (&first, &first),
        10,
    );
    // Now release the hold and deliver Message::Resume.
    server.release(now);
    exchange(
        (&mut server, &mut client, peer),
        &mut now,
        (&first, &first),
        10,
    );

    let resumed = client.next_tick().is_some() && client.running();
    probes.check(
        "hold before post-install keyframe: release resumes play",
        "client reaches next_tick().is_some() && running() after hold/release",
        resumed,
        format!(
            "next_tick={:?}, running={}",
            client.next_tick(),
            client.running()
        ),
    );
}

/// On a hosted `Server` whose `ServerConfig::link` carries a network byte
/// budget (`Config::default()`, 256 KiB/s), the host's own `in_process` peer
/// must still get an unpaced `Config::loopback()` link so large initial or
/// post-hold keyframes deliver immediately at a single timestamp without
/// multi-frame pacing delays.
fn probe_in_process_unpaced_on_hosted_server(probes: &mut crate::probes::Probes) {
    let arena = Level::arena();
    let mut cfg = pinned::Setup::pinned().world;
    cfg.seats = 1;
    cfg.wanderers = 900;
    let Ok(mut world) = SimWorld::new(cfg, arena.clone()) else {
        probes.check(
            "in_process unpaced on hosted server",
            "world builds",
            false,
            "world err".into(),
        );
        return;
    };
    let snap0 = world.snapshot();
    let rate = TickRate::default();
    let mut server = Server::new(
        ServerConfig {
            seats: 1,
            rate,
            every: 2,
            link: Config::default(),
            load_wait_us: 5_000_000,
            secret: [11; 32],
            join_key: None,
            credentials: credentials("host"),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 100,
        },
        LevelRequest::Stage(arena.id()),
    );
    let peer = Peer::Local(1);
    server.in_process(peer);
    let now = NetTime(0);
    server.stepped(now, &TickInput::default(), &snap0);

    let Ok(mut client) = Client::connect(
        credentials("host"),
        HOST,
        24,
        now,
        ClientConfig {
            link: Config::loopback(),
            rebuild_beside: true,
            ..ClientConfig::default()
        },
    ) else {
        probes.check(
            "in_process unpaced on hosted server",
            "client connects",
            false,
            "connect err".into(),
        );
        return;
    };
    client.in_process();

    // Pump at a single timestamp (`NetTime(0)`): a paced 256 KiB/s link only
    // allows a ~5 KiB burst without time advancing, whereas a loopback link
    // delivers the entire >20 KiB keyframe immediately (modulo background
    // rebuild thread completion).
    let mut loaded_event = false;
    for _ in 0..64 {
        let mut moved = false;
        server.can_step(now);
        while let Some((to, bytes)) = server.poll_transmit(now) {
            if to == peer {
                client.receive(now, HOST, &bytes);
                moved = true;
            }
        }
        while let Some((_, bytes)) = client.poll_transmit(now) {
            server.receive(now, peer, &bytes);
            moved = true;
        }
        while let Some(ev) = client.poll_event() {
            match ev {
                ClientEvent::NeedLevel(_) => {
                    client.provide_level(now, Ok(arena.clone()));
                    moved = true;
                }
                ClientEvent::Loaded { .. } => loaded_event = true,
                _ => {}
            }
        }
        if client.awaits_level() {
            client.provide_level(now, Ok(arena.clone()));
            moved = true;
        }
        if !moved {
            if client.next_tick().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    let ok = loaded_event && client.next_tick().is_some() && client.running();
    probes.check(
        "in_process unpaced on hosted server",
        "in_process peer receives full keyframe at NetTime(0) without pacing",
        ok,
        format!(
            "loaded_event={loaded_event}, next_tick={:?}, running={}, bytes_sent={:?}",
            client.next_tick(),
            client.running(),
            server
                .stats()
                .connections
                .first()
                .map(|c| c.link.bytes_sent)
        ),
    );
}

// ---------------------------------------------------------------------------
// The determinism world.

/// The pinned determinism world (`sim::determinism`): four seats, 32
/// wanderers and the spawner in the arena, the proving ground installed
/// after `install_at`; seats driven by the determinism pilot.
const STASHED_GROUND: &str = "stashed_ground";

pub struct Determinism {
    setup: pinned::Setup,
    install_at: u64,
    stash_at: Option<u64>,
    idle: bool,
    start_in_ground: bool,
    /// Every character has a row of the crowd's mod (`with_churn`).
    churn: bool,
    /// The host saves after this tick (`with_save`).
    save_at: Option<u64>,
    /// The host keeps the world after the first tick and reloads it in
    /// place after the second (`with_reload`), and the world kept.
    reload: Option<(u64, u64)>,
    kept: Option<Snapshot>,
    arena: Level,
    stashed: Level,
    ground: Level,
}

impl Determinism {
    pub fn new(install_at: u64) -> Determinism {
        Determinism {
            setup: pinned::Setup::pinned(),
            install_at,
            stash_at: None,
            idle: false,
            start_in_ground: false,
            churn: false,
            save_at: None,
            reload: None,
            kept: None,
            arena: Level::arena(),
            stashed: pinned::proving_ground_named(STASHED_GROUND),
            ground: pinned::proving_ground(),
        }
    }

    /// Also installs `STASHED_GROUND` first at `at` so the later install
    /// leaves a populated module entry in `Snapshot::stash`.
    pub fn with_stash(self, at: u64) -> Determinism {
        Determinism {
            stash_at: Some(at),
            ..self
        }
    }

    /// Sends idle zero commands for every seat instead of pilot actions.
    pub fn idle(self) -> Determinism {
        Determinism { idle: true, ..self }
    }

    /// Attaches `mods` to every level used in this session (host and clients).
    pub fn with_mods(self, mods: Arc<dyn sim::hooks::ModHooks>) -> Determinism {
        Determinism {
            arena: self.arena.with_mods(Some(Arc::clone(&mods))),
            stashed: self.stashed.with_mods(Some(Arc::clone(&mods))),
            ground: self.ground.with_mods(Some(mods)),
            ..self
        }
    }

    /// Attaches the crowd's mod, which changes 32 bytes of every character
    /// at every tick.
    pub fn with_churn(self) -> Determinism {
        Determinism {
            churn: true,
            ..self.with_mods(Arc::new(ChurnMod::default()))
        }
    }

    /// Overrides the determinism world/pilot setup (e.g. 3p co-op budget tests).
    pub fn with_setup(self, setup: pinned::Setup) -> Determinism {
        Determinism { setup, ..self }
    }

    /// Starts directly in `proving_ground` rather than the placeholder `arena`.
    pub fn in_ground(self) -> Determinism {
        Determinism {
            start_in_ground: true,
            ..self
        }
    }

    /// The host also saves after `at`, if given.
    pub fn with_save(self, at: Option<u64>) -> Determinism {
        Determinism {
            save_at: at,
            ..self
        }
    }

    /// The host keeps its world after `keep` and reloads it after
    /// `reload` (ticks; I30 P13).
    pub fn with_reload(self, keep: u64, reload: u64) -> Determinism {
        Determinism {
            reload: Some((keep, reload)),
            ..self
        }
    }
}

impl Scenario for Determinism {
    fn start(&mut self) -> (SimWorld, Level, LevelRequest) {
        let level = if self.start_in_ground {
            self.ground.clone()
        } else {
            self.arena.clone()
        };
        let mut world = SimWorld::new(self.setup.world, level.clone())
            .unwrap_or_else(|error| panic!("the determinism world: {error}"));
        if self.churn {
            ChurnMod::seed(&mut world);
        }
        let request = if self.start_in_ground {
            let snapshot = world.snapshot();
            let announcement =
                sim::Announcement::new(&level, None, &snapshot).expect("ground announcement");
            LevelRequest::Module(announcement)
        } else {
            LevelRequest::Stage(level.id())
        };
        (world, level, request)
    }

    fn command(&mut self, seat: Seat, tick: u64, _view: Option<&Snapshot>) -> Option<Command> {
        if self.idle {
            return Some(Command::default());
        }
        pinned::pilot(self.setup.pilot, tick, self.setup.world.seats)
            .get(seat)
            .copied()
    }

    fn level(&mut self, request: &LevelRequest) -> Result<Level, String> {
        match request {
            LevelRequest::Stage(id) if *id == self.arena.id() => Ok(self.arena.clone()),
            LevelRequest::Module(announcement) if announcement.module == GROUND => {
                Ok(self.ground.clone())
            }
            LevelRequest::Module(announcement) if announcement.module == STASHED_GROUND => {
                Ok(self.stashed.clone())
            }
            other => Err(format!("not this world's level: {other:?}")),
        }
    }

    fn plan(&mut self, request: &InstallRequest) -> Result<Level, String> {
        if request.module == GROUND {
            Ok(self.ground.clone())
        } else if request.module == STASHED_GROUND {
            Ok(self.stashed.clone())
        } else {
            Err(format!("{}: not this world's module", request.module))
        }
    }

    fn install_after(&mut self, snapshot: &Snapshot) -> Option<InstallRequest> {
        let module_req = |module: &str, players: u8| InstallRequest {
            game: "kjk".to_string(),
            module: module.to_string(),
            arrival: String::new(),
            seats: snapshot.seats(),
            players,
        };
        if Some(snapshot.tick) == self.stash_at && snapshot.place.is_none() {
            return Some(module_req(
                STASHED_GROUND,
                snapshot.players_for(STASHED_GROUND),
            ));
        }
        if snapshot.tick == self.install_at
            && snapshot
                .place
                .as_ref()
                .is_none_or(|place| place.module != GROUND)
        {
            return Some(module_req(GROUND, snapshot.players_for(GROUND)));
        }
        let (keep, reload) = self.reload?;
        if snapshot.tick == keep {
            self.kept = Some(snapshot.clone());
        }
        let kept = self.kept.as_ref().filter(|_| snapshot.tick == reload)?;
        Some(module_req(GROUND, kept.place.as_ref()?.players))
    }

    fn restored(&mut self, _request: &InstallRequest) -> Option<Snapshot> {
        self.kept.take()
    }

    /// Eight full parts and one byte more of the snapshot's bytes, over and
    /// over: sent whole, the install after it would wait 2 s at the budget.
    fn save_after(&mut self, snapshot: &Snapshot) -> Option<Vec<u8>> {
        (Some(snapshot.tick) == self.save_at).then(|| {
            let bytes = snapshot.encode();
            let len = 8 * SAVE_PART + 1;
            bytes.iter().copied().cycle().take(len).collect()
        })
    }
}

/// Netem conditions: one-way delay and jitter (ms), loss (percent) in
/// bursts, duplication and reordering (per mille).
pub fn conditions(delay_ms: u64, jitter_ms: u64, loss_percent: u64, burst: u64) -> Conditions {
    Conditions {
        delay_us: delay_ms * 1000,
        jitter_us: jitter_ms * 1000,
        loss_ppm: loss_percent * 10_000,
        burst_milli: burst.max(1) * 1000,
        ..Conditions::default()
    }
}

/// Two clients on a clean 1 ms link as `kjk net session`'s `lan` has them,
/// and a third joining at 4 s that builds each level in 3 s: the host's
/// install at 6 s comes while it still builds the level it joined in.
fn slow_first_level() -> Setup {
    let mut clients = joiners(0, 100_000);
    clients.push(Joiner {
        at_us: 4_000_000,
        frame_us: 16_667,
        plan_us: 3_000_000,
    });
    Setup {
        name: "slow_first_level".into(),
        clients,
        own_first: false,
        filtered: false,
        conditions: conditions(1, 0, 0, 1),
        seconds: 14,
        every: 2,
        seed: 17,
        load_wait_us: 5_000_000,
        host_plan_us: 150_000,
        corrupt_ppm: 0,
        cut: None,
        hold: None,
        host_frame_us: 0,
        hitches: Hitches::default(),
        margins: Margins::default(),
        rewinds: Rewinds::default(),
        kill_threads_at_us: None,
    }
}

/// `count` clients that join half a second apart, at 60, 144 and 120 frames
/// a second in turn.
pub fn crowd_joiners(count: u64, plan_us: u64) -> Vec<Joiner> {
    (0..count)
        .map(|index| Joiner {
            at_us: index * 500_000,
            frame_us: [16_667, 6_944, 8_333][index as usize % 3],
            plan_us,
        })
        .collect()
}

/// Clients at 60, 144 and 120 frames a second; the third joins at
/// `third_at_us` (none if 0).
pub fn joiners(third_at_us: u64, plan_us: u64) -> Vec<Joiner> {
    let mut joiners = vec![
        Joiner {
            at_us: 0,
            frame_us: 16_667,
            plan_us,
        },
        Joiner {
            at_us: 3_000,
            frame_us: 6_944,
            plan_us: plan_us + plan_us / 2,
        },
    ];
    if third_at_us > 0 {
        joiners.push(Joiner {
            at_us: third_at_us,
            frame_us: 8_333,
            plan_us: plan_us * 4,
        });
    }
    joiners
}

/// Times restoring a world from each sample and stepping its ticks
/// again as prediction does: (restore µs, re-step µs per tick) over every
/// sample, from a clock the caller supplies (in microseconds). A first,
/// untimed pass warms caches and allocators.
pub fn bench(samples: &[Sample], ticks: usize, clock: &dyn Fn() -> f64) -> (f64, f64) {
    let rate = TickRate::default();
    let pass = || {
        let (mut restore, mut stepping, mut restores, mut steps) = (0.0, 0.0, 0u32, 0u32);
        for sample in samples {
            let started = clock();
            let Ok(mut world) = SimWorld::from_snapshot(&sample.snapshot, sample.level.clone())
            else {
                continue;
            };
            let restored = clock();
            let mut tick = sample.snapshot.tick;
            for input in sample.inputs.iter().take(ticks) {
                tick += 1;
                let reason = StepReason::Predict;
                std::hint::black_box(step(&mut world, tick, input, rate.msec(tick), reason));
                steps += 1;
            }
            restore += restored - started;
            stepping += clock() - restored;
            restores += 1;
        }
        (
            restore / f64::from(restores.max(1)),
            stepping / f64::from(steps.max(1)),
        )
    };
    pass();
    pass()
}
