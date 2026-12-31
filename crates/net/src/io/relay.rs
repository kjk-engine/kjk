//! Join-code STUN UDP hole-punching transport (`io::relay`): short room codes
//! (`XXX-XXX`) backed by the $0 Cloudflare signaling Worker
//! (`services/relay-signal/`) and two public STUN servers.
//!
//! Zero TURN servers, zero metered egress, zero gameplay traffic through the
//! Worker: once two players exchange STUN/LAN candidates and ephemeral X25519
//! public keys, all packets flow directly peer-to-peer over UDP, end-to-end
//! encrypted (`relay_peer::PeerCrypto`).
//!
//! The host keeps one WebSocket open to its room on the signaling server. The
//! server sends each guest over it the moment the guest has posted its
//! addresses, so the host starts hole-punching at once. The host also asks
//! STUN again every 20 seconds and sends its new address over the same
//! connection when the address changes.

use std::collections::HashSet;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use rustls::pki_types::{CertificateDer, ServerName};
use serde::{Deserialize, Serialize};
use tungstenite::client::{ClientRequestBuilder, client_with_config};
use tungstenite::handshake::client::ClientHandshake;
use tungstenite::http::Uri;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Bytes, HandshakeError, Message, WebSocket};
use zeroize::Zeroizing;

use super::udp::{SocketConfig, Waker, configure_raw_socket, wait_raw_socket};
use super::{Clock, PublicAddresses};
use crate::relay_peer::{
    Candidate, CandidateKind, MAX_RELAY_UDP, RelayEngine, RelayStatus, Role, RouteKind,
    decode_hex32, encode_hex32, is_valid_candidate_addr,
};
use crate::{Datagram, Peer, Transport, decode_relay_code, encode_relay_code, parse_relay_code};

/// Default signaling Worker URL baked into builds.
///
/// Overridable via `KJK_RELAY_URL` (or `--relay-url`) without recompiling.
pub const DEFAULT_RELAY_URL: &str = "https://relay.kjkengine.com";

/// Environment variable overriding [`DEFAULT_RELAY_URL`].
pub const RELAY_URL_ENV: &str = "KJK_RELAY_URL";
/// Set `KJK_RELAY=0` to disable automatic menu-lobby join codes.
pub const RELAY_ENABLE_ENV: &str = "KJK_RELAY";

const REQUIRED_HEADER_NAME: &str = "X-KJK-Relay";
const REQUIRED_HEADER_VALUE: &str = "1";
const HTTP_TIMEOUT: Duration = Duration::from_secs(4);
const DELETE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_JSON_BODY_BYTES: u64 = 65_536;
/// How long a side waits for its first STUN answer. The engine sends five
/// tries 250 ms apart to every STUN server in this time.
const GATHER_WALL_CAP: Duration = Duration::from_millis(1500);
/// The most STUN servers a side asks, whatever the signaling server lists.
const MAX_STUN_SERVERS: usize = 4;
/// How long the TCP connect, and then the TLS and WebSocket handshake, may take.
const SIGNAL_CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
/// How long one read on the open WebSocket waits before the signaling thread
/// checks whether it has to stop, ping or send new addresses.
const SIGNAL_READ_TICK: Duration = Duration::from_millis(200);
/// How often the host pings the signaling server. Cloudflare answers a
/// WebSocket ping without waking the room, so a ping is not billed.
const SIGNAL_PING_EVERY: Duration = Duration::from_secs(25);
/// How long the host waits for the answer to a ping before it treats the
/// connection as lost and reconnects.
const SIGNAL_PONG_TIMEOUT: Duration = Duration::from_secs(10);
/// A connection that stayed open this long sets the reconnect wait back to
/// its shortest.
const SIGNAL_HEALTHY_AFTER: Duration = Duration::from_secs(30);
const SIGNAL_BACKOFF_MIN: Duration = Duration::from_secs(1);
const SIGNAL_BACKOFF_MAX: Duration = Duration::from_secs(60);
const SIGNAL_RETRY_AFTER_MAX: Duration = Duration::from_secs(300);
/// After this long without a connection, the host stops reconnecting and the
/// room counts as closed. The signaling server deletes a room 60 seconds after
/// its host's connection closes, so a reconnect after that is refused anyway.
const SIGNAL_GIVE_UP_AFTER: Duration = Duration::from_secs(300);
/// The least time between two address updates from the host. The signaling
/// server ignores an update that comes less than 15 seconds after the last.
const CANDIDATE_UPDATE_EVERY: Duration = Duration::from_secs(16);
/// The largest WebSocket message or frame the host accepts.
const SIGNAL_MAX_MESSAGE: usize = 64 * 1024;
const MAX_UDP_READS_PER_PUMP: usize = 256;
const RECV_BUF_LEN: usize = 2048;

static NATIVE_ROOTS: OnceLock<Result<Vec<CertificateDer<'static>>, String>> = OnceLock::new();
static TLS_CONFIG: OnceLock<Result<ureq::tls::TlsConfig, String>> = OnceLock::new();
static SIGNAL_TLS: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
static STANDARD_AGENT: OnceLock<Result<ureq::Agent, String>> = OnceLock::new();
static DELETE_AGENT: OnceLock<Result<ureq::Agent, String>> = OnceLock::new();

/// Configuration for opening a host or guest join-code transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayConfig {
    /// Base URL of the signaling Worker (no trailing slash).
    pub signal_url: String,
}

