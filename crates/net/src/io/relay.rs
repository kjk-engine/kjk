//! Join-code STUN UDP hole-punching transport (`io::relay`): short room codes
//! (`XXX-XXX`) backed by the $0 Cloudflare signaling Worker
//! (`services/relay-signal/`) and `stun.cloudflare.com:3478`.
//!
//! Zero TURN servers, zero metered egress, zero gameplay traffic through the
//! Worker: once two players exchange STUN/LAN candidates and ephemeral X25519
//! public keys, all packets flow directly peer-to-peer over UDP, end-to-end
//! encrypted (`relay_peer::PeerCrypto`).

use std::collections::HashSet;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::Clock;
use super::udp::{SocketConfig, Waker, configure_raw_socket, wait_raw_socket};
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
const GATHER_WALL_CAP: Duration = Duration::from_millis(800);
const POLL_FAST_INTERVAL: Duration = Duration::from_millis(1500);
const POLL_MEDIUM_INTERVAL: Duration = Duration::from_secs(5);
const POLL_SLOW_INTERVAL: Duration = Duration::from_secs(15);
const POLL_FULL_INTERVAL: Duration = Duration::from_secs(60);
const POLL_FAST_WINDOW: Duration = Duration::from_secs(120);
const POLL_MEDIUM_WINDOW: Duration = Duration::from_secs(600);
const POLL_BACKOFF_MIN_SECS: u64 = 2;
const POLL_BACKOFF_MAX_SECS: u64 = 60;
const POLL_RETRY_AFTER_MAX_SECS: u64 = 300;
const MAX_UDP_READS_PER_PUMP: usize = 256;
const RECV_BUF_LEN: usize = 2048;

static TLS_CONFIG: OnceLock<Result<ureq::tls::TlsConfig, String>> = OnceLock::new();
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

#[derive(Debug, Serialize, Deserialize)]
struct WireCandidate {
    kind: String,
    addr: String,
}

#[derive(Debug, Deserialize)]
struct WireIce {
    stun: String,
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

#[derive(Debug, Deserialize)]
struct PollResp {
    guests: Vec<PolledGuest>,
    #[serde(default)]
    cursor: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct PolledGuest {
    guest_id: u64,
    #[serde(default)]
    ready_seq: Option<u64>,
    pubkey: String,
    candidates: Vec<WireCandidate>,
}

enum PollError {
    /// Unrecoverable room/auth failure (401/403/404): stop polling immediately.
    Permanent(u16),
    /// Transient failure (429/5xx/network): back off exponentially or honor `Retry-After`.
    Retryable { retry_after: Option<u64> },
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
    new_guests: Option<Receiver<JoinedGuest>>,
    stop: Arc<AtomicBool>,
    room_alive: Arc<AtomicBool>,
    connected_peers: Arc<AtomicUsize>,
    close_info: Option<(String, String, String)>,
}

impl Relay {
    /// Opens a hosted join-code room, discovers STUN/LAN UDP candidates,
    /// publishes them to the signaling Worker, and spawns an adaptive
    /// short-polling thread for incoming guests (pauses when all seats are full).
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

        let (socket, mut engine, stun_addr) = setup_engine(
            Role::Host,
            room_code.clone(),
            0,
            &created.ice,
            seats,
            &clock,
        )?;
        let candidates = gather_candidates(&socket, &mut engine, &clock, stun_addr);

        let host_url = format!("{}/v1/rooms/{room_code}/host", config.signal_url);
        let req = CandidatesReq {
            pubkey: encode_hex32(&engine.local_pubkey()),
            candidates: to_wire_candidates(&candidates),
        };
        put_json(agent, &host_url, Some(&created.host_token), &req)?;

        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let room_alive = Arc::new(AtomicBool::new(true));
        let connected_peers = Arc::new(AtomicUsize::new(0));
        let max_guests = usize::from(seats.saturating_sub(1)).max(1);

