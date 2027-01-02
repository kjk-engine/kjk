//! `kjk join`: a player of another process's world (D3's client side).
//! The host is an address, or a Steam ID (`steam:<id>`, or the name of a
//! Steam friend hosting now: `peer`), reached through Steam's relays.
//! Before the app starts, `connect` does the handshake and waits
//! for the host to name its level, so the run loads that stage (a module's
//! plan and scene, or the course); from then a net thread (`net_thread`)
//! pumps the socket and the client's link, so the connection is answered
//! while the stage loads and acks never wait for a frame. In the app, each
//! frame: the client's events (an install: the module planned on a thread
//! with its loading screen, handed to the client, the scene swapped when
//! it loads), the player's command (keyboard and mouse, or a `--moves`
//! script by predicted tick), the client's frame (its clocks, prediction),
//! and what it shows: the host's snapshots, rebuilt, in
//! `PresentedSnapshot`, and its own predictions in `OwnView`. Every
//! snapshot it rebuilt goes into `rebuilt.txt` (epoch, tick, hash), to be
//! compared with the host's `hashes.txt`. In a session with several cells the
//! file has a line for each snapshot of a cell (`cell`, its id, epoch, tick and
//! check), and `net_cells` loads and shows the cells.
//!
//! A connection that times out joins again by itself with its seat's
//! token for `REJOIN` (the host keeps the seat a minute): the player is
//! told, the host names its level again (the one played: handed over at
//! once; another: planned as an install is) and sends a keyframe.
//!
//! A host can also send the player on to another server that has the player's
//! character now, for example after a jump to another star system. The client
//! joins there in the same way, and the player can get another seat.

use std::io::Write as _;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use console::{DumpFacts, RunFolder, States};
use net::io::{PublicAddresses, Socket, Udp};
use net::netem::{Conditions, Netem};
use net::session::cells_msg::CellPlace;
use net::session::{Cause, Client, ClientConfig, ClientEvent, InstallRequest, LevelRequest};
use net::{NetTime, Peer, Transport};
use sim::{CellId, Level, Presented, Seat, Snapshot, TickRate};

use crate::doorways::{self, SeenDoorways, ShutDoorways};
use crate::hatches::Hatch;
use crate::loaded_look::LoadedLook;
use crate::net_cells::NetCells;
use crate::net_thread::{NetThread, Shared, lock};
use crate::own_character::Turn;
use crate::own_host::{Order, RECORDINGS};
use crate::scene::set_primary_scene_commands;
use crate::sim_host::{
    Controls, Driver, Job, Lifecycle, Loading, Look, OwnSeat, OwnView, PlayerInput,
    PresentedSnapshot, Read, SceneSwap, SelectedPower, player_command,
};

/// The port a host listens on unless told otherwise (not JA's).
pub const PORT: u16 = ui::intent::DEFAULT_PORT;
/// How long joining waits for the host to accept and name its level.
const JOIN_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a join by code waits for the host's first answer. The host
/// first hears about the guest from the signaling server, and then both
/// sides open a direct path through their routers.
const CODE_GIVE_UP: Duration = Duration::from_secs(20);
/// How long a join by code waits for the host to accept and name its level.
const CODE_JOIN_TIMEOUT: Duration = Duration::from_secs(25);
/// How long a connection that timed out tries to join again: well inside
/// the host's `RECONNECT_US`, which starts at about the same moment.
const REJOIN: Duration = Duration::from_secs(45);

/// What a joined player's run loads before it starts.
pub enum Begins {
    /// The host's stage.
    Stage(String),
    /// The host's module.
    Module(InstallRequest),
    /// The cell with the player's character, in a session with several cells. The place has
    /// files (`CellPlace::files`).
    Cell(CellId, CellPlace),
}

impl Begins {
    /// `event` as the thing that the run waits for. None when it is another one.
    fn of(event: &ClientEvent) -> Option<Result<Begins, String>> {
        Some(match event {
            ClientEvent::NeedLevel(LevelRequest::Stage(id)) => Ok(Begins::Stage(id.name.clone())),
            ClientEvent::NeedLevel(LevelRequest::Module(announcement)) => {
                Ok(Begins::Module(InstallRequest::of(announcement)))
            }
            ClientEvent::NeedCell {
                cell,
                place,
                urgent: true,
            } => match place.files() {
                Some(_) => Ok(Begins::Cell(*cell, place.clone())),
                None => Err(crate::net_cells::CANNOT_LOAD.to_string()),
            },
            _ => return None,
        })
    }
}

/// A connection that has joined: the client, shared with the net thread
/// that pumps it.
pub struct Joining {
    client: Shared<Client>,
    net: Option<NetThread>,
    host: Peer,
    /// Where the host's world is (the stage the run loaded), and the host's
    /// seat for this player.
    pub begins: Begins,
    /// The cells that the host named before the one in `begins`.
    announced: Vec<ClientEvent>,
    pub seat: Seat,
    /// How many seats the host's world has.
    pub seats: u8,
    /// Whether the host's session plays stance sets (`Welcome::stances`).
    /// The joined player builds its levels with them only then.
    pub stances: bool,
    /// The host's install epoch from `Welcome`.
    pub epoch: u16,
    /// Whether the host allows client-only mods (`Welcome::allow_client_mods`).
    pub allow_client_mods: bool,
    /// Whether the host's session uses Jedi Academy assets (`Welcome::ja_assets`).
    /// When `false`, guests load `AnimTable::stand_in()` and lock Classic KOTOR
    /// even if Jedi Academy is installed locally.
    pub ja_assets: bool,
    /// Session rulebook verified against the host during handshake.
    pub rules: Arc<rules::RuleBook>,
    /// How much longer each module's plan takes here (`--plan-delay`).
    pub plan_delay: Duration,
    /// The character that the player brings along, until the host made it.
    pub brought: Option<crate::own_character::Brought>,
    /// Whether the seat's token is kept for the next start of the game (`seat_tokens`).
    remembers: bool,
    /// The socket's receive buffer, as the OS gave it.
    recv_buffer: Option<usize>,
    /// The host, when it runs inside of this program. It ends with the session.
    pub own_host: Option<crate::own_host::OwnHost>,
}

impl Joining {
    pub(crate) fn now(&self) -> NetTime {
        crate::solo::now()
    }

    /// Whether a host in this program plays the campaign (`campaign_host`).
    fn has_campaign(&self) -> bool {
        (self.own_host.as_ref()).is_some_and(|host| host.about().is_some())
    }

    /// The client, locked from the net thread.
    pub(crate) fn client(&self) -> MutexGuard<'_, Client> {
        lock(&self.client)
    }

    /// Plays the host's session by `rules`. They are the rules of the mods
    /// that the host's session has ([`way_for`]). Call it before the first
    /// level is provided.
    pub fn set_rules(&mut self, rules: Arc<rules::RuleBook>) {
        self.client().set_rules(Arc::clone(&rules));
        self.rules = rules;
    }

    /// Wakes the net thread immediately so outbound packets leave without delay.
    pub(crate) fn wake(&self) {
        if let Some(net) = &self.net {
            net.wake();
        }
    }
}

pub use server_port::files::planned;

/// Logs the digests of the level this machine built for the host's world,
/// as the host logs its own when it installs. When the host refuses the
/// level, the two logs show which data the machines read differently.
pub(crate) fn log_built(level: &Level) {
    info!(
        target: "net",
        level = level.name(),
        data = %level.digest_parts(),
        "built the host's level"
    );
}

/// Moves the datagrams both ways on this thread (the handshake's, before
/// the net thread starts).
fn pump(client: &mut Client, socket: &mut Netem<Socket>) {
    let now = crate::solo::now();
    socket.poll(now);
    while let Some(datagram) = socket.recv() {
        client.receive(datagram.at, datagram.from, &datagram.bytes);
    }
    while let Some((to, bytes)) = client.poll_transmit(now) {
        socket.send(to, &bytes);
    }
    socket.poll(now);
}

/// The address `host` (with `:port`, or the default port) names.
pub fn address(host: &str) -> Result<SocketAddr, String> {
    let with_port = if host
        .rsplit_once(':')
        .is_some_and(|(_, port)| port.parse::<u16>().is_ok())
        && !host.ends_with(']')
    {
        host.to_string()
    } else {
        format!("{host}:{PORT}")
    };
    with_port
        .to_socket_addrs()
        .map_err(|error| format!("{host}: {error}"))?
        .next()
        .ok_or(format!("{host}: no address"))
}

/// Process-wide CLI override for join-code signaling URL (`--relay-url`),
/// falling back to `KJK_RELAY_URL` / `DEFAULT_RELAY_URL`.
#[cfg(feature = "relay")]
static RELAY_OVERRIDE: Mutex<Option<String>> = Mutex::new(None);

/// Sets an optional join-code signaling URL override for upcoming joins.
pub fn configure_relay(url: Option<String>) {
    #[cfg(feature = "relay")]
    {
        let mut slot = RELAY_OVERRIDE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *slot = url;
    }
    #[cfg(not(feature = "relay"))]
    {
        let _ = url;
    }
}

/// The host `host` names: `steam:<id>`, a join code (`code:XXX-XXX` or
/// `XXX-XXX`), an address, or else a Steam friend hosting now by name (any
/// case). Steam is opened only for a name that is no address.
pub fn peer(host: &str) -> Result<Peer, String> {
    if let Some(id) = net::parse_steam(host) {
        return Ok(Peer::Steam(id));
    }
    if let Some(code_id) = net::encode_relay_code(host) {
        return Ok(Peer::Relay(code_id));
    }
    let by_address = address(host);
    #[cfg(feature = "steam")]
    if by_address.is_err()
        && let Some((_, id)) = net::io::steam::hosting_friends()
            .into_iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(host.trim()))
    {
        return Ok(Peer::Steam(id));
    }
    by_address.map(Peer::Addr)
}

