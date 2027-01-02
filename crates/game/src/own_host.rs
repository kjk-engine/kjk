//! A host inside the program of a player, for a stage whose ships fly into space
//! (`kjk play --stage space`, `kjk host --stage space`, the console's `space` command) and for a
//! campaign with flight (`campaign_host`).
//!
//! The host steps a universe with several cells ([`UniverseHost`]) on a thread of its own and
//! has a server like any other host. The player's own game joins it over a socket of this
//! computer (`crate::join_session`), as the games of the other players do. So one player alone
//! can do the same as several players, and all of them see the same.
//!
//! The player's own game asks the host for more than a joined player can ([`Order`]). It holds the
//! world while a menu is open, and it saves and loads. The host ends when the player's session
//! ends ([`OwnHost`] is dropped).

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use net::handshake::{Credentials, JoinKey};
use net::io::Socket;
use net::netem::{Conditions, Netem};
use net::session::msg::InstallRequest;
use net::session::server::{FOR_GOOD, SeatKey, Server};
use net::session::{LevelRequest, ServerConfig};
use net::{Peer, Transport};
use server_port::cells::PortCells;
use sim::combat::Sheet;
use sim::interest::AddedInterest;
use sim::notice::Notice;
use sim::{
    Beginning, CellId, IdShare, InternId, Level, Origin, Seat, TickRate, Universe, WorldConfig,
};
use sim_core::campaign::GuestPlays;
use universe_host::host::{Cells, HostEvent, UniverseHost};
use universe_host::recorder::Recorder;
use vfs::{Discovery, Game};

use crate::by_hand::Outfit;
use crate::campaign_host::{About, Campaign};
use crate::mod_costs::Look;
use crate::profile::LoadedProfile;
use crate::settings::Settings;
use crate::solo::OpenNet;
use crate::stage::{SessionAssets, Stage};
use crate::stage_cells::StageCells;
use crate::{lobby_host, server_ports, solo, space_arena, stage_cells};

/// The cell of the landing pad. The ports of the planets have the numbers after it. The universe
/// makes the cells in space.
pub const PAD: CellId = server_port::cells::FIRST;
/// The players begin beside each other, so many metres apart.
const APART_M: f32 = 1.2;
/// The host waits at most so long for a datagram.
const WAIT: Duration = Duration::from_micros(400);
/// How long a player may take to load a cell.
const LOAD_WAIT_US: u64 = 30_000_000;
/// The host keeps the seat of the player whose program it is for so long, in microseconds.
const OWN_SEAT_US: u64 = 600_000_000;
/// The game waits at most so long for an answer of the host's thread.
const LOOK_WAIT: Duration = Duration::from_secs(5);
/// The folder in the run folder that has the recordings of a stage.
pub const RECORDINGS: &str = "recordings";
/// The ticks of one recording, and how many recordings are kept.
pub const RECORDING: (u64, usize) = (60 * 125, 60);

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
    let home = space_arena::beside_in(level.universe());
    let mut universe = Universe::of_server(Beginning {
        share: IdShare { nth: 0, of: 1 },
        clock: (0, 0),
        max_active_cells: sim::cells_for(seats),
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
    universe.set_home_in_space(Some(Origin::At(home)));
    Ok(universe)
}

/// Gives every one of the `seats` the face and the portrait that a player without a character of
/// their own has there. They come from the tables of the game that `stage` has. Without a game
/// nobody has a face.
pub fn faces(universe: &mut Universe, stage: &Stage) -> Result<(), String> {
    let resolver = (stage.installer.as_deref()).and_then(|own| own.base_resolver().ok());
    let Some(resolver) = resolver else {
        return Ok(());
    };
    let pad = universe.cell_mut(PAD).ok_or("there is no pad")?.sim_mut();
    crate::persona::start(pad, resolver, stage.seats, &[], None)?;
    Ok(())
}

/// Gives the first player a character on the pad with the `outfit`, before anybody has joined.
pub fn move_in(
    universe: &mut Universe,
    cells: &mut dyn Cells,
    outfit: Outfit<'_>,
) -> Result<(), String> {
    let first = Seat(0);
    let new = cells.new_character(first, &[PAD].into());
    let new = new.ok_or("the pad has no place for the first player")?;
    universe.add_character(first, &new)?;
    let pad = universe.cell_mut(PAD).ok_or("there is no pad")?.sim_mut();
    outfit.put_on(pad, &new.sheet)
}

/// The ports of the planets, each with the record of its landing places.
pub type Ports = Vec<(InternId, Level)>;

/// The cells of the space stage. The pad always runs. The `ports` of the planets run while
/// somebody is there or flies down to them.
pub fn cells(sheet: Sheet, ports: &Ports) -> Box<dyn Cells> {
    Box::new(port_cells(sheet, ports))
}

fn port_cells(
    sheet: Sheet,
    ports: &Ports,
) -> PortCells<impl Fn(Seat) -> ([f32; 3], f32, Sheet) + Send + use<>> {
    let begins = move |seat: Seat| {
        let [x, y, z] = space_arena::SPAWN;
        let at = [x, y + f32::from(seat.0) * APART_M, z];
        (at, space_arena::YAW, sheet)
    };
    PortCells::new(space_arena::NAME, ports, begins)
}

/// The cells of the space stage `stage` in a game with files. The ports of the planets are there,
/// and so are the areas of the game that have landing places. Without them the ships can still
/// fly through space.
pub fn cells_of(stage: &Stage) -> Box<dyn Cells> {
    let Some(installer) = &stage.installer else {
        return cells(stage.sheet, &Vec::new());
    };
    let ports: Box<dyn Cells> = match server_ports::of_the_stage(installer) {
        Ok((ports, made)) => Box::new(port_cells(stage.sheet, &ports).with_made(made)),
        Err(why) => {
            bevy::log::warn!("no ship can land on a planet: {why}");
            cells(stage.sheet, &Vec::new())
        }
    };
    let areas = stage_cells::areas(stage.level.universe(), space_arena::NAME);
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
        /// Players can join with a code (`--relay`).
        relay: bool,
        /// The address of the service that gives the code, when it is not the usual one.
        relay_url: Option<&'a str>,
        allow_client_mods: Option<bool>,
        /// The players are sent only the ships that their sensors have found ([`hides_ships`]).
        hides_ships: bool,
    },
}