impl RelayConfig {
    /// Resolves the signaling URL from `url_override`, `KJK_RELAY_URL`, or
    /// [`DEFAULT_RELAY_URL`], enforcing `https://` (except localhost for dev/tests).
    pub fn resolve(url_override: Option<&str>) -> Result<Self, String> {
        let url = url_override
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                std::env::var(RELAY_URL_ENV)
                    .ok()
                    .map(|s| s.trim().trim_end_matches('/').to_string())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| {
                let d = DEFAULT_RELAY_URL.trim().trim_end_matches('/');
                (!d.is_empty()).then(|| d.to_string())
            })
            .ok_or_else(|| {
                format!(
                    "no signaling server URL configured (set {RELAY_URL_ENV} or \
                     DEFAULT_RELAY_URL)"
                )
            })?;
        validate_signal_url(&url)?;
        Ok(Self { signal_url: url })
    }

    /// Whether `KJK_RELAY=0` explicitly turned off automatic menu-lobby join codes.
    pub fn disabled_by_env() -> bool {
        std::env::var(RELAY_ENABLE_ENV)
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no"))
    }
}

fn validate_signal_url(url: &str) -> Result<(), String> {
    if url.starts_with("https://") {
        return Ok(());
    }
    if let Some(rest) = url.strip_prefix("http://") {
        let host = rest.split('/').next().unwrap_or("");
        let is_local = host == "localhost"
            || host.starts_with("localhost:")
            || host == "127.0.0.1"
            || host.starts_with("127.0.0.1:")
            || host == "[::1]"
            || host.starts_with("[::1]:");
        if is_local {
            return Ok(());
        }
    }
    Err(format!(
        "signaling URL must use https:// (plain http:// is allowed only for localhost): {url}"
    ))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct WireCandidate {
    kind: String,
    addr: String,
}

#[derive(Debug, Deserialize)]
struct WireIce {
    /// The first STUN server. A signaling server from before `stun_servers`
    /// existed sends only this one.
    stun: String,
    #[serde(default)]
    stun_servers: Vec<String>,
}

impl WireIce {
    /// The STUN servers to ask, at most [`MAX_STUN_SERVERS`] of them.
    fn servers(&self) -> impl Iterator<Item = &str> {
        let list = if self.stun_servers.is_empty() {
            std::slice::from_ref(&self.stun)
        } else {
            self.stun_servers.as_slice()
        };
        list.iter().map(String::as_str).take(MAX_STUN_SERVERS)
    }
}

#[derive(Debug, Deserialize)]
struct CreateRoomResp {
    code: String,
    host_token: String,
    ice: WireIce,
}

#[derive(Debug, Serialize)]
struct CandidatesReq {
    pubkey: String,
    candidates: Vec<WireCandidate>,
}

#[derive(Debug, Deserialize)]
struct JoinRoomResp {
    guest_id: u64,
    guest_token: String,
    host_pubkey: String,
    host_candidates: Vec<WireCandidate>,
    ice: WireIce,
}

/// A message from the signaling server on the host's WebSocket.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum SignalMessage {
    /// A guest that posted its addresses and waits for the host to punch.
    Guest(SignaledGuest),
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
struct SignaledGuest {
    guest_id: u64,
    ready_seq: u64,
    pubkey: String,
    candidates: Vec<WireCandidate>,
}

/// A message from the host on its WebSocket.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum HostMessage<'a> {
    /// The host has every guest up to `ready_seq` `seq`. The server then forgets them.
    Ack { seq: u64 },
    /// The host's addresses changed. They replace the ones guests are given.
    Candidates { candidates: &'a [WireCandidate] },
}

struct JoinedGuest {
    guest_id: u64,
    pubkey: [u8; 32],
    candidates: Vec<Candidate>,
}

/// Live STUN join-code UDP hole-punching transport implementing [`Transport`].
pub struct Relay {
    code: String,
    local: Peer,
    socket: UdpSocket,
    clock: Clock,
    engine: RelayEngine,
    recv_buf: Vec<u8>,
    send_buf: Vec<u8>,
    /// This computer's LAN address, published beside the public one.
    lan_ip: Option<Ipv4Addr>,
    /// The address list this side gave the signaling server last.
    published: Vec<Candidate>,
    /// Guests the host's signaling thread received.
    new_guests: Option<Receiver<JoinedGuest>>,
    /// Sends the host's changed addresses to its signaling thread.
    candidate_updates: Option<Sender<Vec<WireCandidate>>>,
    /// On a guest, whether the host published a public address.
    host_public: Option<bool>,
    stop: Arc<AtomicBool>,
    room_alive: Arc<AtomicBool>,
    /// Deletes the hosted room when the `Relay` is dropped.
    _room: DeleteOnDrop,
}

impl Relay {
    /// A room that no signaling server knows, for a check. `engine` has its guests already.
    #[cfg(feature = "probes")]
    pub(crate) fn without_server(engine: RelayEngine, clock: Clock) -> io::Result<Self> {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            code: String::new(),
            local: Peer::Local(0),
            socket,
            clock,
            engine,
            recv_buf: vec![0u8; RECV_BUF_LEN],
            send_buf: Vec::with_capacity(MAX_RELAY_UDP),
            lan_ip: None,
            published: Vec::new(),
            new_guests: None,
            candidate_updates: None,
            host_public: None,
            stop: Arc::new(AtomicBool::new(false)),
            room_alive: Arc::new(AtomicBool::new(true)),
            _room: DeleteOnDrop(None),
        })
    }

    /// Opens a hosted join-code room, discovers STUN/LAN UDP candidates,
    /// publishes them to the signaling Worker, and opens the WebSocket over
    /// which the Worker sends each guest. A failure after the room was made
    /// deletes the room again.
    pub fn host(
        config: RelayConfig,
        seats: u8,
        clock: Clock,
        waker: Waker,
    ) -> Result<Self, String> {
        let agent = standard_agent()?;
        let create_url = format!("{}/v1/rooms", config.signal_url);
        let created: CreateRoomResp = post_json_empty(agent, &create_url, None)?;
        let room_code = parse_relay_code(&created.code)
            .ok_or_else(|| "signaling server returned invalid room code".to_string())?;
        let local_id = encode_relay_code(&room_code)
            .ok_or_else(|| "signaling server returned unencodable room code".to_string())?;
        let room = DeleteOnDrop(Some(HostedRoom {
            base: config.signal_url.clone(),
            code: room_code.clone(),
            token: created.host_token.clone(),
        }));

        let gathered = gather(
            Role::Host,
            room_code.clone(),
            0,
            &created.ice,
            seats,
            &clock,
        )?;
        let host_url = format!("{}/v1/rooms/{room_code}/host", config.signal_url);
        let req = CandidatesReq {
            pubkey: encode_hex32(&gathered.engine.local_pubkey()),
            candidates: to_wire_candidates(&gathered.candidates),
        };
        put_json(agent, &host_url, Some(&created.host_token), &req)?;

        let endpoint = SignalEndpoint::host_socket(&config.signal_url, &room_code)?;
        let ws = endpoint
            .connect(&created.host_token, 0)
            .map_err(|error| error.describe())?;

        let (guest_tx, guest_rx) = mpsc::channel();
        let (update_tx, update_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let room_alive = Arc::new(AtomicBool::new(true));
        let signal = HostSignal {
            endpoint,
            token: created.host_token.clone(),
            stop: Arc::clone(&stop),
            room_alive: Arc::clone(&room_alive),
            guests: guest_tx,
            candidate_updates: update_rx,
            waker,
            cursor: 0,
            seen: HashSet::new(),
            candidates: None,
            candidates_pending: false,
            backoff: SIGNAL_BACKOFF_MIN,
        };
        std::thread::Builder::new()
            .name("kjk-relay-signal".into())
            .spawn(move || signal.run(ws))
            .map_err(|error| format!("relay signaling thread: {error}"))?;

        Ok(Self {
            code: room_code,
            local: Peer::Relay(local_id),
            socket: gathered.socket,
            clock,
            engine: gathered.engine,
            recv_buf: vec![0u8; RECV_BUF_LEN],
            send_buf: Vec::with_capacity(MAX_RELAY_UDP),
            lan_ip: gathered.lan_ip,
            published: gathered.candidates,
            new_guests: Some(guest_rx),
            candidate_updates: Some(update_tx),
            host_public: None,
            stop,
            room_alive,
            _room: room,
        })
    }

    /// Joins an existing room by short code (`XXX-XXX` or `code:XXX-XXX`).
    pub fn join(raw_code: &str, config: RelayConfig, clock: Clock) -> Result<Self, String> {
        let code = parse_relay_code(raw_code)
            .ok_or_else(|| format!("{raw_code}: not a valid join code (expected XXX-XXX)"))?;
        let host_peer_id = encode_relay_code(&code)
            .ok_or_else(|| format!("{code}: could not encode join code"))?;

        let agent = standard_agent()?;
        let join_url = format!("{}/v1/rooms/{code}/join", config.signal_url);
        let joined: JoinRoomResp = post_json_empty(agent, &join_url, None)?;
        if joined.guest_id == 0 || decode_relay_code(joined.guest_id).is_some() {
            return Err("signaling server returned invalid guest id".into());
        }
        let host_pubkey = decode_hex32(&joined.host_pubkey)
            .ok_or_else(|| "signaling server returned invalid host public key".to_string())?;
        let host_candidates = from_wire_candidates(&joined.host_candidates);
        let host_public = host_candidates
            .iter()
            .any(|c| c.kind == CandidateKind::Srflx);

        let mut gathered = gather(
            Role::Guest,
            code.clone(),
            joined.guest_id,
            &joined.ice,
            2,
            &clock,
        )?;
        let cand_url = format!(
            "{}/v1/rooms/{code}/guests/{}/candidates",
            config.signal_url, joined.guest_id
        );
        let req = CandidatesReq {
            pubkey: encode_hex32(&gathered.engine.local_pubkey()),
            candidates: to_wire_candidates(&gathered.candidates),
        };
        post_json(agent, &cand_url, Some(&joined.guest_token), &req)?;

        let now = (clock)();
        if !gathered
            .engine
            .add_peer(now, host_peer_id, host_pubkey, &host_candidates)
        {
            return Err("host public key failed cryptographic validation".into());
        }
        flush_udp(&gathered.socket, &mut gathered.engine);

        Ok(Self {
            code,
            local: Peer::Relay(joined.guest_id),
            socket: gathered.socket,
            clock,
            engine: gathered.engine,
            recv_buf: vec![0u8; RECV_BUF_LEN],
            send_buf: Vec::with_capacity(MAX_RELAY_UDP),
            lan_ip: gathered.lan_ip,
            published: gathered.candidates,
            new_guests: None,
            candidate_updates: None,
            host_public: Some(host_public),
            stop: Arc::new(AtomicBool::new(false)),
            room_alive: Arc::new(AtomicBool::new(true)),
            _room: DeleteOnDrop(None),
        })
    }

    /// The room's short join code (`XXX-XXX`).
    pub fn code(&self) -> &str {
        &self.code
    }

    /// Active route for `peer_id` (`Direct` or `Connecting`).
    pub fn peer_route(&self, peer_id: u64) -> Option<RouteKind> {
        self.engine.peer_route(peer_id)
    }

    /// Shared handle reporting whether the hosted signaling room is still active.
    pub fn room_alive_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.room_alive)
    }

    /// Whether the hosted signaling room is still active (false once expired/revoked).
    pub fn room_alive(&self) -> bool {
        self.room_alive.load(Ordering::Relaxed)
    }

    /// Removes a disconnected peer so probing and key state are freed.
    pub fn remove_peer(&mut self, peer_id: u64) {
        self.engine.remove_peer(peer_id);
    }

    /// Diagnostic status snapshot (STUN address and per-peer routes).
    pub fn status(&self) -> RelayStatus {
        self.engine.status()
    }

    /// Which ends of this join have a public address from STUN.
    pub fn public_addresses(&self) -> PublicAddresses {
        let here = self.engine.status().srflx.is_some();
        PublicAddresses {
            here,
            host: self.host_public.unwrap_or(here),
        }
    }

    /// Time until the engine's next punch/STUN timer fires, if any.
    pub(super) fn next_timeout(&self) -> Option<Duration> {
        let dl = self.engine.next_deadline()?;
        let now = (self.clock)();
        Some(Duration::from_micros(dl.since(now)).max(Duration::from_millis(1)))
    }

    /// Underlying UDP socket so `Socket::wait` sleeps directly on OS readiness.
    pub(super) fn raw_socket(&self) -> &UdpSocket {
        &self.socket
    }

    /// Adds guests from the signaling thread, reads incoming UDP datagrams,
    /// drives timers, publishes a changed public address, and flushes
    /// control packets.
    fn pump(&mut self) {
        let now = (self.clock)();
        if let Some(rx) = &self.new_guests {
            while let Ok(guest) = rx.try_recv() {
                let _ = self
                    .engine
                    .add_peer(now, guest.guest_id, guest.pubkey, &guest.candidates);
            }
        }
        for _ in 0..MAX_UDP_READS_PER_PUMP {
            match self.socket.recv_from(&mut self.recv_buf) {
                Ok((len, from)) if len <= RECV_BUF_LEN => {
                    let at = (self.clock)();
                    self.engine.on_udp(at, from, &self.recv_buf[..len]);
                }
                Ok(_) => {}
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        let now = (self.clock)();
        self.engine.poll_timers(now);
        if self.engine.take_srflx_change() {
            self.publish_candidates();
        }
        flush_udp(&self.socket, &mut self.engine);
    }

    /// Sends the host's address list to its signaling thread when it differs
    /// from the list published last. A guest's addresses are only published
    /// once, when it joins.
    fn publish_candidates(&mut self) {
        let Some(updates) = &self.candidate_updates else {
            return;
        };
        let Ok(local) = self.socket.local_addr() else {
            return;
        };
        let list = candidate_list(&self.engine, local.port(), self.lan_ip);
        if list != self.published {
            let _ = updates.send(to_wire_candidates(&list));
            self.published = list;
        }
    }
}

impl Transport for Relay {
    fn local(&self) -> Peer {
        self.local
    }

    fn send(&mut self, to: Peer, bytes: &[u8]) {
        let Peer::Relay(peer_id) = to else {
            return;
        };
        if let Some(dest) = self
            .engine
            .seal_app_into(peer_id, bytes, &mut self.send_buf)
        {
            let _ = self.socket.send_to(&self.send_buf, dest);
        }
    }

    fn recv(&mut self) -> Option<Datagram> {
        // Drain queued datagrams before pumping again to avoid livelock & extra syscalls.
        if let Some(dgram) = self.engine.recv_app() {
            return Some(dgram);
        }
        self.pump();
        self.engine.recv_app()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        // The signaling thread sees this within one read tick and closes its
        // WebSocket. `_room` then deletes the room.
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A room this computer hosts on the signaling server.
struct HostedRoom {
    base: String,
    code: String,
    token: String,
}

/// Deletes the room it holds when dropped, on a detached thread with a short
/// timeout, so a drop never blocks shutdown or leaving the lobby.
struct DeleteOnDrop(Option<HostedRoom>);

impl Drop for DeleteOnDrop {
    fn drop(&mut self) {
        let Some(room) = self.0.take() else {
            return;
        };
        let _ = std::thread::Builder::new()
            .name("kjk-relay-close".into())
            .spawn(move || {
                if let Ok(agent) = delete_agent() {
                    let url = format!("{}/v1/rooms/{}", room.base, room.code);
                    let _ = agent
                        .delete(&url)
                        .header(REQUIRED_HEADER_NAME, REQUIRED_HEADER_VALUE)
                        .header("Authorization", &format!("Bearer {}", room.token))
                        .call();
                }
            });
    }
}

/// How one connection of the host's signaling thread ended.
enum Ended {
    /// The `Relay` was dropped.
    Stopped,
    /// The connection broke. The thread reconnects.
    Lost,
}

/// Why connecting the host's WebSocket failed.
enum SignalError {
    /// The server refused the room or its token (401, 403 or 404). The room
    /// is gone and a reconnect cannot bring it back.
    RoomGone(u16),
    /// A network failure or a busy server. `retry_after` is the server's
    /// `Retry-After`, where it sent one.
    Retry {
        retry_after: Option<Duration>,
        reason: String,
    },
}

impl SignalError {
    fn describe(&self) -> String {
        match self {
            Self::RoomGone(status) => {
                format!("the signaling server refused the room's connection (HTTP {status})")
            }
            Self::Retry { reason, .. } => {
                format!("could not open the join-code connection to the signaling server: {reason}")
            }
        }
    }

    fn retry(reason: impl ToString) -> Self {
        Self::Retry {
            retry_after: None,
            reason: reason.to_string(),
        }
    }
}

/// The TCP stream under the host's WebSocket, with TLS for an `https://` server.
enum SignalStream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl SignalStream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Plain(stream) => stream,
            Self::Tls(stream) => &stream.sock,
        }
    }
}