/// The socket a player joins `host` from: UDP on any free port for an
/// address, Steam for a Steam ID, or a join-code relay for a room code.
fn socket_for(host: Peer, clock: net::io::Clock) -> Result<Socket, String> {
    match host {
        #[cfg(feature = "steam")]
        Peer::Steam(_) => net::io::Steam::open(clock).map(Socket::steam),
        #[cfg(not(feature = "steam"))]
        Peer::Steam(_) => Err("this build joins by address only (no Steam)".into()),
        #[cfg(feature = "relay")]
        Peer::Relay(id) => {
            let code =
                net::decode_relay_code(id).ok_or_else(|| format!("{host}: invalid join code"))?;
            let url_override = RELAY_OVERRIDE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let config = net::io::RelayConfig::resolve(url_override.as_deref())?;
            net::io::Relay::join(&code, config, clock).map(Socket::relay)
        }
        #[cfg(not(feature = "relay"))]
        Peer::Relay(_) => Err("this build does not include join-code support".into()),
        Peer::Addr(address) => {
            let local: SocketAddr = if address.is_ipv4() {
                "0.0.0.0:0"
            } else {
                "[::]:0"
            }
            .parse()
            .map_err(|_| "an unspecified address".to_string())?;
            Udp::bind(local, clock)
                .map(Socket::udp)
                .map_err(|error| format!("bind {local}: {error}"))
        }
        Peer::Local(_) => Err("not a host".into()),
    }
}

/// Joins the host at `host` with `credentials`, proving `key` if the host
/// asks for a password: the handshake, then the host's welcome and its
/// level. `conditions` shape what this side sends (`KJK_NETEM`).
///
/// A player's game (`remember`) joins with the seat token it kept for this
/// host (`seat_tokens`), so a game started again after a crash gets its own
/// seat back. When the host still hears that seat's player
/// (`Refusal::InUse`) for as long as it takes to time one out, another
/// game on this machine plays it, and this one joins again without the
/// token, as a new player. The token the host gives is kept for the next
/// start.
pub fn connect(
    host: Peer,
    credentials: net::handshake::Credentials,
    key: Option<net::handshake::JoinKey>,
    conditions: Conditions,
    remember: bool,
) -> Result<Joining, String> {
    connect_with_rules(
        host,
        credentials,
        key,
        conditions,
        remember,
        Arc::new(rules::RuleBook::defaults()),
    )
}

/// [`connect`] passing `rules` into the joined client's prediction and rebase worlds.
pub fn connect_with_rules(
    host: Peer,
    credentials: net::handshake::Credentials,
    key: Option<net::handshake::JoinKey>,
    conditions: Conditions,
    remember: bool,
    rules: Arc<rules::RuleBook>,
) -> Result<Joining, String> {
    connect_with_rules_and_client_mods(
        host,
        credentials,
        key,
        conditions,
        remember,
        rules,
        Vec::new(),
    )
}

/// [`connect_with_rules`] carrying this machine's client-only mod IDs so the
/// client reports them on the reliable stream after join and lists them if the
/// host refuses with `Refusal::ClientMods`.
pub fn connect_with_rules_and_client_mods(
    host: Peer,
    credentials: net::handshake::Credentials,
    key: Option<net::handshake::JoinKey>,
    conditions: Conditions,
    remember: bool,
    rules: Arc<rules::RuleBook>,
    client_mods: Vec<String>,
) -> Result<Joining, String> {
    let way = JoinWay {
        rules,
        client_mods,
        ..JoinWay::plain(credentials.games.clone())
    };
    let offer = Offer {
        ways: std::slice::from_ref(&way),
        tried: 0,
    };
    connect_once(host, credentials, key, conditions, remember, offer)
        .map_err(|failed| failure_text(host, failed, &way.client_mods))
}

/// What one join attempt offers the host.
#[derive(Clone, Copy)]
struct Offer<'a> {
    /// Every way to join the host.
    ways: &'a [JoinWay],
    /// The number of the way that this attempt tries.
    tried: usize,
}

impl<'a> Offer<'a> {
    fn way(self) -> &'a JoinWay {
        &self.ways[self.tried]
    }
}

/// One join, with the seat token kept for `host` when there is one.
fn connect_once(
    host: Peer,
    credentials: net::handshake::Credentials,
    key: Option<net::handshake::JoinKey>,
    conditions: Conditions,
    remember: bool,
    offer: Offer<'_>,
) -> Result<Joining, Attempt> {
    // Ephemeral join codes are not persisted in `seats.json` (avoids token
    // collisions on recycled codes and repeated `/join` calls on retry).
    let remember_host = remember && !matches!(host, Peer::Relay(_));
    let kept = if remember_host {
        crate::seat_tokens::recall(&host)
    } else {
        None
    };
    let joined = match kept {
        Some(token) => match with_token(host, token, &credentials, key, conditions, offer) {
            Err(Attempt::Refused(net::handshake::Refusal::InUse)) => {
                info!(target: "net", "the seat's kept token is in use: joining as a new player");
                attempt(host, credentials, key, conditions, offer)
            }
            joined => joined,
        },
        None => attempt(host, credentials, key, conditions, offer),
    };
    let mut joining = joined?;
    joining.remembers = remember_host;
    if remember_host && let Some(token) = joining.client().token() {
        crate::seat_tokens::keep(&host, token);
    }
    Ok(joining)
}

/// What a join that failed says.
fn failure_text(host: Peer, failed: Attempt, client_mods: &[String]) -> String {
    match failed {
        Attempt::Refused(why) => format!(
            "{host}: {}",
            crate::stance_sets::refusal_text_with_client_mods(&why, client_mods)
        ),
        Attempt::Failed(error) => error,
    }
}

/// One way to join a host: the rules, client-only mods and game data of one
/// game's profile, or of no profile.
#[derive(Clone)]
pub struct JoinWay {
    /// The game of the profile. It is `None` for the way without a profile.
    pub game: Option<vfs::Game>,
    pub rules: Arc<rules::RuleBook>,
    pub client_mods: Vec<String>,
    /// The fingerprint of each game on this machine, with the mods of this
    /// way.
    pub data: Vec<net::handshake::GameFingerprint>,
    /// The profile that this way plays.
    pub profile: Option<Arc<crate::profile::LoadedProfile>>,
}

impl JoinWay {
    /// The way without a profile: the default rules and no client-only mods.
    pub fn plain(data: Vec<net::handshake::GameFingerprint>) -> JoinWay {
        JoinWay {
            game: None,
            rules: Arc::new(rules::RuleBook::defaults()),
            client_mods: Vec::new(),
            data,
            profile: None,
        }
    }

    /// The digest of this way's data of the game with the key `game`.
    fn digest(&self, game: &str) -> Option<[u8; 32]> {
        (self.data.iter().find(|data| data.game == game)).map(|data| data.digest)
    }

    /// The digest that another way sends for this way's mods of `game`, in a
    /// session with Jedi Academy (`ja_assets`) or without it.
    fn mods_digest(&self, game: vfs::Game, ja_assets: bool) -> Option<[u8; 32]> {
        let data = (self.data.iter()).find(|data| data.game == game.key())?;
        Some(mods_entry(data, ja_assets, &self.rules, &self.client_mods).digest)
    }

    /// Whether a session with Jedi Academy (`ja_assets`) or without it can
    /// play this way (`LoadedProfile::fits_session`).
    fn fits(&self, ja_assets: bool) -> bool {
        (self.profile.as_deref()).is_none_or(|loaded| loaded.fits_session(ja_assets))
    }
}

/// The mods of one profile, in a session with Jedi Academy or without it.
pub struct ProfileMods {
    pub loaded: Arc<crate::profile::LoadedProfile>,
    /// The fingerprint of the profile's game with these mods. It is `None`
    /// when this machine does not have the game.
    pub data: Option<net::handshake::GameFingerprint>,
    pub client_mods: Vec<String>,
}

impl ProfileMods {
    /// What the guest sends of these mods when it joins with other mods.
    fn entry(&self, ja_assets: bool) -> Option<net::handshake::GameFingerprint> {
        let data = self.data.as_ref()?;
        let entry = mods_entry(data, ja_assets, &self.loaded.rules, &self.client_mods);
        Some(entry)
    }
}

/// What a guest sends of a list of mods beside its own mods
/// (`GameFingerprint::of_mods`). `data` is the fingerprint of the game with
/// the mods.
fn mods_entry(
    data: &net::handshake::GameFingerprint,
    ja_assets: bool,
    rules: &rules::RuleBook,
    client_mods: &[String],
) -> net::handshake::GameFingerprint {
    data.of_mods(
        ja_assets,
        rules.handshake_edition(),
        !client_mods.is_empty(),
    )
}

/// The ways to join a host with `profiles`, and then the way without a
/// profile. `data` has the fingerprint of each game on this machine.
///
/// Each profile comes with its mods as the profile is set. A profile with a
/// mod that needs Jedi Academy has a second list for a session with the
/// other choice about Jedi Academy, because the host makes that choice. The
/// guest does not know the host's game either. Each way therefore also sends
/// what every profile plays with Jedi Academy and without it, when that is
/// not the way's own list. The host can then check the right list, and check
/// it again when its lobby switches.
pub fn join_ways(
    profiles: &[Vec<ProfileMods>],
    data: Vec<net::handshake::GameFingerprint>,
) -> Vec<JoinWay> {
    let mut ways = Vec::new();
    for (of, lists) in profiles.iter().enumerate() {
        for (at, mods) in lists.iter().enumerate() {
            let mut data = data.clone();
            if let Some(new) = &mods.data
                && let Some(old) = data.iter_mut().find(|old| old.game == new.game)
            {
                *old = new.clone();
            }
            for (other, lists) in profiles.iter().enumerate() {
                data.extend([true, false].into_iter().filter_map(|ja_assets| {
                    let plays = |mods: &ProfileMods| mods.loaded.fits_session(ja_assets);
                    let list = lists.iter().position(plays)?;
                    let own = other == of && list == at;
                    lists[list].entry(ja_assets).filter(|_| !own)
                }));
            }
            ways.push(JoinWay {
                game: Some(mods.loaded.profile.game),
                rules: Arc::clone(&mods.loaded.rules),
                client_mods: mods.client_mods.clone(),
                data,
                profile: Some(Arc::clone(&mods.loaded)),
            });
        }
    }
    ways.push(JoinWay::plain(data));
    ways
}