/// The setting with which a host sends the other players every ship. It has the value `false`
/// then.
const HIDE_SHIPS: &str = "host.hide_unknown_ships";

/// Whether the host on this computer sends its players only the ships that their sensors have
/// found.
pub fn hides_ships() -> bool {
    says_to_hide(Settings::read().value(HIDE_SHIPS))
}

/// The same for this value of the setting. A host without the setting hides the ships.
pub fn says_to_hide(value: Option<&str>) -> bool {
    value != Some("false")
}

impl Joins<'_> {
    /// How many players there can be.
    pub fn seats(&self) -> u8 {
        match self {
            Joins::Nobody => 1,
            Joins::Players { seats, .. } => *seats,
        }
    }

    /// What the host adds to the interest of its players. A player who is alone is sent
    /// everything, because nobody else could be hurt by it.
    pub fn added_interest(&self) -> AddedInterest {
        let by_sensors = match self {
            Joins::Nobody => false,
            Joins::Players { hides_ships, .. } => *hides_ships,
        };
        AddedInterest {
            by_sensors,
            ..AddedInterest::default()
        }
    }

    /// Whether the players may use mods that change only what they see and hear. A player who is
    /// alone always may, as in a game without a host.
    pub fn allow_client_mods(&self, level: &Level) -> bool {
        match self {
            Joins::Nobody => true,
            Joins::Players {
                allow_client_mods, ..
            } => allow_client_mods.unwrap_or_else(|| crate::default_allow_client_mods(level)),
        }
    }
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

