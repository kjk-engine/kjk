//! Join-code relay transport (`io::relay`): short room codes (`XXX-XXX`) backed
//! by the Cloudflare signaling Worker (`services/relay-signal/`) and Cloudflare
//! Realtime TURN (`turn.cloudflare.com:3478`) with direct UDP hole-punching
//! first and automatic TURN fallback.
//!
//! All gameplay datagrams are end-to-end encrypted (`relay_peer::PeerCrypto`).
//! The signaling Worker only sees room creation/join HTTP calls; once a guest
//! connects, all packets flow directly over UDP (or via TURN `ChannelData` on
//! strict/symmetric NATs) on a non-blocking UDP socket polled alongside `io::Udp`.

use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::Clock;
use super::udp::{SocketConfig, Waker, configure_raw_socket};
use crate::relay_peer::{
    Candidate, CandidateKind, MAX_RELAY_UDP, RelayEngine, RelayStatus, Role, RouteKind,
    decode_hex32, encode_hex32,
};
use crate::{Datagram, Peer, Transport, encode_relay_code, parse_relay_code};

/// Default signaling Worker URL baked into builds once deployed.
///
/// Deploy `services/relay-signal/` (`npx wrangler deploy`) and set this to your
/// Worker URL (e.g. `"https://kjk-relay-signal.<subdomain>.workers.dev"`), or
/// set `KJK_RELAY_URL` in the environment without recompiling.
pub const DEFAULT_RELAY_URL: &str = "";

/// Environment variable overriding [`DEFAULT_RELAY_URL`].
pub const RELAY_URL_ENV: &str = "KJK_RELAY_URL";
/// Environment variable forcing TURN-only routing (`1` or `true`).
pub const RELAY_ONLY_ENV: &str = "KJK_RELAY_ONLY";

const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const GATHER_POLL_SLEEP: Duration = Duration::from_millis(5);
const GATHER_WALL_CAP: Duration = Duration::from_millis(2500);
const HOST_POLL_INTERVAL: Duration = Duration::from_millis(1000);
const MAX_UDP_READS_PER_PUMP: usize = 256;

/// Configuration for opening a host or guest relay transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayConfig {
    /// Base URL of the signaling Worker (no trailing slash).
    pub signal_url: String,
    /// When true, skips STUN/direct hole-punching and forces TURN relay only
    /// (useful for IP privacy and testing TURN fallback).
    pub relay_only: bool,
}

impl RelayConfig {
    /// Reads configuration from `KJK_RELAY_URL` / `KJK_RELAY_ONLY` with fallback
    /// to [`DEFAULT_RELAY_URL`]. Returns `None` when no signaling URL is configured.
    pub fn from_env() -> Option<Self> {
        let url = std::env::var(RELAY_URL_ENV)
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let d = DEFAULT_RELAY_URL.trim().trim_end_matches('/');
                (!d.is_empty()).then(|| d.to_string())
            })?;
        Some(Self {
            signal_url: url,
            relay_only: env_relay_only(),
        })
    }

    /// Like [`Self::from_env`], returning an actionable error when no URL is configured.
    pub fn resolve(url_override: Option<&str>, relay_only_flag: bool) -> Result<Self, String> {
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
                    "no relay server URL configured (set {RELAY_URL_ENV} or deploy \
                     services/relay-signal/ and set DEFAULT_RELAY_URL)"
                )
            })?;
        Ok(Self {
            signal_url: url,
            relay_only: relay_only_flag || env_relay_only(),
        })
    }
}