/// The way to try after the host refused the way at `tried` with `refusal`.
/// It is the next way that has the host's rules, the next way without
/// client-only mods, or the next way that has other data of the game that
/// differs, as the refusal asks. It is `None` when no later way can answer
/// the refusal.
pub fn next_way(
    ways: &[JoinWay],
    tried: usize,
    refusal: &net::handshake::Refusal,
) -> Option<usize> {
    use net::handshake::Refusal;
    ways.iter()
        .enumerate()
        .skip(tried + 1)
        .find(|(_, way)| match refusal {
            Refusal::RulesEdition { host, .. } => way.rules.handshake_edition() == *host,
            Refusal::ClientMods { .. } => way.client_mods.is_empty(),
            Refusal::GameData { game, .. } => way.digest(game) != ways[tried].digest(game),
            _ => false,
        })
        .map(|(index, _)| index)
}

/// What the host decided about its session, as a guest learns it when it
/// joins.
#[derive(Debug, Clone, Copy)]
pub struct HostSession {
    /// The game of the host's module. It is `None` on a stage that is no
    /// module, for example the proving ground.
    pub game: Option<vfs::Game>,
    /// `Welcome::ja_assets`.
    pub ja_assets: bool,
    /// `Welcome::allow_client_mods`.
    pub allow_client_mods: bool,
}

/// The way that plays the game of `host`, with Jedi Academy or without it as
/// the host decided.
///
/// It is `accepted`, the way that the host took, when that way fits.
/// Otherwise it is the way of that game's profile that fits, or else the way
/// without a profile. When the host has no game, the guest plays the profile
/// of the way that the host took.
pub fn way_for(ways: &[JoinWay], host: &HostSession, accepted: usize) -> usize {
    let Some(game) = host.game.or_else(|| ways.get(accepted)?.game) else {
        return accepted;
    };
    let plays = |way: &JoinWay| way.game == Some(game);
    let fits = |way: &JoinWay| plays(way) && way.fits(host.ja_assets);
    if ways.get(accepted).is_some_and(fits) {
        return accepted;
    }
    ways.iter()
        .position(fits)
        .or_else(|| ways.iter().position(plays))
        .or_else(|| ways.iter().position(|way| way.game.is_none()))
        .unwrap_or(accepted)
}

/// Whether `host` agrees with the mods of the way at `playing`, when it took
/// the way at `accepted`.
///
/// The way at `accepted` can send the list of mods for the host's session
/// beside its own mods. The host then compared that list, so `playing` must
/// be that list. Otherwise the host compared the way's own mods. `playing`
/// must then have the same files of the host's game and the same rules. In
/// both cases it can have client-only mods only when the host allows them.
/// The files and the client-only mods of another game never count.
pub fn checked(ways: &[JoinWay], playing: usize, host: &HostSession, accepted: usize) -> bool {
    let (Some(playing), Some(accepted)) = (ways.get(playing), ways.get(accepted)) else {
        return false;
    };
    let allowed = host.allow_client_mods || playing.client_mods.is_empty();
    if !allowed || !playing.fits(host.ja_assets) {
        return false;
    }
    if let Some(game) = host.game {
        let name = net::handshake::GameFingerprint::mods_name(game.key(), host.ja_assets);
        if let Some(compared) = accepted.digest(&name) {
            return playing.mods_digest(game, host.ja_assets) == Some(compared);
        }
        if playing.digest(game.key()) != accepted.digest(game.key()) {
            return false;
        }
    }
    playing.rules.handshake_edition() == accepted.rules.handshake_edition()
}

/// The client-only mods that the guest plays in the session that `lobby` is
/// set to, when the host took the way at `accepted`. It is `None` while the
/// host is choosing a save, because the lobby then has no game.
pub fn lobby_client_mods<'a>(
    ways: &'a [JoinWay],
    lobby: &session::lobby::Lobby,
    accepted: usize,
) -> Option<&'a [String]> {
    let host = HostSession {
        game: Some(crate::lobby_host::install_of(lobby.summary.as_ref()?.game)),
        ja_assets: lobby.ja_assets,
        allow_client_mods: lobby.allow_client_mods,
    };
    let way = ways.get(way_for(ways, &host, accepted))?;
    Some(&way.client_mods)
}

/// Joins `host` with the first of `ways`. When the host refuses a way for
/// its rules or its client-only mods, the join tries the way that
/// [`next_way`] names. It answers the joining and the index of the way that
/// the host took. `credentials` makes the credentials of a way.
pub fn connect_with_ways(
    host: Peer,
    ways: &[JoinWay],
    credentials: &dyn Fn(&JoinWay) -> net::handshake::Credentials,
    key: Option<net::handshake::JoinKey>,
    conditions: Conditions,
    remember: bool,
) -> Result<(Joining, usize), String> {
    let mut tried = 0;
    loop {
        let way = ways
            .get(tried)
            .ok_or_else(|| "there is no way to join".to_string())?;
        let offer = Offer { ways, tried };
        let failed = match connect_once(host, credentials(way), key, conditions, remember, offer) {
            Ok(joining) => return Ok((joining, tried)),
            Err(failed) => failed,
        };
        let next = match &failed {
            Attempt::Refused(refusal) => next_way(ways, tried, refusal),
            Attempt::Failed(_) => None,
        };
        match next {
            Some(next) => {
                info!(target: "net", "the host refused the rules or mods of one profile: trying the next one");
                tried = next;
            }
            None => return Err(failure_text(host, failed, &way.client_mods)),
        }
    }
}

/// Join attempts with the kept `token`. While the host answers that the
/// token's seat is in use, they go on until the host would have timed out
/// a player gone quiet (`link::TIMEOUT_US`): a game started again at once
/// after a crash asks before the host has noticed the crash.
fn with_token(
    host: Peer,
    token: u64,
    credentials: &net::handshake::Credentials,
    key: Option<net::handshake::JoinKey>,
    conditions: Conditions,
    offer: Offer<'_>,
) -> Result<Joining, Attempt> {
    let started = Instant::now();
    let patience = Duration::from_micros(net::link::TIMEOUT_US);
    let pause = Duration::from_micros(net::handshake::RETRY_US);
    loop {
        let credentials = net::handshake::Credentials {
            reconnect: Some(token),
            ..credentials.clone()
        };
        match attempt(host, credentials, key, conditions, offer) {
            Err(Attempt::Refused(net::handshake::Refusal::InUse))
                if started.elapsed() < patience =>
            {
                std::thread::sleep(pause);
            }
            joined => return joined,
        }
    }
}

/// Why one join attempt did not join: the host refused it, or something
/// else went wrong (the socket, no answer).
enum Attempt {
    Refused(net::handshake::Refusal),
    Failed(String),
}

impl From<String> for Attempt {
    fn from(error: String) -> Self {
        Self::Failed(error)
    }
}

/// One join attempt (`connect`). The guest's lobby, if the host had one,
/// ends with it (`lobby_guest`).
fn attempt(
    host: Peer,
    credentials: net::handshake::Credentials,
    key: Option<net::handshake::JoinKey>,
    conditions: Conditions,
    offer: Offer<'_>,
) -> Result<Joining, Attempt> {
    let joined = attempt_through_lobby(host, credentials, key, conditions, offer);
    crate::lobby_guest::ended();
    joined
}

/// One join attempt, through the host's co-op lobby when it has one.
fn attempt_through_lobby(
    host: Peer,
    credentials: net::handshake::Credentials,
    key: Option<net::handshake::JoinKey>,
    conditions: Conditions,
    offer: Offer<'_>,
) -> Result<Joining, Attempt> {
    let way = offer.way();
    let clock = crate::solo::clock();
    let socket = socket_for(host, clock.clone())?;
    // The wait starts once the socket is open: a join by code first talks
    // to the signaling server, and that time is not the host's to answer.
    let started = Instant::now();
    let (give_up, join_timeout) = patience(host);
    let nonce = u64::from_le_bytes(crate::solo::random_key()[..8].try_into().unwrap_or([7; 8]));
    let mut client = Client::connect(
        credentials,
        host,
        nonce,
        crate::solo::now(),
        ClientConfig {
            link: net::link::Config::default(),
            audit: crate::solo::net_audit_enabled(),
            keep: true,
            rejoin_us: REJOIN.as_micros() as u64,
            key,
            nonce_key: crate::solo::random_key(),
            // Rewinds beside the frames, and not from every snapshot
            // while this seat's body agrees (issue 229).
            rebase_on: net::session::client::RebaseOn::Thread,
            rebase_every_us: net::session::client::REBASE_EVERY_US,
            rebuild_beside: true,
            rules: Arc::clone(&way.rules),
            client_mod_names: way.client_mods.clone(),
            give_up_us: give_up.as_micros() as u64,
            cell_scenes: true,
            ..ClientConfig::default()
        },
    )
    .map_err(|error| format!("the join request: {error}"))?;
    let mut socket = Netem::new(socket, conditions);
    let (mut seat, mut seats, mut stances, mut epoch, mut allow_client_mods, mut ja_assets) =
        (Seat(0), 1, false, 0, true, true);
    // In a host's co-op lobby the join waits for the host to start the
    // game, for as long as the connection lasts: the timeout covers the
    // handshake only.
    let mut in_lobby = false;
    let mut announced = Vec::new();
    let result = loop {
        if !in_lobby && started.elapsed() >= join_timeout {
            break None;
        }
        if in_lobby && let Some(left) = send_chosen(&mut client) {
            pump(&mut client, &mut socket);
            break Some(Err(left));
        }
        pump(&mut client, &mut socket);
        let mut done = None;
        while let Some(event) = client.poll_event() {
            if let Some(begins) = Begins::of(&event) {
                let begins = begins?;
                let recv_buffer = socket.inner().recv_buffer();
                // Another server than the one asked can have the player's character.
                let host = client.server();
                let client = Arc::new(Mutex::new(client));
                let net = NetThread::spawn(socket, client.clone(), clock)
                    .map_err(|error| format!("the net thread: {error}"))?;
                return Ok(Joining {
                    client,
                    net: Some(net),
                    host,
                    begins,
                    announced,
                    seat,
                    seats,
                    stances,
                    epoch,
                    allow_client_mods,
                    ja_assets,
                    brought: None,
                    rules: Arc::clone(&way.rules),
                    plan_delay: Duration::ZERO,
                    remembers: false,
                    recv_buffer,
                    own_host: None,
                });
            }
            match event {
                ClientEvent::NeedCell { .. } => announced.push(event),
                ClientEvent::LobbyState { slot, lobby } => {
                    in_lobby = true;
                    // The host may have taken the mods of another game, and
                    // it may have switched the lobby since.
                    if let Some(mods) = lobby_client_mods(offer.ways, &lobby, offer.tried) {
                        client.set_client_mods(mods);
                    }
                    crate::lobby_guest::received(slot, *lobby);
                }
                ClientEvent::Starting => {
                    info!(target: "net", "the host started the game");
                    crate::lobby_guest::starting();
                }
                ClientEvent::Closed(reason) => {
                    done = Some(Err(Attempt::Failed(reason)));
                    break;
                }
                ClientEvent::Welcome(welcome) => {
                    seat = welcome.seat;
                    seats = welcome.seats;
                    stances = welcome.stances;
                    epoch = welcome.epoch;
                    allow_client_mods = welcome.allow_client_mods;
                    ja_assets = welcome.ja_assets;
                    let collision =
                        session::Collision::from_code(welcome.collision).ok_or_else(|| {
                            "the host builds its levels with a collision this build does not know"
                                .to_string()
                        })?;
                    session::set_collision(collision);
                }
                ClientEvent::Ended(net::handshake::Refusal::Timeout) => {
                    let unreachable = socket
                        .inner()
                        .udp_end()
                        .is_some_and(|udp| udp.stats().errors > 0);
                    let addresses = socket.inner().relay_public_addresses();
                    return Err(no_answer(host, client.heard_host(), unreachable, addresses).into());
                }
                ClientEvent::Ended(why) => return Err(Attempt::Refused(why)),
                _ => {}
            }
        }
        if let Some(done) = done {
            break Some(done);
        }
        socket.inner().wait(Duration::from_millis(5));
    };
    result.unwrap_or_else(|| {
        Err(if client.heard_host() {
            format!(
                "{host}: The host answered, but did not send its level within {} seconds. Try joining again.",
                join_timeout.as_secs()
            )
        } else {
            no_answer(host, false, false, socket.inner().relay_public_addresses())
        }
        .into())
    })
}