/// What the player's own game asks of its host. The host does it between two ticks.
pub enum Order {
    /// Holds the game, or lets it go on ([`UniverseHost::hold`]).
    Hold(bool),
    /// Reads or changes the universe.
    Look(Box<dyn FnOnce(&mut Universe) + Send>),
    /// Asks what the code of each mod has used up to now.
    ModCosts(Sender<Look>),
    /// Tells the player in this seat something.
    Say(Seat, String),
    /// Sends a save to the other players (`saves::copies`).
    Copy(Vec<u8>),
    /// Asks whose seats are kept for good (`Server::keys_for_good`).
    Keys(Sender<Vec<(Seat, SeatKey)>>),
    /// A save is loaded soon. The world stands still, and all players load the area of the
    /// request. The answer is the last tick of the world.
    Installing(InstallRequest, Sender<u64>),
    /// The save does not load, and the game goes on.
    Abandon,
    /// The game goes on in this campaign.
    Load(Box<Campaign>),
    /// Records the stage into this folder. A campaign is not recorded. The game looks into its
    /// universe about once in a second ([`Order::Look`]), and each look ends a recording.
    Record(PathBuf),
}

/// What the host tells the player's own game.
pub enum Word {
    /// A player hears this. Only the game has the words for it.
    Notice(Seat, Notice),
    /// Players wanted to go to this module, and it does not load.
    NoModule(String),
}

/// What a host plays.
struct Plays {
    universe: Universe,
    cells: Box<dyn Cells>,
    /// How many players there are, which the host keeps up to date.
    players: Arc<AtomicU8>,
    /// The campaign. A stage has none, and its players never go to another module.
    campaign: Option<About>,
}

impl Plays {
    /// A stage, which has no campaign.
    fn stage(universe: Universe, cells: Box<dyn Cells>) -> Self {
        Self {
            universe,
            cells,
            players: Arc::default(),
            campaign: None,
        }
    }
}

/// A host that runs beside the player's game.
pub struct OwnHost {
    /// Where the player's own game joins.
    address: SocketAddr,
    stops: Arc<AtomicBool>,
    orders: Sender<Order>,
    words: Mutex<Receiver<Word>>,
    players: Arc<AtomicU8>,
    /// Whether the host takes a few ticks for what a player did in a menu that holds the game.
    answers: Arc<AtomicBool>,
    /// Whether the game was asked to hold.
    is_held: bool,
    campaign: Option<About>,
    /// With this token the player's own game gets the seat that the host keeps for it.
    token: Option<u64>,
    thread: Option<JoinHandle<()>>,
}

impl OwnHost {
    /// Starts the space stage. The player whose program this is has a character there with the
    /// `outfit`. The host answers when this returns.
    pub fn start(
        discovery: &Discovery,
        spec: &Spec<'_>,
        outfit: Outfit<'_>,
    ) -> Result<Self, String> {
        crate::installs::engine().check_several_cells()?;
        let ja_assets =
            lobby_host::host_has_jedi_academy(discovery, spec.profile.map(|profile| &**profile));
        let assets = SessionAssets::new(discovery, spec.profile, ja_assets)?;
        (spec.status)("Loading the space stage".to_string());
        let seats = spec.joins.seats();
        let name = space_arena::NAME;
        let stage = assets.stage(discovery, name, None, (seats, 1), spec.combat_modes)?;
        let mut cells = cells_of(&stage);
        let begins = (stage.level.clone(), spec.sheet);
        let mut universe = begin(begins, assets.rules(), seats, true)?;
        faces(&mut universe, &stage)?;
        move_in(&mut universe, &mut *cells, outfit)?;
        let level = stage.level;
        let profile = assets.profile.as_deref();
        let begins = Begins {
            level: &level,
            request: LevelRequest::Stage(level.id()),
            seats,
            game: crate::stage::space_game(discovery, profile),
            has_ja: assets.ja_assets,
            has_stances: false,
            keys: &[],
        };
        let rules = assets.rules();
        let server = begins.server(discovery, (profile, &rules), spec, None)?;
        Self::spawn(Plays::stage(universe, cells), server)
    }

    /// Starts the host of `campaign`, which begins in `level`. The host answers when this returns.
    /// The players of the co-op lobby `lobby` are kept.
    pub fn campaign(
        discovery: &Discovery,
        campaign: Campaign,
        (level, rules): (&Level, &Arc<rules::RuleBook>),
        spec: &Spec<'_>,
        lobby: Option<OpenNet>,
    ) -> Result<Self, String> {
        let (announced, start) = &campaign.first;
        let begins = Begins {
            level,
            request: LevelRequest::Module(announced.clone()),
            seats: start.seats(),
            game: Game::from_key(&announced.game).ok_or("the campaign is of no known game")?,
            has_ja: !level.odyssey_only(),
            has_stances: start.saber_rules.stance_sets(),
            keys: &campaign.keys,
        };
        let profile = spec.profile.map(|profile| &**profile);
        let server = begins.server(discovery, (profile, rules), spec, lobby)?;
        let plays = Plays {
            universe: campaign.universe,
            cells: Box::new(campaign.cells),
            players: Arc::clone(&campaign.about.players),
            campaign: Some(campaign.about),
        };
        Self::spawn(plays, server)
    }