        let stop_thread = Arc::clone(&stop);
        let alive_thread = Arc::clone(&room_alive);
        let connected_thread = Arc::clone(&connected_peers);
        let poll_base = config.signal_url.clone();
        let poll_code = room_code.clone();
        let poll_token = created.host_token.clone();
        let _ = std::thread::Builder::new()
            .name("kjk-relay-signal".into())
            .spawn(move || {
                let Ok(poll_agent) = standard_agent() else {
                    alive_thread.store(false, Ordering::Relaxed);
                    return;
                };
                let mut cursor: u64 = 0;
                let mut seen_guests: HashSet<u64> = HashSet::new();
                let mut last_activity = Instant::now();
                let mut was_full = false;
                let mut backoff_secs: u64 = 0;
                while !stop_thread.load(Ordering::Relaxed) {
                    let is_full = connected_thread.load(Ordering::Relaxed) >= max_guests;
                    if was_full && !is_full {
                        // A guest dropped: resume fast polling immediately for reconnects.
                        last_activity = Instant::now();
                    }
                    was_full = is_full;

                    let url = format!("{poll_base}/v1/rooms/{poll_code}/poll?after={cursor}");
                    match poll_room(poll_agent, &url, &poll_token) {
                        Ok(resp) => {
                            backoff_secs = 0;
                            let mut advanced = resp.cursor.unwrap_or(cursor);
                            let mut got_new = false;
                            for g in resp.guests {
                                if let Some(seq) = g.ready_seq {
                                    advanced = advanced.max(seq);
                                } else {
                                    advanced = advanced.max(g.guest_id);
                                }
                                if g.guest_id == 0
                                    || g.guest_id > 10_000
                                    || decode_relay_code(g.guest_id).is_some()
                                    || !seen_guests.insert(g.guest_id)
                                {
                                    continue;
                                }
                                if let Some(pubkey) = decode_hex32(&g.pubkey) {
                                    let cands = from_wire_candidates(&g.candidates);
                                    if tx
                                        .send(JoinedGuest {
                                            guest_id: g.guest_id,
                                            pubkey,
                                            candidates: cands,
                                        })
                                        .is_err()
                                    {
                                        return;
                                    }
                                    got_new = true;
                                    waker.wake();
                                }
                            }
                            if advanced > cursor {
                                cursor = advanced;
                            }
                            if got_new {
                                last_activity = Instant::now();
                                continue;
                            }
                            // While all seats are full, keep a slow 60s heartbeat poll to
                            // extend room TTL past 3 hours and still wake early if a seat opens.
                            let full_now = connected_thread.load(Ordering::Relaxed) >= max_guests;
                            if full_now {
                                let deadline = Instant::now() + POLL_FULL_INTERVAL;
                                while Instant::now() < deadline {
                                    if stop_thread.load(Ordering::Relaxed) {
                                        return;
                                    }
                                    if connected_thread.load(Ordering::Relaxed) < max_guests {
                                        last_activity = Instant::now();
                                        break;
                                    }
                                    let step = deadline
                                        .saturating_duration_since(Instant::now())
                                        .min(Duration::from_millis(200));
                                    std::thread::sleep(step);
                                }
                                continue;
                            }
                            let idle = last_activity.elapsed();
                            let wait = if idle < POLL_FAST_WINDOW {
                                POLL_FAST_INTERVAL
                            } else if idle < POLL_MEDIUM_WINDOW {
                                POLL_MEDIUM_INTERVAL
                            } else {
                                POLL_SLOW_INTERVAL
                            };
                            if sleep_interruptible(&stop_thread, wait) {
                                return;
                            }
                        }
                        Err(PollError::Permanent(_status)) => {
                            alive_thread.store(false, Ordering::Relaxed);
                            return;
                        }
                        Err(PollError::Retryable { retry_after }) => {
                            backoff_secs = if backoff_secs == 0 {
                                POLL_BACKOFF_MIN_SECS
                            } else {
                                (backoff_secs.saturating_mul(2)).min(POLL_BACKOFF_MAX_SECS)
                            };
                            let wait_secs = retry_after
                                .map(|ra| ra.clamp(1, POLL_RETRY_AFTER_MAX_SECS))
                                .unwrap_or(backoff_secs)
                                .max(backoff_secs);
                            if sleep_interruptible(&stop_thread, Duration::from_secs(wait_secs)) {
                                return;
                            }
                        }
                    }
                }
            })
            .map_err(|error| format!("relay poller thread: {error}"))?;