/// How long a join to `host` waits for the host's first answer, and for the
/// host to accept and name its level. A join by code waits longer than one
/// by address or through Steam.
fn patience(host: Peer) -> (Duration, Duration) {
    match host {
        Peer::Relay(_) => (CODE_GIVE_UP, CODE_JOIN_TIMEOUT),
        Peer::Addr(_) | Peer::Local(_) | Peer::Steam(_) => (
            Duration::from_micros(net::handshake::GIVE_UP_US),
            JOIN_TIMEOUT,
        ),
    }
}

/// Sends what the player chose in the host's co-op lobby
/// (`lobby_guest::chosen`). When the player left, the host is told, and
/// the join ends quietly (`lobby_guest::LEFT`).
fn send_chosen(client: &mut Client) -> Option<Attempt> {
    use crate::lobby_guest::Chosen;
    for chosen in crate::lobby_guest::chosen() {
        match chosen {
            Chosen::Pick { pick, swap } => client.choose(pick, swap),
            Chosen::Ready(on) => client.ready(on),
            Chosen::Leave => {
                client.leave(crate::solo::now(), net::handshake::Refusal::Left);
                return Some(Attempt::Failed(crate::lobby_guest::LEFT.to_string()));
            }
        }
    }
    None
}

/// What a player is told when the host did not answer its join in time
/// (issue 340): by what came back. `heard`: the host answered at least
/// once. `unreachable`: the host's machine said that nothing takes that
/// port (Windows reports it on the next receive). `addresses`: for a join
/// code, which ends got a public address from STUN.
fn no_answer(
    host: Peer,
    heard: bool,
    unreachable: bool,
    addresses: Option<PublicAddresses>,
) -> String {
    let seconds = patience(host).0.as_secs();
    let port = match host {
        Peer::Addr(address) => address.port(),
        Peer::Local(_) | Peer::Steam(_) | Peer::Relay(_) => PORT,
    };
    let advice = match host {
        _ if heard => format!(
            "The host answered, but did not let this player in within {seconds} seconds. Try joining again."
        ),
        _ if unreachable => format!(
            "The host's computer answered that no game is hosting on port {port}. Check that the host has started hosting and that the port is right."
        ),
        Peer::Steam(_) => format!(
            "The host did not answer through Steam within {seconds} seconds. Check that the host has finished loading and is still hosting."
        ),
        Peer::Relay(_) if addresses.is_some_and(|a| !a.here) => format!(
            "Could not reach the host within {seconds} seconds. This computer did not get its public address from the STUN servers, so the host had no address to reach it on. A firewall that blocks UDP, or a network without internet access, can cause this. Try another network, or join by the host's IP address."
        ),
        Peer::Relay(_) if addresses.is_some_and(|a| !a.host) => format!(
            "Could not reach the host within {seconds} seconds. The host's computer did not get its public address from the STUN servers when it opened the room, so only players on the host's own network can join with this code. The host can leave the lobby and host again, or give out an IP address instead."
        ),
        Peer::Relay(_) => format!(
            "Could not reach the host within {seconds} seconds. Check that the join code is right and that the host is still in the lobby. Some routers and firewalls block the direct connection that join codes use (a strict or symmetric NAT). If that happens, join by the host's IP address instead."
        ),
        Peer::Addr(_) | Peer::Local(_) => format!(
            "The host did not answer within {seconds} seconds. Check that this is the host's address and that the host has finished loading. The host's firewall must let kjk receive UDP on port {port}. Windows usually treats a VPN network, such as Radmin VPN or Hamachi, as a public network, so the host must allow kjk on public networks too."
        ),
    };
    format!("{host}: {advice}")
}

/// The joined player's state in the app.
#[derive(Resource)]
pub(crate) struct Joined {
    pub(crate) joining: Joining,
    /// The level the client plays in now (the stage's, then each install's, or
    /// that of the cell with the player's character).
    pub(crate) level: Level,
    driver: Driver,
    look: Look,
    /// What the look of a world that comes into play still waits for.
    pub(crate) loaded_look: LoadedLook,
    controls: Controls,
    pub(crate) lifecycle: Option<Lifecycle>,
    job: Option<Job>,
    /// The cells of a session with several.
    pub(crate) cells: NetCells,
    pub(crate) generation: u32,
    pub(crate) session_generation: u32,
    welcome_epoch: u16,
    /// The level is still to be handed over (the stage finished loading).
    provide: bool,
    rebuilt: Option<std::io::BufWriter<std::fs::File>>,
    folder: std::path::PathBuf,
    ended: Option<String>,
    /// True after `ClientEvent::Rejoining` until `Welcome` or `Ended`.
    pub(crate) rejoining: bool,
    /// The host sent this player to another server, whose welcome has not come yet.
    moving: bool,
    left: bool,
    frames: u64,
    /// The last frame's report, written to `net.json` at the end with the
    /// net feel's samples.
    facts: serde_json::Value,
    feel: crate::net_feel::Feel,
    logged_component_desyncs: usize,
    #[cfg(feature = "steam")]
    steam_info: Option<(Instant, Option<net::io::SteamLinkInfo>)>,
}

/// A joined player's session is under way (its systems run).
pub(crate) fn joined(joined: Option<Res<Joined>>) -> bool {
    joined.is_some()
}

/// Puts the joined player's resources into `app` (`sim_host` hands over a
/// `Net::Join` run here; its systems are `sim_host`'s plugin's).
pub fn install(
    app: &mut World,
    mut joining: Joining,
    level: Level,
    start: Snapshot,
    driver: Driver,
    lifecycle: Option<Lifecycle>,
) {
    let folder = app.resource::<RunFolder>().0.clone();
    let rebuilt = crate::solo::net_audit_enabled()
        .then(|| std::fs::File::create(folder.join("rebuilt.txt")).ok())
        .flatten()
        .map(std::io::BufWriter::new);
    if let Some(host) = joining
        .own_host
        .as_ref()
        .filter(|own| own.about().is_none())
    {
        host.order(Order::Record(folder.join(RECORDINGS)));
    }
    app.insert_resource(crate::sim_host::LiveRules(joining.client().rules()));
    // Until the host's snapshots come, the stage's own start is shown.
    let first = Presented::new(start);
    let mut states = States::default();
    states.0.insert("world".into(), true);
    states.0.insert("loading".into(), false);
    let seat = joining.seat;
    app.insert_resource(crate::profile::ActiveRules(Arc::clone(&joining.rules)));
    if let Some(mut mod_notices) = app.get_resource_mut::<crate::view_mods::IncomingModNotices>() {
        mod_notices.set_epoch(joining.epoch);
    }
    if let Some(mut logs) = app.get_resource_mut::<crate::message_log::IncomingModCombatLogs>() {
        logs.0.clear();
    }
    if let Some(mut floaties) =
        app.get_resource_mut::<crate::floaty_view::IncomingModFloatingFeedback>()
    {
        floaties.0.clear();
    }
    if let Some(mut latch) = app.get_resource_mut::<crate::combat_modes::StealthToggleLatch>() {
        latch.reset();
    }
    app.insert_resource(crate::sim_host::AuthoritySnapshot(
        first.current_shared().clone(),
    ));
    app.insert_resource(PresentedSnapshot(
        first.clone(),
        vec![first.current_shared().clone()],
    ));
    app.insert_resource(OwnView {
        presented: first,
        fresh: Vec::new(),
        correction: [0.0; 3],
        followed: None,
        contacts: None,
        place: None,
        has_flights: has_flights(&level, lifecycle.as_ref()),
        ports: Arc::default(),
        others: Vec::new(),
        moved: None,
        walkers: None,
    });
    app.insert_resource(OwnSeat(seat));
    if joining.has_campaign() {
        // This player can save and load, because the campaign runs in this program.
        app.insert_resource(crate::sim_host::WorldHere { alone: true });
    }
    app.init_resource::<SelectedPower>();
    app.insert_resource(SceneSwap {
        generation: 0,
        session_generation: 1,
        cell_rev: 0,
        body: None,
        level: level.clone(),
        scene: false,
        resolver: (lifecycle.as_ref()).and_then(|own| own.files_of(&level)),
        step: None,
    });
    app.get_resource_or_insert_with(States::default)
        .0
        .extend(states.0);
    app.insert_resource(waiting_screen(&level, lifecycle.as_ref()));
    let initial_epoch = joining.epoch;
    let mut cells = NetCells::of(lifecycle.as_ref());
    for event in joining.announced.drain(..) {
        cells.hear(&event);
    }
    let begins_in_cell = match &joining.begins {
        // The run has loaded the area that this space or this ship is like. The cell itself
        // comes next.
        Begins::Cell(cell, place @ (CellPlace::Space { .. } | CellPlace::Inside { .. })) => {
            cells.remember(&level);
            cells.hear(&ClientEvent::NeedCell {
                cell: *cell,
                place: place.clone(),
                urgent: true,
            });
            true
        }
        Begins::Cell(cell, place) => {
            cells.begin_in(*cell, place.clone(), level.clone());
            true
        }
        Begins::Stage(_) | Begins::Module(_) => false,
    };
    app.insert_resource(Joined {
        joining,
        level,
        driver,
        look: Look {
            pitch: 0.0,
            yaw: 0.0,
        },
        loaded_look: LoadedLook::joined(),
        controls: Controls::default(),
        lifecycle,
        job: None,
        cells,
        generation: 0,
        session_generation: 1,
        welcome_epoch: initial_epoch,
        provide: !begins_in_cell,
        rebuilt,
        folder,
        ended: None,
        rejoining: false,
        moving: false,
        left: false,
        frames: 0,
        facts: serde_json::Value::Null,
        feel: crate::net_feel::Feel::default(),
        logged_component_desyncs: 0,
        #[cfg(feature = "steam")]
        steam_info: None,
    });
}