fn env_relay_only() -> bool {
    std::env::var(RELAY_ONLY_ENV)
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

#[derive(Debug, Serialize, Deserialize)]
struct WireCandidate {
    kind: String,
    addr: String,
}

#[derive(Debug, Deserialize)]
struct WireIce {
    stun: String,
    turn: Option<String>,
    username: Option<String>,
    credential: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CreateRoomResp {
    code: String,
    host_token: String,
    ice: WireIce,
}

#[derive(Debug, Serialize)]
struct HostCandidatesReq {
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
}

#[derive(Debug, Deserialize)]
struct PolledGuest {
    guest_id: u64,
    pubkey: String,
    candidates: Vec<WireCandidate>,
}

struct JoinedGuest {
    guest_id: u64,
    pubkey: [u8; 32],
    candidates: Vec<Candidate>,
}

/// Live join-code relay transport implementing [`Transport`].
pub struct Relay {
    code: String,
    local: Peer,
    socket: UdpSocket,
    clock: Clock,
    engine: RelayEngine,
    recv_buf: Vec<u8>,
    new_guests: Option<Receiver<JoinedGuest>>,
    stop: Arc<AtomicBool>,
    poller: Option<JoinHandle<()>>,
    close_info: Option<(String, String, String)>,
}

impl Relay {
    /// Opens a hosted relay room, gathers STUN/TURN candidates, publishes them
    /// to the signaling Worker, and spawns a lightweight background thread to
    /// poll for incoming guests.
    pub fn host(config: RelayConfig, clock: Clock, waker: Waker) -> Result<Self, String> {
        let agent = build_http_agent()?;
        let create_url = format!("{}/v1/rooms", config.signal_url);
        let created: CreateRoomResp = post_json_empty(&agent, &create_url, None)?;

        let (socket, mut engine) =
            setup_engine(Role::Host, &created.ice, config.relay_only, &clock)?;
        let candidates = gather_candidates(&socket, &mut engine, &clock, config.relay_only);

        let host_url = format!("{}/v1/rooms/{}/host", config.signal_url, created.code);
        let req = HostCandidatesReq {
            pubkey: encode_hex32(&engine.local_pubkey()),
            candidates: to_wire_candidates(&candidates),
        };
        put_json(&agent, &host_url, Some(&created.host_token), &req)?;

        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let poll_base = config.signal_url.clone();
        let poll_code = created.code.clone();
        let poll_token = created.host_token.clone();
        let poller = std::thread::Builder::new()
            .name("kjk-relay-signal".into())
            .spawn(move || {
                let Ok(poll_agent) = build_http_agent() else {
                    return;
                };
                let mut after: u64 = 0;
                while !stop_thread.load(Ordering::Relaxed) {
                    let url = format!("{poll_base}/v1/rooms/{poll_code}/poll?after={after}");
                    if let Ok(resp) = get_json::<PollResp>(&poll_agent, &url, Some(&poll_token)) {
                        for g in resp.guests {
                            if g.guest_id > after {
                                after = g.guest_id;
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
                                waker.wake();
                            }
                        }
                    }
                    // Sleep in short slices so shutdown exits promptly.
                    let deadline = Instant::now() + HOST_POLL_INTERVAL;
                    while Instant::now() < deadline {
                        if stop_thread.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            })
            .map_err(|error| format!("relay poller thread: {error}"))?;

        let local = Peer::Relay(encode_relay_code(&created.code).unwrap_or(0));
        Ok(Self {
            code: created.code.clone(),
            local,
            socket,
            clock,
            engine,
            recv_buf: vec![0u8; MAX_RELAY_UDP + 1],
            new_guests: Some(rx),
            stop,
            poller: Some(poller),
            close_info: Some((config.signal_url, created.code, created.host_token)),
        })
    }

    /// Joins an existing relay room by short code (`XXX-XXX` or `code:XXX-XXX`).
    pub fn join(raw_code: &str, config: RelayConfig, clock: Clock) -> Result<Self, String> {
        let code = parse_relay_code(raw_code)
            .ok_or_else(|| format!("{raw_code}: not a valid join code (expected XXX-XXX)"))?;
        let host_peer_id = encode_relay_code(&code)
            .ok_or_else(|| format!("{code}: could not encode join code"))?;

        let agent = build_http_agent()?;
        let join_url = format!("{}/v1/rooms/{code}/join", config.signal_url);
        let joined: JoinRoomResp = post_json_empty(&agent, &join_url, None)?;
        let host_pubkey = decode_hex32(&joined.host_pubkey)
            .ok_or_else(|| "signaling server returned invalid host public key".to_string())?;
        let host_candidates = from_wire_candidates(&joined.host_candidates);

        let (socket, mut engine) =
            setup_engine(Role::Guest, &joined.ice, config.relay_only, &clock)?;
        let candidates = gather_candidates(&socket, &mut engine, &clock, config.relay_only);

        let cand_url = format!(
            "{}/v1/rooms/{code}/guests/{}/candidates",
            config.signal_url, joined.guest_id
        );
        let req = HostCandidatesReq {
            pubkey: encode_hex32(&engine.local_pubkey()),
            candidates: to_wire_candidates(&candidates),
        };
        post_json(&agent, &cand_url, Some(&joined.guest_token), &req)?;

        let now = (clock)();
        engine.add_peer(now, host_peer_id, host_pubkey, &host_candidates);
        flush_udp(&socket, &mut engine);

        Ok(Self {
            code,
            local: Peer::Relay(joined.guest_id),
            socket,
            clock,
            engine,
            recv_buf: vec![0u8; MAX_RELAY_UDP + 1],
            new_guests: None,
            stop: Arc::new(AtomicBool::new(false)),
            poller: None,
            close_info: None,
        })
    }

    /// The room's short join code (`XXX-XXX`).
    pub fn code(&self) -> &str {
        &self.code
    }

    /// Active route for `peer_id` (`Direct`, `Turn`, or `Connecting`).
    pub fn peer_route(&self, peer_id: u64) -> Option<RouteKind> {
        self.engine.peer_route(peer_id)
    }

    /// Diagnostic status snapshot (STUN/TURN addresses and per-peer routes).
    pub fn status(&self) -> RelayStatus {
        self.engine.status()
    }

    /// Underlying UDP socket so `Socket::wait` can sleep on it directly.
    pub(super) fn raw_socket(&self) -> &UdpSocket {
        &self.socket
    }

    /// Drains newly polled guests, reads incoming UDP datagrams, drives timers,
    /// and flushes outbound UDP packets.
    fn pump(&mut self) {
        let now = (self.clock)();
        if let Some(rx) = &self.new_guests {
            while let Ok(guest) = rx.try_recv() {
                self.engine
                    .add_peer(now, guest.guest_id, guest.pubkey, &guest.candidates);
            }
        }
        for _ in 0..MAX_UDP_READS_PER_PUMP {
            match self.socket.recv_from(&mut self.recv_buf) {
                Ok((len, from)) if len <= MAX_RELAY_UDP => {
                    let at = (self.clock)();
                    self.engine.on_udp(at, from, &self.recv_buf[..len]);
                }
                Ok(_) => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        self.engine.poll_timers((self.clock)());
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
        let now = (self.clock)();
        self.engine.send_app(now, peer_id, bytes);
        flush_udp(&self.socket, &mut self.engine);
    }

    fn recv(&mut self) -> Option<Datagram> {
        self.pump();
        self.engine.recv_app()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.engine.deallocate();
        flush_udp(&self.socket, &mut self.engine);
        if let Some(handle) = self.poller.take() {
            let _ = handle.join();
        }
        if let Some((base, code, token)) = self.close_info.take()
            && let Ok(agent) = build_http_agent()
        {
            let url = format!("{base}/v1/rooms/{code}");
            let _ = agent
                .delete(&url)
                .header("Authorization", &format!("Bearer {token}"))
                .call();
        }
    }
}

fn setup_engine(
    role: Role,
    ice: &WireIce,
    relay_only: bool,
    clock: &Clock,
) -> Result<(UdpSocket, RelayEngine), String> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .map_err(|err| format!("bind relay UDP socket: {err}"))?;
    socket
        .set_nonblocking(true)
        .map_err(|err| format!("configure relay UDP socket: {err}"))?;
    configure_raw_socket(&socket, SocketConfig::host(4));

    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|err| format!("random key generation failed: {err}"))?;
    let mut seed_bytes = [0u8; 8];
    getrandom::fill(&mut seed_bytes)
        .map_err(|err| format!("random seed generation failed: {err}"))?;
    let tx_seed = u64::from_le_bytes(seed_bytes);

    let stun_server = if relay_only {
        None
    } else {
        resolve_ipv4(&ice.stun)
    };
    let turn_server = ice.turn.as_deref().and_then(resolve_ipv4);
    let turn_creds = match (&ice.username, &ice.credential) {
        (Some(u), Some(p)) if !u.is_empty() && !p.is_empty() => Some((u.clone(), p.clone())),
        _ => None,
    };

    if relay_only && (turn_server.is_none() || turn_creds.is_none()) {
        return Err(
            "relay-only mode requested, but the signaling server returned no TURN credentials"
                .into(),
        );
    }

    let mut engine = RelayEngine::new(
        role,
        secret,
        tx_seed,
        stun_server,
        turn_server,
        turn_creds,
        relay_only,
    );
    engine.start_gather((clock)());
    flush_udp(&socket, &mut engine);
    Ok((socket, engine))
}

fn gather_candidates(
    socket: &UdpSocket,
    engine: &mut RelayEngine,
    clock: &Clock,
    relay_only: bool,
) -> Vec<Candidate> {
    let started = Instant::now();
    let mut buf = vec![0u8; MAX_RELAY_UDP + 1];
    while started.elapsed() < GATHER_WALL_CAP {
        loop {
            match socket.recv_from(&mut buf) {
                Ok((len, from)) if len <= MAX_RELAY_UDP => {
                    engine.on_udp((clock)(), from, &buf[..len]);
                }
                Ok(_) => {}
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
        std::thread::sleep(GATHER_POLL_SLEEP);
    }

    let mut cands = engine.local_candidates();
    // In non-relay-only mode, also advertise our LAN IP (and loopback if STUN
    // was unreachable) so two machines on the same LAN or localhost connect directly.
    if !relay_only && let Ok(local) = socket.local_addr() {
        if let Some(lan_ip) = detect_lan_ipv4() {
            let lan_addr = SocketAddr::new(IpAddr::V4(lan_ip), local.port());
            if !cands.iter().any(|c| c.addr == lan_addr) {
                cands.push(Candidate {
                    kind: CandidateKind::Host,
                    addr: lan_addr,
                });
            }
        }
        if !cands.iter().any(|c| c.kind == CandidateKind::Srflx) {
            let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), local.port());
            if !cands.iter().any(|c| c.addr == loopback) {
                cands.push(Candidate {
                    kind: CandidateKind::Host,
                    addr: loopback,
                });
            }
        }
    }
    cands
}

fn detect_lan_ipv4() -> Option<Ipv4Addr> {
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    probe.connect("192.168.255.255:9").ok()?;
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
            Some(Candidate { kind, addr })
        })
        .collect()
}

fn build_http_agent() -> Result<ureq::Agent, String> {
    let certs: Vec<ureq::tls::Certificate<'static>> = rustls_native_certs::load_native_certs()
        .certs
        .into_iter()
        .map(|c| ureq::tls::Certificate::from_der(c.as_ref()).to_owned())
        .collect();
    // `ring` builds cleanly without CMake/NASM (`aws-lc-rs`) and passes `cargo-deny`.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(provider)
        .root_certs(ureq::tls::RootCerts::new_with_certs(&certs))
        .build();
    Ok(ureq::Agent::config_builder()
        .timeout_global(Some(HTTP_TIMEOUT))
        .tls_config(tls)
        .build()
        .new_agent())
}

fn post_json_empty<R: for<'de> Deserialize<'de>>(
    agent: &ureq::Agent,
    url: &str,
    bearer: Option<&str>,
) -> Result<R, String> {
    let mut req = agent.post(url);
    if let Some(tok) = bearer {
        req = req.header("Authorization", &format!("Bearer {tok}"));
    }
    let mut resp = req
        .send_empty()
        .map_err(|err| format_http_error(url, err))?;
    resp.body_mut()
        .read_json::<R>()
        .map_err(|err| format!("decode {url}: {err}"))
}

fn post_json<T: Serialize>(
    agent: &ureq::Agent,
    url: &str,
    bearer: Option<&str>,
    body: &T,
) -> Result<(), String> {
    let mut req = agent.post(url);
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
    let mut req = agent.put(url);
    if let Some(tok) = bearer {
        req = req.header("Authorization", &format!("Bearer {tok}"));
    }
    req.send_json(body)
        .map_err(|err| format_http_error(url, err))?;
    Ok(())
}

fn get_json<R: for<'de> Deserialize<'de>>(
    agent: &ureq::Agent,
    url: &str,
    bearer: Option<&str>,
) -> Result<R, String> {
    let mut req = agent.get(url);
    if let Some(tok) = bearer {
        req = req.header("Authorization", &format!("Bearer {tok}"));
    }
    let mut resp = req.call().map_err(|err| format_http_error(url, err))?;
    resp.body_mut()
        .read_json::<R>()
        .map_err(|err| format!("decode {url}: {err}"))
}

fn format_http_error(url: &str, err: ureq::Error) -> String {
    match err {
        ureq::Error::StatusCode(404) => "room code not found or expired".into(),
        ureq::Error::StatusCode(409) => "host is still initializing; try again in a moment".into(),
        ureq::Error::StatusCode(429) => {
            "too many relay requests; wait a moment and try again".into()
        }
        ureq::Error::StatusCode(503) => {
            "relay service temporarily at capacity; try direct IP or Steam".into()
        }
        other => format!("relay signaling ({url}): {other}"),
    }
}