    /// Runs `universe` on a thread, with a socket for `server`. The first player from this
    /// computer is the one whose program it is.
    pub fn run(
        universe: Universe,
        server: Server,
        cells: Box<dyn Cells>,
        spec: &Spec<'_>,
    ) -> Result<Self, String> {
        let transport = listen(spec, server.seats())?;
        let listening = Listening {
            server,
            transport,
            token: None,
            added: spec.joins.added_interest(),
        };
        Self::spawn(Plays::stage(universe, cells), listening)
    }

    fn spawn(plays: Plays, listening: Listening) -> Result<Self, String> {
        let Listening {
            mut server,
            mut transport,
            token,
            added,
        } = listening;
        let bound = transport.inner().udp_end().and_then(net::io::Udp::address);
        let bound = bound.ok_or("the host has no address")?;
        let stops = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&stops);
        let (orders, ordered) = channel();
        let (tells, words) = channel();
        let (players, campaign) = (Arc::clone(&plays.players), plays.campaign.clone());
        let answers = Arc::new(AtomicBool::new(false));
        let answering = Arc::clone(&answers);
        let run = move || {
            let _timer = net::io::FineTimer::start();
            let now = solo::now();
            let Plays {
                universe,
                cells,
                players,
                campaign,
            } = plays;
            let keeps = keeps_seats(&universe);
            let host = UniverseHost::start(now, &mut server, universe, cells, added);
            let mut host = host.keeping_seats(keeps);
            if campaign.is_none() {
                host = host.stay();
            }
            let game = Line {
                stops: stop,
                orders: ordered,
                tells,
                players,
                answers: answering,
                key: token.and_then(SeatKey::of),
                address: own_address(bound),
            };
            steps(host, &mut server, &mut transport, &game);
        };
        let thread = std::thread::Builder::new().name("own host".into());
        let thread = thread.spawn(run).map_err(|why| why.to_string())?;
        Ok(Self {
            address: own_address(bound),
            stops,
            orders,
            words: Mutex::new(words),
            players,
            answers,
            is_held: false,
            campaign,
            token,
            thread: Some(thread),
        })
    }

    /// Where the player's own game joins.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The token with which the player's own game joins.
    pub fn token(&self) -> Option<u64> {
        self.token
    }

    /// The campaign that this host plays. There is none when it plays a stage.
    pub fn about(&self) -> Option<&About> {
        self.campaign.as_ref()
    }

    /// Whether nobody but the player of this program plays.
    pub fn is_alone(&self) -> bool {
        self.players.load(Ordering::Relaxed) <= 1
    }

    /// Whether the held game goes on for a moment because of what a player did.
    pub fn is_answering(&self) -> bool {
        self.answers.load(Ordering::Relaxed)
    }

    /// Holds the game, or lets it go on.
    pub fn hold(&mut self, holds: bool) {
        if self.is_held != holds {
            self.is_held = holds;
            self.order(Order::Hold(holds));
        }
    }

    /// Asks the host for something. A host that has ended does nothing.
    pub fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }

    /// Where another thread of the game asks the host.
    pub fn orders(&self) -> Sender<Order> {
        self.orders.clone()
    }

    /// The game goes on in `campaign`, which was loaded from a save.
    pub fn load(&mut self, campaign: Campaign) {
        self.campaign = Some(campaign.about.clone());
        self.is_held = false;
        self.order(Order::Load(Box::new(campaign)));
    }

    /// Reads or changes the universe between two ticks, and waits for it. There is no answer
    /// when the host has ended or is stuck.
    pub fn look<R: Send + 'static>(
        &self,
        look: impl FnOnce(&mut Universe) -> R + Send + 'static,
    ) -> Option<R> {
        let (answers, answer) = channel();
        self.order(Order::Look(Box::new(move |universe| {
            let _ = answers.send(look(universe));
        })));
        answer.recv_timeout(LOOK_WAIT).ok()
    }

    /// The seats of the guests who have characters of their own, each with the key of its player.
    /// There is no answer when the host has ended or is stuck.
    pub fn keys(&self) -> Option<Vec<(Seat, SeatKey)>> {
        let (answers, answer) = channel();
        self.order(Order::Keys(answers));
        answer.recv_timeout(LOOK_WAIT).ok()
    }

    /// A host for checks. It has told `words`, and does nothing. What it is asked for comes out at
    /// the other end.
    #[cfg(feature = "probes")]
    pub(crate) fn that_told(words: Vec<Word>) -> (Self, Receiver<Order>) {
        let ((orders, asked), (tells, told)) = (channel(), channel());
        for word in words {
            let _ = tells.send(word);
        }
        let host = Self {
            address: SocketAddr::from(([127, 0, 0, 1], 0)),
            stops: Arc::default(),
            orders,
            words: Mutex::new(told),
            players: Arc::default(),
            answers: Arc::default(),
            is_held: false,
            campaign: None,
            token: None,
            thread: None,
        };
        (host, asked)
    }

    /// What the host has told since the last call.
    pub fn words(&self) -> Vec<Word> {
        let words = self.words.lock().unwrap_or_else(PoisonError::into_inner);
        words.try_iter().collect()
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

/// How the player whose program this is joins the host at `address`. `token` is that of the host
/// ([`OwnHost::token`]).
pub(crate) fn joins<'a>(
    (address, token): (&'a str, Option<u64>),
    spec: &Spec<'a>,
    status: &'a (dyn Fn(String) + Sync),
) -> crate::JoinSpec<'a> {
    crate::JoinSpec {
        host: address,
        name: "player",
        password: match spec.joins {
            Joins::Players { password, .. } => password,
            Joins::Nobody => None,
        },
        conditions: Conditions::default(),
        moves: None,
        sim_blades: false,
        plan_delay: Duration::ZERO,
        trace: None,
        made: None,
        bring: None,
        token,
        remember: false,
        status,
        profiles: spec.profile.into_iter().cloned().collect(),
        bake: None,
        combat_modes: spec.combat_modes.clone(),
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

/// The server of a host that begins in the stage `level`.
pub fn server(level: &Level, joins: &Joins<'_>, seats: u8, credentials: Credentials) -> Server {
    let config = config(joins, seats, credentials);
    Server::new(config, LevelRequest::Stage(level.id()))
}

/// What a server is told of its session.
fn config(joins: &Joins<'_>, seats: u8, credentials: Credentials) -> ServerConfig {
    let password = match joins {
        Joins::Players { password, .. } => *password,
        Joins::Nobody => None,
    };
    ServerConfig {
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
    }
}

/// The socket of a host that nobody has opened yet.
fn listen(spec: &Spec<'_>, seats: u8) -> Result<Netem<Socket>, String> {
    let socket = match spec.joins {
        Joins::Nobody => crate::listen_socket_for((Ipv4Addr::LOCALHOST, 0).into(), false, seats)?,
        Joins::Players {
            address,
            steam,
            relay,
            relay_url,
            ..
        } => {
            let socket = crate::listen_socket_for(address, steam, seats)?;
            match relay {
                true => crate::beside_relay(socket, true, relay_url, seats)?,
                false => socket,
            }
        }
    };
    Ok(Netem::new(socket, spec.conditions))
}

/// A server and the socket on which players join it.
struct Listening {
    server: Server,
    transport: Netem<Socket>,
    /// As [`OwnHost::token`].
    token: Option<u64>,
    added: AddedInterest,
}

/// Where a host begins, for its server.
struct Begins<'a> {
    level: &'a Level,
    request: LevelRequest,
    seats: u8,
    /// The game whose files the level is made of.
    game: Game,
    /// Whether the session has the animations of Jedi Academy.
    has_ja: bool,
    /// Whether the session plays the stance sets that are installed.
    has_stances: bool,
    /// The seats that are kept for their players ([`Campaign::keys`]).
    keys: &'a [(Seat, SeatKey)],
}

impl Begins<'_> {
    /// The server, which lets in players with the same build, game data and mods. It keeps the
    /// players of `lobby`, and a seat for the player whose program this is.
    fn server(
        self,
        discovery: &Discovery,
        (profile, rules): (Option<&LoadedProfile>, &rules::RuleBook),
        spec: &Spec<'_>,
        lobby: Option<OpenNet>,
    ) -> Result<Listening, String> {
        let mut games = vec![self.game];
        if self.has_ja {
            games.push(Game::JediAcademy);
        }
        games.extend(profile.map(|loaded| loaded.profile.game));
        games.sort_unstable();
        games.dedup();
        let (mut data, client_mods) =
            crate::world_data_and_client_mods(discovery, &games, profile, spec.status)?;
        let allows = spec.joins.allow_client_mods(self.level);
        let shown = if allows { client_mods } else { Vec::new() };
        let sets =
            (self.level.anims().stances()).filter(|sets| self.has_stances && !sets.is_empty());
        data.extend(sets.map(|sets| net::handshake::GameFingerprint {
            game: net::wire::STANCE_GAME.to_string(),
            digest: sets.base_digest(),
            groups: Vec::new(),
        }));
        let credentials = solo::credentials_with_rules_and_client_mods("host", data, rules, &shown)
            .with_combat_modes(self.level.combat_modes().mode_versions());
        let config = ServerConfig {
            stances: sets.map_or_else(Vec::new, |sets| sets.base_ids()),
            ..config(&spec.joins, self.seats, credentials)
        };
        let has_ja = self.has_ja;
        // In a stage the player can bring a character. In a campaign the player goes on with the
        // character of the save.
        let is_new = matches!(self.request, LevelRequest::Stage(_));
        let (mut server, transport) = match lobby {
            Some(lobby) => lobby.hand_over(config, self.request, (allows, has_ja))?,
            None => {
                let transport = listen(spec, config.seats)?;
                let server = Server::new(config, self.request);
                let server = server.with_allow_client_mods(allows).with_ja_assets(has_ja);
                (server, transport)
            }
        };
        server.set_pause_rule(self.level.session_rules().pause);
        keep(&mut server, self.keys);
        let token = own_token();
        let until = solo::now().plus(OWN_SEAT_US);
        let seat = SeatKey::of(token).and_then(|key| server.reserve_for_host(key, until, is_new));
        seat.ok_or("no seat is free for the player who hosts")?;
        Ok(Listening {
            server,
            transport,
            token: Some(token),
            added: spec.joins.added_interest(),
        })
    }
}