/// Whether ships can fly from the areas of the game into space. They can in the space stage, and
/// in a world whose areas were planned for flights.
fn has_flights(level: &Level, lifecycle: Option<&Lifecycle>) -> bool {
    crate::own_host::has_travel(level.name())
        || lifecycle.is_some_and(|lifecycle| lifecycle.installer.is_in_space())
}

/// The loading screen a player sees from joining until the host's world
/// comes (the first keyframe rebuilt, `ClientEvent::Playing`), with the
/// module's own image where the level is a module. Before, the world was
/// drawn meanwhile from the stage's start, which never stepped, for as long
/// as the keyframe took. Headless that showed a black screen, and the
/// Discord report of 2026-11-11 (over Radmin VPN) saw characters in their
/// bind pose (a T-pose). The screen shows no hint. The hints' counters are
/// part of the host's world, which the guest has not got yet, and the host's
/// own screen advances them.
fn waiting_screen(level: &Level, lifecycle: Option<&Lifecycle>) -> Loading {
    let module = level
        .module()
        .map_or(String::new(), |module| module.name.clone());
    let screen = lifecycle
        .filter(|_| !module.is_empty())
        .map(|lifecycle| lifecycle.installer.loading_screen(&module, None));
    Loading {
        title: Some(WAITING_FOR_HOST.to_string()),
        progress: 1.0,
        screen: true,
        ..Loading::of_module(module, screen, 0)
    }
}

impl Joined {
    /// Whether a host in this program plays the campaign (`campaign_host`).
    pub(crate) fn has_campaign(&self) -> bool {
        self.joining.has_campaign()
    }

    /// Whether nobody else plays with the host in this program. There is no answer when the player
    /// is in the session of another program, also after a jump to its server.
    pub(crate) fn hosts_alone(&self) -> Option<bool> {
        (self.joining.own_host.as_ref())
            .filter(|own| self.joining.host == Peer::Addr(own.address()))
            .map(crate::own_host::OwnHost::is_alone)
    }

    /// The host in this program, when it plays a campaign.
    pub(crate) fn campaign(&mut self) -> Option<&mut crate::own_host::OwnHost> {
        let host = self.joining.own_host.as_mut();
        host.filter(|host| host.about().is_some())
    }

    /// Whether the player has a character in an area that is there.
    pub(crate) fn is_playing(&self) -> bool {
        self.generation > 0 && self.job.is_none() && self.ended.is_none() && !self.rejoining
    }

    /// Whether a player drives the character, and no script.
    pub(crate) fn has_player(&self) -> bool {
        matches!(self.driver, Driver::Player(None))
    }

    /// Live network facts, the frames around the crossings and the `feel`
    /// samples, for bug reports (`report::make`) and for the run's `net.json`.
    pub fn live_net_json(&mut self) -> serde_json::Value {
        let mut report = self.facts.clone();
        report["crossings"] = serde_json::json!(self.cells.crossings());
        report["feel"] = self.feel.report();
        report
    }

    /// Ends the session from this side. The host is told that the player left,
    /// and the player reads `why`. Does nothing when the session ended before.
    pub(crate) fn end(&mut self, why: String, told: Option<&mut crate::loot::Told>) {
        if self.ended.is_some() {
            return;
        }
        error!(target: "net", "{why}");
        if let Some(told) = told {
            told.0.push(format!("Session ended: {why}."));
        }
        let now = self.joining.now();
        let left = net::handshake::Refusal::Left;
        self.joining.client().leave(now, left);
        self.ended = Some(why);
    }

    /// Non-blocking snapshot of client network counters for `net_graph`.
    pub(crate) fn graph_sample(&self) -> Option<crate::net_graph::NetGraphSample> {
        let client = self.joining.client.try_lock().ok()?;
        let link = client.link_stats()?;
        let stats = client.stats();
        let clock = client.clock();
        let path = match self.joining.host {
            Peer::Steam(_) => "Steam P2P",
            Peer::Relay(_) => "UDP P2P (Code)",
            Peer::Addr(_) => "UDP Direct",
            Peer::Local(_) => "Loopback",
        };
        Some(crate::net_graph::NetGraphSample {
            rtt_ms: link.rtt_us as f64 / 1000.0,
            jitter_ms: link.jitter_us as f64 / 1000.0,
            loss_pct: link.loss_ppm as f64 / 10_000.0,
            bytes_down: link.bytes_received,
            bytes_up: link.bytes_sent,
            snaps: stats.rebuilt,
            rewinds: stats.rewinds,
            lead_ticks: clock.map_or(0.0, |c| c.lead),
            delay_ticks: clock.map_or(0.0, |c| c.delay),
            path,
        })
    }
}