impl Read for SignalStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            Self::Tls(stream) => stream.read(buf),
        }
    }
}

impl Write for SignalStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(buf),
            Self::Tls(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Tls(stream) => stream.flush(),
        }
    }
}

type HostSocket = WebSocket<SignalStream>;

/// Where the host's WebSocket connects.
struct SignalEndpoint {
    /// `wss://…/v1/rooms/{code}/host/ws`, or `ws://` for a local test server.
    url: String,
    tls: bool,
    host: String,
    port: u16,
}

impl SignalEndpoint {
    fn host_socket(base: &str, code: &str) -> Result<Self, String> {
        let (tls, rest) = if let Some(rest) = base.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = base.strip_prefix("http://") {
            (false, rest)
        } else {
            return Err(format!("signaling URL has no http(s) scheme: {base}"));
        };
        let scheme = if tls { "wss" } else { "ws" };
        let url = format!("{scheme}://{rest}/v1/rooms/{code}/host/ws");
        let uri: Uri = url
            .parse()
            .map_err(|error| format!("signaling URL {url}: {error}"))?;
        let host = uri
            .host()
            .ok_or_else(|| format!("signaling URL has no host: {url}"))?
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();
        let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
        Ok(Self {
            url,
            tls,
            host,
            port,
        })
    }