/// Keeps these seats for their players, who were here before the save was made. A player who is
/// here already has the seat.
fn keep(server: &mut Server, keys: &[(Seat, SeatKey)]) {
    for (seat, key) in keys {
        server.reserve(*seat, *key, FOR_GOOD);
    }
}

/// Whether the guests play characters of their own, whose seats are kept for good.
fn keeps_seats(universe: &Universe) -> bool {
    let first = universe.cell(universe.primary_cell());
    let rules = first.map(|cell| cell.sim().level().session_rules());
    rules.is_some_and(|rules| rules.guests == GuestPlays::Character)
}

/// A token that nobody can guess.
fn own_token() -> u64 {
    let [a, b, c, d, e, f, g, h, ..] = solo::random_key();
    u64::from_le_bytes([a, b, c, d, e, f, g, h]).max(1)
}

/// What the host's thread has of the player's own game.
struct Line {
    stops: Arc<AtomicBool>,
    orders: Receiver<Order>,
    tells: Sender<Word>,
    players: Arc<AtomicU8>,
    answers: Arc<AtomicBool>,
    /// The key of the token of the player's own game. Without one the first player from this
    /// computer is that game.
    key: Option<SeatKey>,
    /// Where the player's own game joins.
    address: SocketAddr,
}

/// Plays until the game stops the host.
fn steps(mut host: UniverseHost, server: &mut Server, transport: &mut Netem<Socket>, game: &Line) {
    // The connection of the player whose program this is.
    let mut own = None;
    let mut recorder = None;
    while !game.stops.load(Ordering::Relaxed) && !host.is_over() {
        let now = solo::now();
        transport.poll(now);
        while let Some(datagram) = Transport::recv(transport) {
            // The first seat has the rights of the host. So the others wait until the player's
            // own game is here, unless a seat is kept for it.
            if game.key.is_none() && own.is_none() && !is_here(datagram.from) {
                continue;
            }
            server.receive(now, datagram.from, &datagram.bytes);
        }
        let there = server.stats().connections;
        own = match game.key {
            Some(key) => server.host_goes_first(now, key, game.address),
            None => own.or_else(|| there.first().map(|first| first.peer)),
        };
        game.players.store(there.len() as u8, Ordering::Relaxed);
        while let Ok(order) = game.orders.try_recv() {
            host = obey(host, server, order, (own, &mut recorder));
        }
        let landed = host.turn(now, server);
        if let Some(recorder) = &mut recorder {
            recorder.follow(landed, now, (&mut host, server));
            while let Some(why) = recorder.poll_trouble() {
                bevy::log::warn!(target: "session", "a recording was not written: {why}");
            }
        }
        game.answers.store(host.answers(), Ordering::Relaxed);
        send(server, transport);
        while server.poll_event().is_some() {}
        while let Some(event) = host.poll_event() {
            let word = match event {
                HostEvent::Notice { seat, notice, .. } => Word::Notice(seat, notice),
                HostEvent::NoModule { module, .. } => Word::NoModule(module),
                event => {
                    bevy::log::warn!(target: "session", ?event, "the host in this program");
                    continue;
                }
            };
            let _ = game.tells.send(word);
        }
        transport.inner().wait(WAIT);
    }
    let (_, landed) = host.stop(solo::now(), server);
    if let Some(recorder) = &mut recorder {
        recorder.note(landed);
    }
    server.shutdown(solo::now());
    send(server, transport);
}