/// The loading screen's line while a joined player waits for the host's
/// world.
const WAITING_FOR_HOST: &str = "Waiting for the host";

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn advance(
    input: PlayerInput,
    mut joined: ResMut<Joined>,
    (mut presented, mut authority, mut crew, cockpit): (
        ResMut<PresentedSnapshot>,
        ResMut<crate::sim_host::AuthoritySnapshot>,
        ResMut<crate::ship_inside::Crew>,
        Option<Res<crate::vehicle_use::Cockpit>>,
    ),
    (mut own, mut doorways, mut hatch, mut shut): (
        ResMut<OwnView>,
        ResMut<SeenDoorways>,
        ResMut<Hatch>,
        ResMut<ShutDoorways>,
    ),
    mut facts: ResMut<DumpFacts>,
    (mut loading, mut states, mut swap, mut commands, mut selected, mut replies): (
        ResMut<Loading>,
        ResMut<States>,
        ResMut<SceneSwap>,
        Commands,
        ResMut<SelectedPower>,
        Option<ResMut<crate::dialogue_view::ReplyInput>>,
    ),
    (mut autopilot, camera_aim, bar_use, picture): (
        Option<ResMut<crate::target_view::Autopilot>>,
        Res<crate::sim_host::CameraAim>,
        Option<Res<crate::hud_api::BarUse>>,
        Option<Res<crate::lifecycle_view::Picture>>,
    ),
    (
        mut outgoing,
        mut told,
        mut shown,
        (
            mut heard,
            mut exploded,
            mut mod_notices,
            mut mod_look_steer,
            ui_open,
            camera_taken,
            watching,
            mut host_rig,
        ),
        mut copies,
    ): (
        Option<ResMut<crate::loot::Outgoing>>,
        Option<ResMut<crate::loot::Told>>,
        Option<ResMut<crate::script_screens::Shown>>,
        (
            Option<ResMut<crate::ambience::Heard>>,
            Option<ResMut<crate::made::Exploded>>,
            Option<ResMut<crate::view_mods::IncomingModNotices>>,
            Option<ResMut<crate::view_mods::ModLookSteer>>,
            Option<Res<crate::ui_view::UiOpen>>,
            Option<Res<crate::play_view::CameraTaken>>,
            Option<Res<crate::dialogue_view::Watching>>,
            Option<ResMut<crate::combat_modes::HostCameraRig>>,
        ),
        Option<ResMut<crate::save_view::Received>>,
    ),
    (
        time,
        waited,
        frozen,
        mut talk_again,
        mut mod_logs,
        mut mod_floaties,
        mut stealth_latch,
        mut ui,
    ): (
        Res<Time<Real>>,
        Option<ResMut<crate::sim_host::Waited>>,
        Option<ResMut<crate::sim_host::Frozen>>,
        Option<ResMut<crate::dialogue_view::SendTalkOptions>>,
        Option<ResMut<crate::message_log::IncomingModCombatLogs>>,
        Option<ResMut<crate::floaty_view::IncomingModFloatingFeedback>>,
        Option<ResMut<crate::combat_modes::StealthToggleLatch>>,
        Option<ResMut<crate::ui_view::Ui>>,
    ),
) {
    let joined = &mut *joined;
    joined.frames += 1;
    let now = joined.joining.now();
    // The host is told this player loaded an install only once the new
    // area can be drawn whole here (`lifecycle_view::Picture`, issue 410):
    // its world waits for that as for any player still loading.
    let unseen = picture
        .as_deref()
        .is_some_and(|picture| picture.holds(loading.committed));
    let mut woke = false;
    // The player's own character, once the host's world is here.
    let seat = joined.joining.seat;
    let turn = (joined.joining.brought.as_mut())
        .filter(|_| joined.generation > 0)
        .map_or(Turn::Wait, |own| {
            own.turn(&authority.0, seat, Instant::now())
        });
    if matches!(turn, Turn::Made | Turn::Refused) {
        joined.joining.brought = None;
        info!(target: "net", made = turn == Turn::Made, "the player's own character");
    }
    if let (Turn::Refused, Some(told)) = (&turn, told.as_deref_mut()) {
        told.0.push(crate::own_character::REFUSED.into());
    }
    let events: Vec<ClientEvent> = {
        let mut client = joined.joining.client();
        client.hold_loaded(unseen);
        if let Turn::Ask(action) = turn {
            client.act(action);
            woke = true;
        }
        if let Some(outgoing) = outgoing.as_deref_mut() {
            for action in outgoing.0.drain(..) {
                client.act(action);
                woke = true;
            }
        }
        if joined.provide {
            joined.provide = false;
            log_built(&joined.level);
            client.provide_level(now, Ok(joined.level.clone()));
            woke = true;
        }
        std::iter::from_fn(|| client.poll_event()).collect()
    };
    if woke {
        joined.joining.wake();
    }
    for event in events {
        joined.cells.hear(&event);
        match event {
            ClientEvent::Installing(request) => {
                info!(
                    target: "net",
                    module = %request.module,
                    seats = request.seats,
                    players = request.players,
                    "the host installs"
                );
                if let Some(lifecycle) = &joined.lifecycle {
                    joined.job = Some(Job::spawn(
                        lifecycle.installer.clone(),
                        planned(&request),
                        None,
                        lifecycle.body.is_some(),
                        joined.joining.plan_delay,
                        &mut loading,
                    ));
                } else {
                    joined
                        .joining
                        .client()
                        .provide_level(now, Err("this run plans no modules".into()));
                }
            }
            ClientEvent::Notice(text) => {
                if let Some(told) = told.as_deref_mut() {
                    told.0.push(text);
                }
            }
            // A server without the game has no words, so this game finds them.
            ClientEvent::Told(notice) => {
                if let Some(told) = told.as_deref_mut() {
                    told.0.push(crate::loot::words(&notice, ui.as_deref_mut()));
                }
            }
            ClientEvent::Screen(screen) => {
                if let Some(shown) = shown.as_deref_mut() {
                    shown.0.push(screen);
                }
            }
            ClientEvent::Sound(sound) => {
                if let Some(heard) = heard.as_deref_mut() {
                    heard.0.push(sound);
                }
            }
            ClientEvent::Explosion(explosion) => {
                if let Some(exploded) = exploded.as_deref_mut() {
                    exploded.0.push(explosion);
                }
            }
            ClientEvent::ModNotices {
                tick,
                epoch,
                notices,
            } => {
                let at_ms = own.presented.current().time_ms;
                for notice in &notices {
                    match notice.tag {
                        sim::hooks::MOD_NOTICE_TAG_COMBAT_LOG => {
                            if let Some(entry) = crate::message_log::decode_mod_combat_log_notice(
                                notice.mod_index,
                                at_ms,
                                &notice.payload,
                            ) && let Some(logs) = mod_logs.as_deref_mut()
                            {
                                logs.0.push(entry);
                            }
                        }
                        sim::hooks::MOD_NOTICE_TAG_FLOATING_FEEDBACK => {
                            if let Some(entry) =
                                crate::floaty_view::decode_mod_floating_feedback_notice(
                                    notice.mod_index,
                                    at_ms,
                                    &notice.payload,
                                )
                                && let Some(floaties) = mod_floaties.as_deref_mut()
                            {
                                floaties.0.push(entry);
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(mod_notices) = mod_notices.as_deref_mut() {
                    mod_notices.push_batch(crate::view_mods::ModNoticeBatch {
                        tick,
                        epoch,
                        notices,
                    });
                }
            }
            ClientEvent::Contacts(contacts) => own.contacts = Some(contacts),
            // The host saved (I30 P17): its copy kept among this player's
            // saves.
            ClientEvent::SaveCopy(copy) => {
                let kept = crate::save_view::folder()
                    .ok_or_else(|| "no folder for saves here".to_string())
                    .and_then(|root| {
                        saves::copies::receive(&root, &copy, crate::build_stamp().git_sha)
                    });
                match &kept {
                    Ok(id) => info!(target: "saves", id, bytes = copy.len(), "copy kept"),
                    Err(why) => warn!(target: "saves", "copy refused: {why}"),
                }
                if let Some(copies) = copies.as_deref_mut() {
                    copies.0.push(kept);
                }
            }
            ClientEvent::Installed { epoch, agreed } => {
                info!(target: "net", epoch, agreed, "installed");
                own.forget_contacts(epoch);
                if let Some(mod_notices) = mod_notices.as_deref_mut() {
                    mod_notices.set_epoch(epoch);
                }
            }
            ClientEvent::Playing { tick } if joined.generation == 0 => {
                // The host's world, from here: the view starts over in it,
                // in the same scene.
                info!(target: "net", tick, "playing");
                joined.generation = 1;
                if let Some(again) = talk_again.as_deref_mut() {
                    again.0 = true;
                }
                if joined.job.is_none() {
                    loading.committed = Some(Instant::now());
                }
                // The scene stays, so the game's files stay too. Without them the parts of ships
                // would have no models, and engines no sounds.
                *swap = SceneSwap {
                    generation: 1,
                    session_generation: joined.session_generation,
                    cell_rev: swap.cell_rev,
                    body: None,
                    level: joined.level.clone(),
                    scene: false,
                    resolver: swap.resolver.take(),
                    step: None,
                };
            }
            ClientEvent::Rejoining { .. } => {
                joined.rejoining = true;
                warn!(target: "net", "the connection to the host timed out: joining again");
                if let Some(told) = told.as_deref_mut() {
                    told.0
                        .push("Connection to the host lost. Joining again...".into());
                }
            }
            ClientEvent::Moved { to, .. } => {
                joined.rejoining = true;
                joined.moving = true;
                joined.joining.host = Peer::Addr(to);
                info!(target: "net", %to, "the player's character is on another server: joining there");
                if let Some(told) = told.as_deref_mut() {
                    told.0.push("Connecting to the next server...".into());
                }
            }
            // Joined again. The token keeps the seat, so another one means
            // the host no longer knew it (it restarted, or the seat's wait
            // ran out): this side's predictions, open screens and every
            // view follow the old seat's body, so the session ends rather
            // than drive someone else's.
            ClientEvent::Welcome(welcome)
                if welcome.seat != joined.joining.seat && !joined.moving =>
            {
                joined.rejoining = false;
                let why = format!(
                    "the host gave this player seat {} on joining again, not its seat {}: join again",
                    welcome.seat.0, joined.joining.seat.0
                );
                joined.end(why, told.as_deref_mut());
            }
            ClientEvent::Welcome(welcome) => {
                joined.rejoining = false;
                let moved = std::mem::take(&mut joined.moving);
                // The character is on this server now. A game that starts again joins here too.
                if moved && joined.joining.remembers {
                    crate::seat_tokens::keep(&joined.joining.host, welcome.token);
                }
                if welcome.seat != joined.joining.seat {
                    joined.joining.seat = welcome.seat;
                    commands.insert_resource(OwnSeat(welcome.seat));
                }
                own.followed = None;
                joined.loaded_look = LoadedLook::joined();
                // The host tells them again.
                (own.contacts, own.place) = (None, None);
                info!(target: "net", seat = welcome.seat.0, "joined again");
                if welcome.epoch != joined.welcome_epoch {
                    joined.welcome_epoch = welcome.epoch;
                    joined.session_generation = joined.session_generation.wrapping_add(1);
                    swap.session_generation = joined.session_generation;
                }
                if let Some(mod_notices) = mod_notices.as_deref_mut() {
                    mod_notices.set_epoch(welcome.epoch);
                }
                if let Some(again) = talk_again.as_deref_mut() {
                    again.0 = true;
                }
                if let Some(told) = told.as_deref_mut() {
                    told.0.push(match moved {
                        true => "Connected to the next server.".into(),
                        false => "Joined the host again.".into(),
                    });
                }
            }
            // Joined again: the host names its level. The one played here
            // is handed over; another (it installed meanwhile) is planned.
            ClientEvent::NeedLevel(request) => {
                crate::stream_loader::StreamLoader::global().cancel_all();
                let same = match &request {
                    LevelRequest::Module(announcement) => announcement
                        .check(&announcement.adopt_voices(joined.level.clone()))
                        .is_ok(),
                    LevelRequest::Stage(id) => id.check(&joined.level).is_ok(),
                };
                let mut client = joined.joining.client();
                match (&request, &joined.lifecycle) {
                    _ if same => {
                        client.provide_level(now, Ok(joined.level.clone()));
                        drop(client);
                        joined.joining.wake();
                    }
                    (LevelRequest::Module(announcement), Some(lifecycle)) => {
                        drop(client);
                        joined.job = Some(Job::spawn(
                            lifecycle.installer.clone(),
                            planned(&InstallRequest::of(announcement)),
                            None,
                            lifecycle.body.is_some(),
                            joined.joining.plan_delay,
                            &mut loading,
                        ));
                    }
                    _ => {
                        client.provide_level(now, Err("the host's level is not this run's".into()));
                        drop(client);
                        joined.joining.wake();
                    }
                }
            }
            ClientEvent::LevelMismatch { module, report } => {
                error!(target: "net", "level mismatch details for {module}:\n{report}");
                let safe: String = module
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                let path = joined.folder.join(format!("coop-mismatch-{safe}.txt"));
                if let Err(err) = std::fs::write(&path, &report) {
                    warn!(target: "net", "failed to write {}: {err}", path.display());
                }
            }
            ClientEvent::Ended(why) => {
                joined.rejoining = false;
                joined.moving = false;
                crate::stream_loader::StreamLoader::global().cancel_all();
                error!(target: "net", "the session ended: {why}");
                joined.ended.get_or_insert_with(|| why.to_string());
            }
            other => debug!(target: "net", "{other:?}"),
        }
    }
    // A module planned: the client installs it; the new scene comes in.
    if let Some(job) = &joined.job
        && let Some(result) = job.poll(&mut loading)
    {
        joined.job = None;
        match result {
            Ok(prepared) => {
                joined.level = prepared.plan.level.clone();
                log_built(&joined.level);
                // The creatures that play may make in the new area, as the
                // host's area change sets them (`sim_host`).
                commands.insert_resource(crate::made::Forecast::new(
                    joined.level.name(),
                    prepared.plan.facts.made.clone(),
                ));
                let mut client = joined.joining.client();
                // Held back until the new area is drawn (`unseen` above).
                client.hold_loaded(picture.is_some());
                client.provide_level(now, Ok(prepared.plan.level.clone()));
                drop(client);
                joined.joining.wake();
                joined.generation += 1;
                let mut body = None;
                let scene = prepared.scene.is_some();
                if let Some(scene) = prepared.scene {
                    let scene = match joined.lifecycle.as_ref().and_then(|l| l.body.clone()) {
                        Some(parts) => {
                            let (scene, bodies) = crate::play::compose(Some(scene), &parts, None);
                            body = Some(bodies);
                            scene
                        }
                        None => scene,
                    };
                    set_primary_scene_commands(&mut commands, Box::new(scene));
                }
                *swap = SceneSwap {
                    generation: joined.generation,
                    session_generation: joined.session_generation,
                    cell_rev: swap.cell_rev,
                    body,
                    level: joined.level.clone(),
                    scene,
                    resolver: prepared.resolver,
                    step: None,
                };
                loading.progress = 1.0;
                loading.committed = Some(Instant::now());
            }
            Err(error) => {
                error!(target: "net", "cannot plan the host's module: {error}");
                joined.joining.client().provide_level(now, Err(error));
                joined.joining.wake();
                loading.active = false;
            }
        }
    }
    let (running, next_tick) = {
        let client = joined.joining.client();
        (client.running(), client.next_tick())
    };
    let waiting = joined.generation == 0 && joined.ended.is_none();
    let waiting = waiting || joined.cells.waits();
    let shown_loading = loading.active && (joined.job.is_some() || !running || waiting);
    states.0.insert("loading".into(), shown_loading);
    states.0.insert("world".into(), !shown_loading);

    // The player's command for the ticks this frame predicts: held, as the
    // host's, while a movie the host plays for everyone is up.
    let Read { actions, turn } =
        input.read(own.presented.current(), joined.joining.seat, joined.look);
    let autopilot_active = autopilot.as_ref().is_some_and(|p| p.command.is_some());
    let is_steer_protected = crate::sim_host::steer_protected(
        input.photo().is_some(),
        authority.0.talk_for(joined.joining.seat).is_some(),
        ui_open.as_deref().is_some_and(|u| u.0),
        camera_taken.as_deref().is_some_and(|c| c.0),
        watching.as_deref().is_some_and(|w| w.0.is_some()),
        loading.active,
        joined.level.friendly_fire() == sim::combat::FriendlyFire::Full,
    );
    if is_steer_protected && let Some(steer) = mod_look_steer.as_deref_mut() {
        steer.0 = None;
    }
    // The camera of a combat mode still has its place on the frame in which the player sits down.
    // The view belongs to the vehicle from then on.
    let rig_yaw = (!autopilot_active
        && !is_steer_protected
        && !crate::vehicle_use::sits(input.vehicle())
        && matches!(joined.driver, Driver::Player(None)))
    .then(|| host_rig.as_deref().and_then(|rig| rig.yaw_deg()))
    .flatten();
    let mod_steer = mod_look_steer.as_deref().and_then(|s| s.0);
    let suppress_look = rig_yaw.is_some()
        || (matches!(joined.driver, Driver::Player(None))
            && !autopilot_active
            && !is_steer_protected
            && mod_steer
                .is_some_and(|s| (s.flags & mod_abi::view::look_steer_flags::SUPPRESS_LOOK) != 0));
    if let (Some(degrees), Driver::Player(None)) = (turn, &joined.driver)
        && !suppress_look
        && joined.loaded_look.turns()
    {
        let held = crate::sim_host::held_pitch(own.presented.current(), joined.joining.seat);
        joined.look.turn(degrees, held);
    }
    if let Some(rig_yaw) = rig_yaw {
        crate::sim_host::sync_look_to_rig(
            &mut joined.look,
            rig_yaw,
            crate::sim_host::view_offset_deg(own.presented.current(), joined.joining.seat),
        );
    }
    if matches!(joined.driver, Driver::Player(None)) {
        crate::sim_host::steer_look(
            &mut joined.look,
            mod_steer,
            crate::sim_host::view_offset_deg(own.presented.current(), joined.joining.seat),
            time.delta_secs(),
            autopilot_active,
            is_steer_protected,
        );
    }
    if let Some(rig) = host_rig.as_deref_mut() {
        let paused_fp = rig.is_first_person()
            && own.presented.current().paused_by.is_some()
            && !is_steer_protected
            && matches!(joined.driver, Driver::Player(None));
        rig.set_paused_first_person_view(paused_fp.then(|| {
            crate::sim_host::look_view_angles(
                joined.look,
                crate::sim_host::view_offset_deg(own.presented.current(), joined.joining.seat),
            )
        }));
    }
    // A scripted run's screens answer into the script's command, as the
    // host's do (`Controls::scripted`).
    let talk = authority.0.talk_for(joined.joining.seat);
    let picked = replies.as_deref_mut().and_then(|input| input.pick.take());
    let scripted = matches!(joined.driver, Driver::Player(Some(_)));
    let mut dialog_action = None;
    if let Some(pick) = picked.filter(|_| talk.is_some()) {
        if scripted {
            joined.controls.reply = sim::script::dialogue::answer(joined.controls.reply, pick);
        } else {
            dialog_action = Some(sim::action::Action::DialogPick(pick));
        }
    }
    if let Some(actions) = &actions {
        joined.controls.update(actions, talk, None);
    }
    let bar = bar_use
        .as_deref()
        .cloned()
        .unwrap_or(crate::hud_api::BarUse::default());
    if let Some(power) = bar.force {
        selected.0 = power;
    }
    let rate = TickRate::default();
    let command = match (&joined.driver, &actions, next_tick) {
        (Driver::Player(Some(script)), _, Some(tick)) => {
            let mut command = script.command(rate.time_ms(tick.saturating_sub(1)));
            command.reply = joined.controls.scripted(command.reply);
            command
        }
        (_, Some(actions), _) => {
            let mut cmd = player_command(actions, joined.look, (&joined.controls, &bar), || {
                let seat = joined.joining.seat;
                crate::sim_host::InHand::of(own.presented.current(), &swap.level, seat)
            });
            if let Some(latch) = stealth_latch.as_deref_mut() {
                let paused = own.presented.current().paused_by.is_some();
                latch.apply_to_command(&mut cmd.buttons, paused);
            }
            let offset =
                crate::sim_host::view_offset_deg(own.presented.current(), joined.joining.seat);
            crate::vehicle_use::steer(input.vehicle(), actions, (joined.look, offset), cmd)
        }
        _ => sim::Command::default(),
    };
    let command = crate::target_view::steer(autopilot.as_deref_mut(), command, &mut joined.look);
    // Its shots go where the middle of its screen looks.
    let command = sim::Command {
        aim: camera_aim.0,
        holds: command.holds | camera_aim.1,
        ..command
    };
    // Wait for any background rebuild / step / initial rewind OUTSIDE
    // `Mutex<Client>` so `kjk-net` can keep receiving and stamping packets.
    loop {
        let pending = lock(&joined.joining.client).prepare_frame(now);
        let Some(signal) = pending else {
            break;
        };
        signal.wait();
    }
    // The frame makes its commands with the client locked (the net thread
    // waits); the client steps no world in it (issue 229).
    let perf_lock = crate::perf::enabled().then(Instant::now);
    let mut client = lock(&joined.joining.client);
    // The first command for the world of a save looks where the save does.
    let is_guest = joined.joining.own_host.is_none();
    joined.loaded_look.begin_frame(client.epoch(), is_guest);
    let host_has = (client.authority(), joined.joining.seat);
    let looked = (joined.loaded_look).command(&mut joined.look, host_has, command);
    let has_own_look = matches!(joined.driver, Driver::Player(None)) && !autopilot_active;
    let command = if has_own_look { looked } else { command };
    let dialog_woke = dialog_action.is_some();
    if let Some(action) = dialog_action {
        client.act(action);
    }
    // The view reads no prediction before the tick it last followed.
    client.set_view_from(own.followed.unwrap_or(0));
    let span = info_span!("net.frame").entered();
    let frame_t = crate::perf::enabled().then(Instant::now);
    let frame = client.frame(now, command);
    let stepped = frame.as_ref().map_or(0, |f| f.stepped);
    drop(span);
    let home = frame.as_ref().and_then(|frame| frame.cell);
    let shows = joined.cells.shows(home, &joined.level);
    if let Some(frame) = frame.filter(|_| shows) {
        // The same snapshots, not ones of the same ticks: an install's
        // first snapshot has the tick of the last one before it.
        let same = |a: &Presented, b: &Presented| {
            Arc::ptr_eq(a.previous_shared(), b.previous_shared())
                && Arc::ptr_eq(a.current_shared(), b.current_shared())
        };
        if !same(&presented.0, frame.remote) {
            presented.0 = frame.remote.clone();
        }
        presented.0.set_alpha(frame.remote.alpha());
        if !same(&own.presented, frame.predicted) {
            own.presented = frame.predicted.clone();
        }
        own.presented.set_alpha(frame.predicted.alpha());
        own.correction = frame.correction;
        own.others.clear();
        own.others.extend_from_slice(frame.cells);
        doorways::show(
            (&mut *doorways, frame.doorways),
            (&mut *shut, frame.shut_doorways),
        );
        let seated = input.vehicle().and_then(|used| used.seated.as_ref());
        let catalog: &vehicle_api::VehicleCatalog = swap.level.vehicles();
        let doorways = &mut *doorways;
        hatch.show((&*own, &*presented), seated, (catalog, doorways));
        joined.loaded_look.shown();
    }
    if let Some(snap) = client.authority_arc().filter(|_| shows) {
        authority.0 = snap;
    }
    // A break holds the host's world: the sounds wait with it, the beds go
    // on (`Waited`).
    let on_break = presented.0.current().paused_by.is_some();
    if let Some(mut waited) = waited {
        waited.frame(on_break, None, time.delta_secs_f64() * 1000.0);
    }
    if let Some(mut frozen) = frozen {
        frozen.0 = on_break;
    }
    let mut kept = client.take_snapshots();
    if !shows {
        kept.rebuilt.clear();
        kept.predicted.clear();
    }
    presented.1 = kept.rebuilt;
    own.fresh = kept.predicted;
    // The views begin anew in another cell.
    let is_same_cell = shows && joined.cells.shown() == home;
    own.moved = (kept.drop_earlier && is_same_cell).then_some(kept.moved);
    own.walkers = None;
    if shows {
        let level_of = |cell| joined.cells.level(cell);
        let in_ship = cockpit.and_then(|cockpit| cockpit.0);
        let walkers = crew.seat(&mut presented, (&*own, in_ship), &swap.level, level_of);
        own.walkers = walkers;
    }
    let (audit, cell_audit) = if joined.rebuilt.is_some() {
        (client.take_audit(), client.take_cell_audit())
    } else {
        (Vec::new(), Vec::new())
    };

    #[cfg(feature = "steam")]
    let steam_link = if let Peer::Steam(id) = joined.joining.host {
        let refresh = joined
            .steam_info
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() >= Duration::from_secs(1));
        if refresh {
            let info = net::io::steam::connection_info(id);
            joined.steam_info = Some((Instant::now(), info));
        }
        joined.steam_info.as_ref().and_then(|(_, info)| *info)
    } else {
        None
    };

    let sampled = joined.feel.frame();
    if sampled {
        crate::net_feel::sample_player(&mut joined.feel, &client);
        #[cfg(feature = "steam")]
        if let Some(info) = steam_link {
            crate::net_feel::sample_steam(&mut joined.feel, "steam", info);
        }
    }
    let stats = client.stats();
    let link = client.link_stats();
    let clock = client.clock();
    let seat = client.seat();
    drop(client);
    for desync in stats
        .component_desyncs
        .iter()
        .skip(joined.logged_component_desyncs)
    {
        match desync.cell {
            Some(cell) => bevy::log::warn!(
                target: "net",
                "snapshot desync in mod {:?} component {:?} (cell {}, tick {})",
                desync.mod_id,
                desync.component_id,
                cell.0,
                desync.tick,
            ),
            None => bevy::log::warn!(
                target: "net",
                "snapshot desync in mod {:?} component {:?} (tick {})",
                desync.mod_id,
                desync.component_id,
                desync.tick,
            ),
        }
    }
    joined.logged_component_desyncs = stats.component_desyncs.len();
    if let Some(t) = perf_lock {
        crate::perf::counter(
            "net.join",
            &[
                ("mutex_hold_us", t.elapsed().as_secs_f64() * 1e6),
                ("keyframes", stats.keyframes as f64),
            ],
        );
    }
    if let Some(t) = frame_t {
        crate::perf::counter(
            "net.join_frame",
            &[("rebuild_ms", t.elapsed().as_secs_f64() * 1000.0)],
        );
    }
    if stepped > 0 || dialog_woke {
        joined.joining.wake();
    }
    crate::crash::note_play(
        presented.0.current(),
        &joined.level,
        Some(joined.joining.seat),
    );
    if let Some(file) = &mut joined.rebuilt {
        for (epoch, tick, hash) in audit {
            let _ = writeln!(file, "{epoch} {tick} {hash}");
        }
        for made in cell_audit {
            let check = u64::from_be_bytes(made.check.0);
            let (cell, epoch, tick) = (made.cell.0, made.epoch, made.tick);
            let _ = writeln!(file, "cell {cell} {epoch} {tick} {check:016x}");
        }
    }
    let path = match joined.joining.host {
        Peer::Steam(_) => "steam",
        Peer::Relay(_) => "relay",
        _ => "udp",
    };
    #[cfg_attr(not(feature = "steam"), allow(unused_mut))]
    let mut net_facts = serde_json::json!({
            "path": path,
            "recv_buffer": joined.joining.recv_buffer,
            "seat": seat.map(|seat| seat.0),
            "ended": joined.ended,
            "running": running,
            "frames": joined.frames,
            "rebuilt": stats.rebuilt,
            "keyframes": stats.keyframes,
            "check_failures": stats.check_failures,
            "component_desyncs": stats.component_desyncs.iter().map(|d| serde_json::json!({
                "mod": d.mod_id,
                "component": d.component_id,
                "cell": d.cell.map(|c| c.0),
                "tick": d.tick,
            })).collect::<Vec<_>>(),
            "no_baseline": stats.no_baseline,
            "other_epoch": stats.other_epoch,
            "commands": stats.commands,
            "host_late": stats.host_late,
            "host_substituted": stats.host_substituted,
            "compared": stats.compared,
            "mismatches": stats.mismatches,
            "by_cause": Cause::ALL.iter()
                .map(|cause| (cause.name().to_string(), serde_json::json!(stats.by_cause[*cause as usize])))
                .collect::<serde_json::Map<_, _>>(),
            "installs_agreed": stats.installs_agreed,
            "installs_differed": stats.installs_differed,
            "rewinds": stats.rewinds,
            "rewind_mean": stats.rewind_ticks as f64 / stats.rewinds.max(1) as f64,
            "corrections": stats.corrections,
            "starvations": stats.starvations,
            "lead_ticks": clock.map(|c| c.lead),
            "view_lag_ticks": clock.map(|c| c.delay),
            "rtt_ms": link.map(|l| l.rtt_us as f64 / 1000.0),
            "loss_percent": link.map(|l| l.loss_ppm as f64 / 10_000.0),
            "cells": joined.cells.counts(),
            // The area that the player's character is in.
            "area": joined.level.module().map(|module| module.name.as_str()),
            "cells_here": joined.cells.facts(),
            "players": presented.0.current().personas.iter()
                .map(|player| serde_json::json!({
                    "seat": player.seat.0,
                    "name": player.name,
                    "portrait": player.portrait,
                    // Only for a character in the cell that the player is in.
                    "soles_m": presented.0.current().body(player.seat)
                        .and_then(|body| body.player.as_ref())
                        .map(|moves| crate::cast::soles(moves.origin).to_array()),
                }))
                .collect::<Vec<_>>(),
            "bytes_up": link.map(|l| l.bytes_sent),
            "bytes_down": link.map(|l| l.bytes_received),
    });
    #[cfg(feature = "steam")]
    if let Some(info) = steam_link {
        net_facts["steam"] = serde_json::json!({
            "connected": info.connected,
            "ping_ms": info.ping_ms,
            "quality_local": info.quality_local,
            "quality_remote": info.quality_remote,
            "pending_unreliable": info.pending_unreliable,
        });
    }
    joined.facts = net_facts;
    facts.0.insert("net".into(), joined.facts.clone());
}

/// A player's session that ended (the host quit or removed this player,
/// refused the world built here, gave its seat away) goes back to the main
/// menu, which says why: nothing is played here any more, and the view
/// would stay on its last frame, or on black when it never had the host's
/// world (issue 261). Scripted and headless runs go on to their script's
/// end, the session's end in their log and `net.json`.
pub(crate) fn leave_ended(
    mut joined: ResMut<Joined>,
    player: Option<Res<crate::crash::PlayerRun>>,
    headless: Option<Res<crate::scene::Headless>>,
    mut flow: Option<ResMut<crate::session_flow::Flow>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(why) = joined.ended.clone() else {
        return;
    };
    if joined.left || !player.is_some_and(|player| player.0) {
        return;
    }
    joined.left = true;
    info!(target: "session", "back to the main menu: the session ended");
    let notice = format!("The session ended: {why}.");
    let headless = headless.is_some_and(|headless| headless.0);
    if !headless
        && let Some(flow) = flow.as_deref_mut()
        && flow.can_return_to_menu()
    {
        flow.request_return_to_menu(Some(notice));
    } else {
        crate::session_flow::back_to_menu_saying(notice);
        exit.write(AppExit::Success);
    }
}

fn flush_joined(joined: &mut Joined, folder: &std::path::Path) {
    let mut socket = joined.joining.net.take().and_then(NetThread::stop);
    let now = joined.joining.now();
    let mut client = joined.joining.client();
    client.leave(now, net::handshake::Refusal::Left);
    while let Some((to, bytes)) = client.poll_transmit(now) {
        if let Some(socket) = &mut socket {
            socket.inner_mut().send(to, &bytes);
        }
    }
    drop(client);
    if let Some(file) = &mut joined.rebuilt {
        let _ = file.flush();
    }
    crate::solo::write_json(&folder.join("net.json"), &joined.live_net_json());
}

/// Flushes and removes the joined client state when returning to the main
/// menu in-process.
pub(crate) fn uninstall(world: &mut World) {
    let folder = world
        .get_resource::<RunFolder>()
        .map(|folder| folder.0.clone());
    if let (Some(folder), Some(mut joined)) =
        (folder.as_deref(), world.get_resource_mut::<Joined>())
    {
        flush_joined(&mut joined, folder);
    }
    world.remove_resource::<Joined>();
    world.remove_resource::<OwnView>();
}

/// The run ends: the host is told this player left (straight through the
/// socket: the network's conditions would hold the packets past the
/// process's end), the rebuilt hashes are flushed, and the last report
/// goes to `net.json`.
pub(crate) fn flush(
    mut exits: MessageReader<AppExit>,
    mut joined: ResMut<Joined>,
    folder: Res<RunFolder>,
) {
    if exits.read().next().is_none() {
        return;
    }
    flush_joined(&mut joined, &folder.0);
}