    /// Opens the WebSocket and asks for every guest after `ready_seq` `after`.
    fn connect(&self, token: &str, after: u64) -> Result<HostSocket, SignalError> {
        let tcp = connect_tcp(&self.host, self.port).map_err(SignalError::retry)?;
        tcp.set_read_timeout(Some(SIGNAL_CONNECT_TIMEOUT))
            .and_then(|()| tcp.set_write_timeout(Some(SIGNAL_CONNECT_TIMEOUT)))
            .and_then(|()| tcp.set_nodelay(true))
            .map_err(SignalError::retry)?;
        let stream = if self.tls {
            let name = ServerName::try_from(self.host.clone()).map_err(SignalError::retry)?;
            let tls =
                rustls::ClientConnection::new(signal_tls().map_err(SignalError::retry)?, name)
                    .map_err(SignalError::retry)?;
            SignalStream::Tls(Box::new(rustls::StreamOwned::new(tls, tcp)))
        } else {
            SignalStream::Plain(tcp)
        };
        let uri: Uri = format!("{}?after={after}", self.url)
            .parse()
            .map_err(SignalError::retry)?;
        let request = ClientRequestBuilder::new(uri)
            .with_header(REQUIRED_HEADER_NAME, REQUIRED_HEADER_VALUE)
            .with_header("Authorization", format!("Bearer {token}"));
        let config = WebSocketConfig::default()
            .max_message_size(Some(SIGNAL_MAX_MESSAGE))
            .max_frame_size(Some(SIGNAL_MAX_MESSAGE));
        let (ws, _response) =
            client_with_config(request, stream, Some(config)).map_err(handshake_error)?;
        ws.get_ref()
            .tcp()
            .set_read_timeout(Some(SIGNAL_READ_TICK))
            .map_err(SignalError::retry)?;
        Ok(ws)
    }
}

