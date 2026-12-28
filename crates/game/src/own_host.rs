//! A host inside the program of a player, for a stage whose ships fly into space
//! (`kjk play --stage space`, `kjk host --stage space`, the console's `space` command).
//!
//! The host steps a universe with several cells ([`UniverseHost`]) on a thread of its own and
//! has a server like any other host. The player's own game joins it over a socket of this
//! computer (`crate::join_session`), as the games of the other players do. So one player alone
//! can do the same as several players, and all of them see the same.
//!
//! The host ends when the player's session ends ([`OwnHost`] is dropped). It cannot save.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use net::handshake::{Credentials, JoinKey};
use net::io::Socket;
use net::netem::{Conditions, Netem};
use net::session::server::Server;
use net::session::{LevelRequest, ServerConfig};
use net::{Peer, Transport};
use server_port::cells::PortCells;
use sim::combat::Sheet;
use sim::interest::AddedInterest;
use sim::{
    Beginning, CellId, IdShare, InternId, Level, Origin, Seat, TickRate, Universe, WorldConfig,
};
use universe_host::host::{Cells, UniverseHost};
use vfs::{Discovery, Game};

use crate::profile::LoadedProfile;
use crate::stage::{SessionAssets, Stage};
use crate::stage_cells::StageCells;
use crate::{lobby_host, server_ports, solo, space_arena, stage_cells};

/// The cell of the landing pad. The ports of the planets have the numbers after it. The universe
/// makes the cells in space.
pub const PAD: CellId = server_port::cells::FIRST;
/// So many cells can run at the same time.
const CELLS: u8 = sim::MAX_ACTIVE_CELLS;
/// The players begin beside each other, so many metres apart.
const APART_M: f32 = 1.2;
/// The host waits at most so long for a datagram.
const WAIT: Duration = Duration::from_micros(400);
/// How long a player may take to load a cell.
const LOAD_WAIT_US: u64 = 30_000_000;

/// Whether ships leave the stage `name` when a host with several cells plays it.
pub fn has_travel(name: &str) -> bool {
    name == space_arena::NAME
}

/// The universe of the space stage before its first tick. No player has a character yet.
pub fn begin(
    (level, sheet): (Level, Sheet),
    rules: Arc<rules::RuleBook>,
    seats: u8,
    traffic: bool,
) -> Result<Universe, String> {
    let mut universe = Universe::of_server(Beginning {
        share: IdShare { nth: 0, of: 1 },
        clock: (0, 0),
        max_active_cells: CELLS,
        seats,
        root: space_arena::frame(PAD),
        level,
        config: WorldConfig {
            sheet,
            ..WorldConfig::one_seat()
        },
        rules,
    })?;
    universe.set_space_lives(true);
    universe.set_space_traffic(traffic);
    universe.set_home_in_space(Some(Origin::At(space_arena::beside())));
    Ok(universe)
}

/// The ports of the planets, each with the record of its landing places.
pub type Ports = Vec<(InternId, Level)>;

/// The cells of the space stage. The pad always runs. The `ports` of the planets run while
/// somebody is there or flies down to them.
pub fn cells(sheet: Sheet, ports: &Ports) -> Box<dyn Cells> {
    let begins = move |seat: Seat| {
        let [x, y, z] = space_arena::SPAWN;
        let at = [x, y + f32::from(seat.0) * APART_M, z];
        (at, space_arena::YAW, sheet)
    };
    Box::new(PortCells::new(space_arena::NAME, ports, begins))
}

/// The cells of the space stage `stage` in a game with files. The ports of the planets are there,
/// and so are the areas of the game that have landing places. Without them the ships can still
/// fly through space.
pub fn cells_of(stage: &Stage) -> Box<dyn Cells> {
    let Some(installer) = &stage.installer else {
        return cells(stage.sheet, &Vec::new());
    };
    let ports = server_ports::of_the_stage(installer).unwrap_or_else(|why| {
        bevy::log::warn!("no ship can land on a planet: {why}");
        Vec::new()
    });
    let areas = stage_cells::areas(stage.level.universe(), space_arena::NAME);
    let ports = cells(stage.sheet, &ports);
    Box::new(StageCells::new(ports, &areas, installer, stage.sheet))
}

/// Who can join the host.
#[derive(Clone, Copy)]
pub enum Joins<'a> {
    /// Only the player whose program it is.
    Nobody,
    Players {
        seats: u8,
        address: SocketAddr,
        password: Option<&'a str>,
        /// Steam friends join too, where Steam is running.
        steam: bool,
        allow_client_mods: Option<bool>,
    },
}

/// What a host needs.
pub struct Spec<'a> {
    pub joins: Joins<'a>,
    pub sheet: Sheet,
    pub conditions: Conditions,
    pub profile: Option<&'a Arc<LoadedProfile>>,
    pub combat_modes: &'a sim::CombatModeRegistry,
    /// Where what takes a while is told (the loading screen's line).
    pub status: &'a dyn Fn(String),
}