        let local = Peer::Relay(local_id);
        Ok(Self {
            code: room_code.clone(),
            local,
            socket,
            clock,
            engine,
            recv_buf: vec![0u8; RECV_BUF_LEN],
            send_buf: Vec::with_capacity(MAX_RELAY_UDP),
            new_guests: Some(rx),
            stop,
            room_alive,
            connected_peers,
            close_info: Some((config.signal_url, room_code, created.host_token)),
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

        let (socket, mut engine, stun_addr) = setup_engine(
            Role::Guest,
            code.clone(),
            joined.guest_id,
            &joined.ice,
            2,
            &clock,
        )?;
        let candidates = gather_candidates(&socket, &mut engine, &clock, stun_addr);

        let cand_url = format!(
            "{}/v1/rooms/{code}/guests/{}/candidates",
            config.signal_url, joined.guest_id
        );
        let req = CandidatesReq {
            pubkey: encode_hex32(&engine.local_pubkey()),
            candidates: to_wire_candidates(&candidates),
        };
        post_json(agent, &cand_url, Some(&joined.guest_token), &req)?;

        let now = (clock)();
        if !engine.add_peer(now, host_peer_id, host_pubkey, &host_candidates) {
            return Err("host public key failed cryptographic validation".into());
        }
        flush_udp(&socket, &mut engine);

        Ok(Self {
            code,
            local: Peer::Relay(joined.guest_id),
            socket,
            clock,
            engine,
            recv_buf: vec![0u8; RECV_BUF_LEN],
            send_buf: Vec::with_capacity(MAX_RELAY_UDP),
            new_guests: None,
            stop: Arc::new(AtomicBool::new(false)),
            room_alive: Arc::new(AtomicBool::new(true)),
            connected_peers: Arc::new(AtomicUsize::new(0)),
            close_info: None,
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
        self.connected_peers.store(
            self.engine.direct_peer_count((self.clock)()),
            Ordering::Relaxed,
        );
    }

    /// Diagnostic status snapshot (STUN address and per-peer routes).
    pub fn status(&self) -> RelayStatus {
        self.engine.status()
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

    /// Drains newly polled guests, reads incoming UDP datagrams, drives timers,
    /// and flushes control packets.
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
        self.connected_peers
            .store(self.engine.direct_peer_count(now), Ordering::Relaxed);
        flush_udp(&self.socket, &mut self.engine);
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
        self.stop.store(true, Ordering::Relaxed);
        // Best-effort room cleanup on a detached short-timeout thread so Drop
        // never blocks shutdown or lobby exit.
        if let Some((base, code, token)) = self.close_info.take() {
            let _ = std::thread::Builder::new()
                .name("kjk-relay-close".into())
                .spawn(move || {
                    if let Ok(agent) = delete_agent() {
                        let url = format!("{base}/v1/rooms/{code}");
                        let _ = agent
                            .delete(&url)
                            .header(REQUIRED_HEADER_NAME, REQUIRED_HEADER_VALUE)
                            .header("Authorization", &format!("Bearer {token}"))
                            .call();
                    }
                });
        }
    }
}

fn setup_engine(
    role: Role,
    room_code: String,
    local_guest_id: u64,
    ice: &WireIce,
    seats: u8,
    clock: &Clock,
) -> Result<(UdpSocket, RelayEngine, Option<SocketAddr>), String> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .map_err(|err| format!("bind relay UDP socket: {err}"))?;
    socket
        .set_nonblocking(true)
        .map_err(|err| format!("configure relay UDP socket: {err}"))?;
    configure_raw_socket(&socket, SocketConfig::host(seats));

    let mut secret = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *secret).map_err(|err| format!("random key generation failed: {err}"))?;
    let mut prf_key = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *prf_key)
        .map_err(|err| format!("random PRF key generation failed: {err}"))?;

    let stun_server = resolve_ipv4(&ice.stun);
    let mut engine = RelayEngine::new(
        role,
        room_code,
        local_guest_id,
        *secret,
        *prf_key,
        stun_server,
    );
    engine.start_gather((clock)());
    flush_udp(&socket, &mut engine);
    Ok((socket, engine, stun_server))
}

fn gather_candidates(
    socket: &UdpSocket,
    engine: &mut RelayEngine,
    clock: &Clock,
    stun_addr: Option<SocketAddr>,
) -> Vec<Candidate> {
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

    let mut cands = engine.local_candidates();
    if let Ok(local) = socket.local_addr() {
        if let Some(lan_ip) = detect_lan_ipv4(stun_addr) {
            let lan_addr = SocketAddr::new(IpAddr::V4(lan_ip), local.port());
            if is_valid_candidate_addr(lan_addr, CandidateKind::Host)
                && !cands.iter().any(|c| c.addr == lan_addr)
            {
                cands.push(Candidate {
                    kind: CandidateKind::Host,
                    addr: lan_addr,
                });
            }
        }
        if !cands.iter().any(|c| c.kind == CandidateKind::Srflx) {
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), local.port());
            if is_valid_candidate_addr(loopback, CandidateKind::Host)
                && !cands.iter().any(|c| c.addr == loopback)
            {
                cands.push(Candidate {
                    kind: CandidateKind::Host,
                    addr: loopback,
                });
            }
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

fn shared_tls_config() -> Result<ureq::tls::TlsConfig, String> {
    TLS_CONFIG
        .get_or_init(|| {
            let loaded = rustls_native_certs::load_native_certs();
            let certs: Vec<ureq::tls::Certificate<'static>> = loaded
                .certs
                .into_iter()
                .map(|c| ureq::tls::Certificate::from_der(c.as_ref()).to_owned())
                .collect();
            if certs.is_empty() {
                return Err("no OS root TLS certificates found for HTTPS signaling".into());
            }
            // `ring` builds cleanly without CMake/NASM (`aws-lc-rs`) and passes `cargo-deny`.
            #[allow(deprecated)]
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            Ok(ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::Rustls)
                .unversioned_rustls_crypto_provider(provider)
                .root_certs(ureq::tls::RootCerts::new_with_certs(&certs))
                .build())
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

fn poll_room(agent: &ureq::Agent, url: &str, bearer: &str) -> Result<PollResp, PollError> {
    let mut resp = agent
        .get(url)
        .header(REQUIRED_HEADER_NAME, REQUIRED_HEADER_VALUE)
        .header("Authorization", &format!("Bearer {bearer}"))
        .config()
        .http_status_as_error(false)
        .build()
        .call()
        .map_err(|_| PollError::Retryable { retry_after: None })?;
    let status = resp.status().as_u16();
    if (200..300).contains(&status) {
        return resp
            .body_mut()
            .with_config()
            .limit(MAX_JSON_BODY_BYTES)
            .read_json::<PollResp>()
            .map_err(|_| PollError::Retryable { retry_after: None });
    }
    if matches!(status, 401 | 403 | 404) {
        return Err(PollError::Permanent(status));
    }
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());
    Err(PollError::Retryable { retry_after })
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