fn connect_tcp(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::new(ErrorKind::NotFound, "no address for the signaling server");
    for addr in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, SIGNAL_CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}

fn handshake_error(error: HandshakeError<ClientHandshake<SignalStream>>) -> SignalError {
    match error {
        HandshakeError::Failure(tungstenite::Error::Http(response)) => {
            let status = response.status().as_u16();
            if matches!(status, 401 | 403 | 404) {
                return SignalError::RoomGone(status);
            }
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map(Duration::from_secs);
            SignalError::Retry {
                retry_after,
                reason: format!("the server answered HTTP {status}"),
            }
        }
        HandshakeError::Failure(other) => SignalError::retry(other),
        HandshakeError::Interrupted(_) => {
            SignalError::retry("the server did not finish the handshake in time")
        }
    }
}

/// Whether a read error only means that no message came within the read tick.
fn is_idle(error: &tungstenite::Error) -> bool {
    matches!(
        error,
        tungstenite::Error::Io(io) if matches!(
            io.kind(),
            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
        )
    )
}

fn send_json(ws: &mut HostSocket, message: &HostMessage<'_>) -> Result<(), ()> {
    let text = serde_json::to_string(message).map_err(|_| ())?;
    ws.send(Message::text(text)).map_err(|_| ())
}

/// `base` made 25% shorter or longer at random, so many hosts that lost the
/// server at the same moment do not all reconnect at the same moment.
fn jittered(base: Duration) -> Duration {
    let mut bytes = [0u8; 2];
    let _ = getrandom::fill(&mut bytes);
    let unit = f64::from(u16::from_le_bytes(bytes)) / f64::from(u16::MAX);
    base.mul_f64(0.75 + unit * 0.5)
}