/// Does what the player's own game, whose connection is `own`, asks for.
fn obey(
    mut host: UniverseHost,
    server: &mut Server,
    order: Order,
    (own, recorder): (Option<Peer>, &mut Option<Recorder>),
) -> UniverseHost {
    let now = solo::now();
    match order {
        Order::Hold(holds) => host.hold(now, server, holds),
        Order::Look(look) => {
            let (_, landed) = host.with_universe(now, server, look);
            if let Some(recorder) = recorder {
                // The next recording begins with what the look changed.
                recorder.begin_again();
                recorder.follow(landed, now, (&mut host, server));
            }
        }
        Order::ModCosts(answers) => {
            let (mods, landed) = host.with_universe(now, server, |universe| universe.mod_costs());
            if let Some(recorder) = recorder {
                recorder.follow(landed, now, (&mut host, server));
            }
            if let Some(mods) = mods {
                let _ = answers.send(Look::new(host.tick(), mods, server.mod_traffic()));
            }
        }
        Order::Record(folder) => {
            let (ticks, keeps) = RECORDING;
            match Recorder::start(folder, ticks, keeps) {
                Ok(new) => *recorder = Some(new),
                Err(why) => {
                    bevy::log::warn!(target: "session", "the stage is not recorded: {why}");
                }
            }
        }
        Order::Say(seat, text) => server.notice(seat, &text),
        Order::Copy(copy) => {
            if let Err(why) = server.save_copy(&copy, own) {
                bevy::log::warn!(target: "saves", "no copy for the players: {why}");
            }
        }
        Order::Keys(answers) => {
            let _ = answers.send(server.keys_for_good());
        }
        Order::Installing(request, tick) => {
            host.wait(now, server);
            server.installing(request);
            let _ = tick.send(host.tick());
        }
        Order::Abandon => server.abandon_install(now),
        Order::Load(campaign) => {
            let added = host.added_interest();
            host.stop(now, server);
            let is_outside = campaign.begins_outside();
            let (announced, after) = campaign.first;
            match is_outside {
                true => server.reloaded_outside(now, announced, &after),
                false => server.reloaded(now, announced, &after),
            }
            keep(server, &campaign.keys);
            let cells = Box::new(campaign.cells);
            let keeps = keeps_seats(&campaign.universe);
            let host = UniverseHost::start(now, server, campaign.universe, cells, added);
            return host.keeping_seats(keeps);
        }
    }
    host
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