/// A host that runs beside the player's game.
pub struct OwnHost {
    /// Where the player's own game joins.
    address: SocketAddr,
    stops: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl OwnHost {
    /// Starts the space stage. The host answers when this returns.
    pub fn start(discovery: &Discovery, spec: &Spec<'_>) -> Result<Self, String> {
        crate::installs::engine().check_several_cells()?;
        let ja_assets =
            lobby_host::host_has_jedi_academy(discovery, spec.profile.map(|profile| &**profile));
        let assets = SessionAssets::new(discovery, spec.profile, ja_assets)?;
        (spec.status)("Loading the space stage".to_string());
        let seats = match spec.joins {
            Joins::Nobody => 1,
            Joins::Players { seats, .. } => seats,
        };
        let name = space_arena::NAME;
        let stage = assets.stage(discovery, name, None, (seats, 1), spec.combat_modes)?;
        let (cells, level) = (cells_of(&stage), stage.level);
        let universe = begin((level.clone(), spec.sheet), assets.rules(), seats, true)?;

        let mut games = vec![Game::Kotor1];
        if assets.ja_assets {
            games.push(Game::JediAcademy);
        }
        let profile = assets.profile.as_deref();
        games.extend(profile.map(|loaded| loaded.profile.game));
        games.sort_unstable();
        games.dedup();
        let (data, client_mods) =
            crate::world_data_and_client_mods(discovery, &games, profile, spec.status)?;
        let allows = match spec.joins {
            Joins::Players {
                allow_client_mods: Some(allows),
                ..
            } => allows,
            _ => crate::default_allow_client_mods(&level),
        };
        let shown = if allows { client_mods } else { Vec::new() };
        let rules = assets.rules();
        let credentials =
            solo::credentials_with_rules_and_client_mods("host", data, &rules, &shown)
                .with_combat_modes(level.combat_modes().mode_versions());
        let server = server(&level, &spec.joins, seats, credentials)
            .with_allow_client_mods(allows)
            .with_ja_assets(assets.ja_assets);
        Self::run(universe, server, cells, spec)
    }

    /// Runs `universe` on a thread, with a socket for `server`.
    pub fn run(
        universe: Universe,
        mut server: Server,
        cells: Box<dyn Cells>,
        spec: &Spec<'_>,
    ) -> Result<Self, String> {
        let (bind, steam) = match spec.joins {
            Joins::Nobody => (SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), false),
            Joins::Players { address, steam, .. } => (address, steam),
        };
        let socket = crate::listen_socket_for(bind, steam, server.seats())?;
        let bound = socket.udp_end().and_then(net::io::Udp::address);
        let bound = bound.ok_or("the host has no address")?;
        let mut transport = Netem::new(socket, spec.conditions);
        let stops = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&stops);
        let run = move || {
            let (now, added) = (solo::now(), AddedInterest::default());
            let host = UniverseHost::start(now, &mut server, universe, cells, added).stay();
            steps(host, &mut server, &mut transport, &stop);
        };
        let thread = std::thread::Builder::new().name("own host".into());
        let thread = thread.spawn(run).map_err(|why| why.to_string())?;
        Ok(Self {
            address: own_address(bound),
            stops,
            thread: Some(thread),
        })
    }

    /// Where the player's own game joins.
    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for OwnHost {
    fn drop(&mut self) {
        self.stops.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The address on this computer of a socket that is bound to `bound`.
fn own_address(bound: SocketAddr) -> SocketAddr {
    let ip = match bound {
        SocketAddr::V4(own) if own.ip().is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        SocketAddr::V6(own) if own.ip().is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        own => own.ip(),
    };
    SocketAddr::new(ip, bound.port())
}

/// The server of a host that begins in `level`.
pub fn server(level: &Level, joins: &Joins<'_>, seats: u8, credentials: Credentials) -> Server {
    let password = match joins {
        Joins::Players { password, .. } => *password,
        Joins::Nobody => None,
    };
    let config = ServerConfig {
        seats,
        rate: TickRate::default(),
        every: if seats > 4 { 4 } else { 2 },
        link: net::link::Config::default(),
        load_wait_us: LOAD_WAIT_US,
        secret: solo::random_key(),
        join_key: password.map(JoinKey::new),
        credentials,
        stances: Vec::new(),
        collision: ::session::collision().code(),
        quorum_percent: if seats > 4 { 80 } else { 100 },
    };
    Server::new(config, LevelRequest::Stage(level.id()))
}

/// Plays until `stops`.
fn steps(
    mut host: UniverseHost,
    server: &mut Server,
    transport: &mut Netem<Socket>,
    stops: &AtomicBool,
) {
    let mut is_alone = true;
    while !stops.load(Ordering::Relaxed) && !host.is_over() {
        let now = solo::now();
        transport.poll(now);
        while let Some(datagram) = Transport::recv(transport) {
            // The first seat has the rights of the host. So the others wait until the player's
            // own game is here.
            if is_alone && !is_here(datagram.from) {
                continue;
            }
            server.receive(now, datagram.from, &datagram.bytes);
        }
        is_alone &= server.stats().connections.is_empty();
        host.turn(now, server);
        send(server, transport);
        while server.poll_event().is_some() {}
        while let Some(event) = host.poll_event() {
            bevy::log::warn!(target: "session", ?event, "the host of the space stage");
        }
        transport.inner().wait(WAIT);
    }
    host.stop(solo::now(), server);
    server.shutdown(solo::now());
    send(server, transport);
}

/// Whether a datagram comes from this computer.
fn is_here(from: Peer) -> bool {
    match from {
        Peer::Addr(address) => address.ip().to_canonical().is_loopback(),
        _ => false,
    }
}

/// Sends what `server` has for the players.
pub fn send<T: Transport>(server: &mut Server, transport: &mut Netem<T>) {
    let now = solo::now();
    while let Some(job) = server.poll_encode_job(now) {
        server.finish_encode(now, job.run());
    }
    while let Some((to, bytes)) = server.poll_transmit(now) {
        Transport::send(transport, to, &bytes);
    }
    transport.poll(now);
}