/// The host's end of its signaling connection, on its own thread.
struct HostSignal {
    endpoint: SignalEndpoint,
    token: String,
    stop: Arc<AtomicBool>,
    room_alive: Arc<AtomicBool>,
    guests: Sender<JoinedGuest>,
    candidate_updates: Receiver<Vec<WireCandidate>>,
    waker: Waker,
    /// The highest `ready_seq` received. A reconnect asks only for the guests
    /// after it.
    cursor: u64,
    seen: HashSet<u64>,
    /// The newest address list from the `Relay`.
    candidates: Option<Vec<WireCandidate>>,
    /// Whether this connection still has to send `candidates`.
    candidates_pending: bool,
    /// How long the next reconnect waits, before the random change.
    backoff: Duration,
}

impl HostSignal {
    fn run(mut self, mut ws: HostSocket) {
        loop {
            let opened = Instant::now();
            if matches!(self.serve(&mut ws), Ended::Stopped) {
                return;
            }
            if opened.elapsed() >= SIGNAL_HEALTHY_AFTER {
                self.backoff = SIGNAL_BACKOFF_MIN;
            }
            let Some(next) = self.reconnect() else {
                return;
            };
            ws = next;
            // A new connection starts with the server's rate limit cleared, so
            // the newest addresses go out at once.
            self.candidates_pending = self.candidates.is_some();
        }
    }

    /// Reads guests from one connection until it ends.
    fn serve(&mut self, ws: &mut HostSocket) -> Ended {
        let mut last_ping = Instant::now();
        let mut ping_sent: Option<Instant> = None;
        let mut candidates_sent: Option<Instant> = None;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                let _ = ws.close(None);
                let _ = ws.flush();
                return Ended::Stopped;
            }
            while let Ok(list) = self.candidate_updates.try_recv() {
                self.candidates = Some(list);
                self.candidates_pending = true;
            }
            if self.candidates_pending
                && candidates_sent.is_none_or(|at| at.elapsed() >= CANDIDATE_UPDATE_EVERY)
                && let Some(list) = &self.candidates
            {
                if send_json(ws, &HostMessage::Candidates { candidates: list }).is_err() {
                    return Ended::Lost;
                }
                self.candidates_pending = false;
                candidates_sent = Some(Instant::now());
            }
            match ping_sent {
                Some(at) if at.elapsed() >= SIGNAL_PONG_TIMEOUT => return Ended::Lost,
                None if last_ping.elapsed() >= SIGNAL_PING_EVERY => {
                    if ws.send(Message::Ping(Bytes::new())).is_err() {
                        return Ended::Lost;
                    }
                    last_ping = Instant::now();
                    ping_sent = Some(last_ping);
                }
                _ => {}
            }
            match ws.read() {
                Ok(Message::Text(text)) => {
                    let Ok(SignalMessage::Guest(guest)) =
                        serde_json::from_str::<SignalMessage>(text.as_str())
                    else {
                        continue;
                    };
                    self.cursor = self.cursor.max(guest.ready_seq);
                    if let Some(joined) = accept_guest(&mut self.seen, guest) {
                        if self.guests.send(joined).is_err() {
                            return Ended::Stopped;
                        }
                        self.waker.wake();
                    }
                    if send_json(ws, &HostMessage::Ack { seq: self.cursor }).is_err() {
                        return Ended::Lost;
                    }
                }
                Ok(Message::Pong(_)) => ping_sent = None,
                Ok(Message::Close(_)) => return Ended::Lost,
                Ok(_) => {}
                Err(error) if is_idle(&error) => {}
                Err(_) => return Ended::Lost,
            }
        }
    }

    /// Opens a new connection after a lost one. Gives up, and marks the room
    /// as closed, when the server says the room is gone or after
    /// [`SIGNAL_GIVE_UP_AFTER`] without a connection.
    fn reconnect(&mut self) -> Option<HostSocket> {
        let lost_at = Instant::now();
        let mut wait = jittered(self.backoff);
        loop {
            if sleep_interruptible(&self.stop, wait) {
                return None;
            }
            match self.endpoint.connect(&self.token, self.cursor) {
                Ok(ws) => return Some(ws),
                Err(SignalError::RoomGone(_)) => {
                    self.room_alive.store(false, Ordering::Relaxed);
                    return None;
                }
                Err(SignalError::Retry { retry_after, .. }) => {
                    if lost_at.elapsed() >= SIGNAL_GIVE_UP_AFTER {
                        self.room_alive.store(false, Ordering::Relaxed);
                        return None;
                    }
                    self.backoff = (self.backoff * 2).min(SIGNAL_BACKOFF_MAX);
                    wait = retry_after
                        .map(|after| after.min(SIGNAL_RETRY_AFTER_MAX))
                        .unwrap_or(Duration::ZERO)
                        .max(jittered(self.backoff));
                }
            }
        }
    }
}

/// Checks a guest from the signaling server. Returns `None` for a guest seen
/// before, an id that cannot be a guest's, or a bad public key.
fn accept_guest(seen: &mut HashSet<u64>, guest: SignaledGuest) -> Option<JoinedGuest> {
    if guest.guest_id == 0
        || guest.guest_id > 10_000
        || decode_relay_code(guest.guest_id).is_some()
        || !seen.insert(guest.guest_id)
    {
        return None;
    }
    let pubkey = decode_hex32(&guest.pubkey)?;
    Some(JoinedGuest {
        guest_id: guest.guest_id,
        pubkey,
        candidates: from_wire_candidates(&guest.candidates),
    })
}

/// One side's UDP socket and engine after STUN gathering.
struct Gathered {
    socket: UdpSocket,
    engine: RelayEngine,
    lan_ip: Option<Ipv4Addr>,
    candidates: Vec<Candidate>,
}

/// Opens the UDP socket, asks the STUN servers for this side's public
/// address, and returns the address list to publish.
fn gather(
    role: Role,
    room_code: String,
    local_guest_id: u64,
    ice: &WireIce,
    seats: u8,
    clock: &Clock,
) -> Result<Gathered, String> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .map_err(|err| format!("bind relay UDP socket: {err}"))?;
    socket
        .set_nonblocking(true)
        .map_err(|err| format!("configure relay UDP socket: {err}"))?;
    configure_raw_socket(&socket, SocketConfig::host(seats));
    let port = socket
        .local_addr()
        .map_err(|err| format!("relay UDP socket address: {err}"))?
        .port();

    let mut secret = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *secret).map_err(|err| format!("random key generation failed: {err}"))?;
    let mut prf_key = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *prf_key)
        .map_err(|err| format!("random PRF key generation failed: {err}"))?;

    let mut stun_servers: Vec<SocketAddr> = Vec::new();
    for addr in ice.servers().filter_map(resolve_ipv4) {
        if !stun_servers.contains(&addr) {
            stun_servers.push(addr);
        }
    }
    let lan_ip = detect_lan_ipv4(stun_servers.first().copied());
    let mut engine = RelayEngine::new(
        role,
        room_code,
        local_guest_id,
        *secret,
        *prf_key,
        stun_servers,
    );
    engine.start_gather((clock)());
    flush_udp(&socket, &mut engine);
    wait_for_gather(&socket, &mut engine, clock);
    // The list below holds the address already, so the change is not news.
    engine.take_srflx_change();
    let candidates = candidate_list(&engine, port, lan_ip);
    Ok(Gathered {
        socket,
        engine,
        lan_ip,
        candidates,
    })
}

fn wait_for_gather(socket: &UdpSocket, engine: &mut RelayEngine, clock: &Clock) {
    let started = Instant::now();
    let mut buf = vec![0u8; RECV_BUF_LEN];
    while started.elapsed() < GATHER_WALL_CAP {
        loop {
            match socket.recv_from(&mut buf) {
                Ok((len, from)) if len <= RECV_BUF_LEN => {
                    engine.on_udp((clock)(), from, &buf[..len]);
                }
                Ok(_) => {}
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        let now = (clock)();
        engine.poll_timers(now);
        flush_udp(socket, engine);
        if engine.gather_ready(now) {
            break;
        }
        let remaining = GATHER_WALL_CAP.saturating_sub(started.elapsed());
        let next_wait = engine
            .next_deadline()
            .map(|dl| Duration::from_micros(dl.since(now)).max(Duration::from_millis(1)))
            .unwrap_or(Duration::from_millis(25))
            .min(remaining);
        wait_raw_socket(socket, next_wait);
    }
}

/// The addresses a side publishes: its public address from STUN, its LAN
/// address, and the loopback address only while it has no public address
/// (for local tests and LAN-only play).
fn candidate_list(engine: &RelayEngine, port: u16, lan_ip: Option<Ipv4Addr>) -> Vec<Candidate> {
    let mut cands = engine.local_candidates();
    let lan = lan_ip.map(|ip| SocketAddr::new(IpAddr::V4(ip), port));
    let loopback = cands
        .is_empty()
        .then(|| SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port));
    for addr in [lan, loopback].into_iter().flatten() {
        if is_valid_candidate_addr(addr, CandidateKind::Host)
            && !cands.iter().any(|c| c.addr == addr)
        {
            cands.push(Candidate {
                kind: CandidateKind::Host,
                addr,
            });
        }
    }
    cands
}

fn detect_lan_ipv4(target: Option<SocketAddr>) -> Option<Ipv4Addr> {
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    let dest = target.unwrap_or_else(|| SocketAddr::from(([1, 1, 1, 1], 80)));
    probe.connect(dest).ok()?;
    match probe.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if !v4.is_unspecified() && !v4.is_loopback() => Some(v4),
        _ => None,
    }
}

fn resolve_ipv4(host_port: &str) -> Option<SocketAddr> {
    host_port.to_socket_addrs().ok()?.find(SocketAddr::is_ipv4)
}

fn flush_udp(socket: &UdpSocket, engine: &mut RelayEngine) {
    while let Some((to, bytes)) = engine.poll_udp_out() {
        let _ = socket.send_to(&bytes, to);
    }
}

fn to_wire_candidates(cands: &[Candidate]) -> Vec<WireCandidate> {
    cands
        .iter()
        .map(|c| WireCandidate {
            kind: c.kind.as_str().to_string(),
            addr: c.addr.to_string(),
        })
        .collect()
}

fn from_wire_candidates(wire: &[WireCandidate]) -> Vec<Candidate> {
    wire.iter()
        .filter_map(|w| {
            let kind = CandidateKind::parse(&w.kind)?;
            let addr = w.addr.parse::<SocketAddr>().ok()?;
            is_valid_candidate_addr(addr, kind).then_some(Candidate { kind, addr })
        })
        .collect()
}

fn sleep_interruptible(stop: &AtomicBool, dur: Duration) -> bool {
    let deadline = Instant::now() + dur;
    while Instant::now() < deadline {
        if stop.load(Ordering::Relaxed) {
            return true;
        }
        let step = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(50));
        std::thread::sleep(step);
    }
    stop.load(Ordering::Relaxed)
}

/// The operating system's root certificates, loaded once.
fn native_roots() -> Result<&'static [CertificateDer<'static>], String> {
    NATIVE_ROOTS
        .get_or_init(|| {
            let certs = rustls_native_certs::load_native_certs().certs;
            if certs.is_empty() {
                Err("no OS root TLS certificates found for HTTPS signaling".into())
            } else {
                Ok(certs)
            }
        })
        .as_deref()
        .map_err(Clone::clone)
}

/// `ring` builds cleanly without CMake/NASM (`aws-lc-rs`) and passes `cargo-deny`.
#[allow(deprecated)]
fn ring_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn shared_tls_config() -> Result<ureq::tls::TlsConfig, String> {
    TLS_CONFIG
        .get_or_init(|| {
            let certs: Vec<ureq::tls::Certificate<'static>> = native_roots()?
                .iter()
                .map(|c| ureq::tls::Certificate::from_der(c.as_ref()).to_owned())
                .collect();
            Ok(ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::Rustls)
                .unversioned_rustls_crypto_provider(ring_provider())
                .root_certs(ureq::tls::RootCerts::new_with_certs(&certs))
                .build())
        })
        .clone()
}

/// The TLS setup for the host's WebSocket. It trusts the same root
/// certificates as the HTTPS requests. It offers no ALPN protocol, so the
/// server answers in HTTP/1.1, which a WebSocket upgrade needs.
fn signal_tls() -> Result<Arc<rustls::ClientConfig>, String> {
    SIGNAL_TLS
        .get_or_init(|| {
            let mut roots = rustls::RootCertStore::empty();
            let (added, _) = roots.add_parsable_certificates(native_roots()?.iter().cloned());
            if added == 0 {
                return Err(
                    "no usable OS root TLS certificates for the signaling connection".into(),
                );
            }
            let config = rustls::ClientConfig::builder_with_provider(ring_provider())
                .with_safe_default_protocol_versions()
                .map_err(|error| format!("TLS setup for the signaling connection: {error}"))?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Ok(Arc::new(config))
        })
        .clone()
}

fn make_agent(timeout: Duration) -> Result<ureq::Agent, String> {
    let tls = shared_tls_config()?;
    Ok(ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .max_redirects(0)
        .tls_config(tls)
        .build()
        .new_agent())
}

fn standard_agent() -> Result<&'static ureq::Agent, String> {
    STANDARD_AGENT
        .get_or_init(|| make_agent(HTTP_TIMEOUT))
        .as_ref()
        .map_err(Clone::clone)
}

fn delete_agent() -> Result<&'static ureq::Agent, String> {
    DELETE_AGENT
        .get_or_init(|| make_agent(DELETE_TIMEOUT))
        .as_ref()
        .map_err(Clone::clone)
}

fn post_json_empty<R: for<'de> Deserialize<'de>>(
    agent: &ureq::Agent,
    url: &str,
    bearer: Option<&str>,
) -> Result<R, String> {
    let mut req = agent
        .post(url)
        .header(REQUIRED_HEADER_NAME, REQUIRED_HEADER_VALUE);
    if let Some(tok) = bearer {
        req = req.header("Authorization", &format!("Bearer {tok}"));
    }
    let mut resp = req
        .send_empty()
        .map_err(|err| format_http_error(url, err))?;
    resp.body_mut()
        .with_config()
        .limit(MAX_JSON_BODY_BYTES)
        .read_json::<R>()
        .map_err(|err| format!("decode {url}: {err}"))
}

fn post_json<T: Serialize>(
    agent: &ureq::Agent,
    url: &str,
    bearer: Option<&str>,
    body: &T,
) -> Result<(), String> {
    let mut req = agent
        .post(url)
        .header(REQUIRED_HEADER_NAME, REQUIRED_HEADER_VALUE);
    if let Some(tok) = bearer {
        req = req.header("Authorization", &format!("Bearer {tok}"));
    }
    req.send_json(body)
        .map_err(|err| format_http_error(url, err))?;
    Ok(())
}

fn put_json<T: Serialize>(
    agent: &ureq::Agent,
    url: &str,
    bearer: Option<&str>,
    body: &T,
) -> Result<(), String> {
    let mut req = agent
        .put(url)
        .header(REQUIRED_HEADER_NAME, REQUIRED_HEADER_VALUE);
    if let Some(tok) = bearer {
        req = req.header("Authorization", &format!("Bearer {tok}"));
    }
    req.send_json(body)
        .map_err(|err| format_http_error(url, err))?;
    Ok(())
}

fn format_http_error(url: &str, err: ureq::Error) -> String {
    match err {
        ureq::Error::StatusCode(404) => "room code not found or expired".into(),
        ureq::Error::StatusCode(409) => {
            "room is full or host is still initializing; try again in a moment".into()
        }
        ureq::Error::StatusCode(429) => {
            "too many join-code requests; wait a moment and try again".into()
        }
        ureq::Error::StatusCode(503) => {
            "join-code service temporarily at capacity; try direct IP".into()
        }
        other => format!("join-code signaling ({url}): {other}"),
    }
}
