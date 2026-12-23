//! End-to-end verification of `kjk`'s $0 STUN join-code UDP hole-punching stack
//! (`crates/net/src/io/relay.rs`, `stun.rs`, `relay_peer.rs`):
//! 1. Runs all deterministic sans-IO `net::relay_probes::probes()`.
//! 2. Spins up an in-process signaling server (matching `services/relay-signal/`,
//!    requiring `X-KJK-Relay: 1`, with the host's WebSocket that receives each
//!    guest the moment it is ready) and a loopback UDP STUN server, then runs
//!    full `io::Relay` host + guest sessions through `Socket` and
//!    `net::handshake` with E2E X25519 + ChaCha20-Poly1305 encryption.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use net::handshake::{self, Credentials};
use net::io::{Clock, Relay, RelayConfig, Socket, Waker};
use net::relay_peer::RouteKind;
use net::stun;
use net::{NetTime, Peer, Transport};
use tungstenite::protocol::Role;
use tungstenite::{Message, WebSocket};

#[test]
fn relay_sans_io_probes() {
    approved_tests::init_stage_plugins();
    let probes = net::relay_probes::probes();
    let failures: Vec<String> = probes
        .list
        .iter()
        .filter(|p| !p.pass)
        .map(|p| format!("{}: expected {} ({})", p.name, p.expect, p.detail))
        .collect();
    assert!(
        failures.is_empty(),
        "relay probes failed:\n{}",
        failures.join("\n")
    );
    assert!(
        probes.list.len() >= 6,
        "expected at least 6 relay probes, got {}",
        probes.list.len()
    );
}

struct LoopbackStun {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LoopbackStun {
    fn start() -> Self {
        let server_sock = UdpSocket::bind("127.0.0.1:0").expect("bind loopback STUN");
        server_sock
            .set_read_timeout(Some(Duration::from_millis(20)))
            .expect("set_read_timeout");
        let addr = server_sock.local_addr().expect("local_addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = Arc::clone(&stop);

        let handle = std::thread::spawn(move || {
            let mut buf = [0u8; 512];
            while !stop_t.load(Ordering::Relaxed) {
                let (len, from) = match server_sock.recv_from(&mut buf) {
                    Ok(got) => got,
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                        continue;
                    }
                    Err(_) => break,
                };
                if let Ok(msg) = stun::decode_message(&buf[..len])
                    && msg.msg_type == stun::BINDING_REQUEST
                {
                    let resp = stun::encode_binding_success(msg.tx_id, from);
                    let _ = server_sock.send_to(&resp, from);
                }
            }
        });

        Self {
            addr,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for LoopbackStun {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

const HOST_TOKEN_BYTE: &str = "aa";

/// A guest that posted its addresses, and the message the host is sent.
struct ReadyGuest {
    ready_seq: u64,
    message: String,
}

#[derive(Default)]
struct MockRoom {
    host_pubkey: String,
    host_candidates: serde_json::Value,
    next_guest: u64,
    next_ready_seq: u64,
    guests: BTreeMap<u64, Option<ReadyGuest>>,
    /// The queue of the host's open WebSocket.
    host: Option<Sender<String>>,
}

/// What the mock signaling server saw, for the tests to check.
struct SignalLog {
    deleted_rooms: AtomicU64,
    header_checked: AtomicBool,
    host_connections: AtomicU64,
    /// The `after` cursor of the last host connection.
    last_after: AtomicU64,
    /// The highest `ready_seq` the host acknowledged.
    acked: AtomicU64,
    /// Set by a test: the server cuts the host's open connection.
    drop_host: AtomicBool,
}

type Rooms = Arc<Mutex<BTreeMap<String, MockRoom>>>;

/// One parsed HTTP request.
struct Request {
    method: String,
    path: String,
    query: String,
    has_client_header: bool,
    bearer: Option<String>,
    websocket_key: Option<String>,
    body: Vec<u8>,
}

fn read_request(stream: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return None;
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let mut request = Request {
        method,
        path: path.to_string(),
        query: query.to_string(),
        has_client_header: false,
        bearer: None,
        websocket_key: None,
        body: Vec::new(),
    };
    let mut content_len = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let v = v.trim();
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("x-kjk-relay") && v == "1" {
                request.has_client_header = true;
            } else if k.eq_ignore_ascii_case("authorization") {
                request.bearer = v.strip_prefix("Bearer ").map(str::to_string);
            } else if k.eq_ignore_ascii_case("sec-websocket-key") {
                request.websocket_key = Some(v.to_string());
            }
        }
    }
    request.body = vec![0u8; content_len];
    if content_len > 0 {
        let _ = reader.read_exact(&mut request.body);
    }
    Some(request)
}

fn respond(mut stream: TcpStream, status: u16, body: serde_json::Value) {
    let payload = body.to_string();
    let header = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(payload.as_bytes());
    let _ = stream.flush();
}

fn error(status: u16, text: &str) -> (u16, serde_json::Value) {
    (status, serde_json::json!({ "error": text }))
}

struct LoopbackSignal {
    base_url: String,
    stop: Arc<AtomicBool>,
    log: Arc<SignalLog>,
    handle: Option<JoinHandle<()>>,
}

impl LoopbackSignal {
    fn start(stun_addr: SocketAddr) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback signal");
        listener.set_nonblocking(true).expect("set_nonblocking");
        let addr = listener.local_addr().expect("local_addr");
        let stop = Arc::new(AtomicBool::new(false));
        let log = Arc::new(SignalLog {
            deleted_rooms: AtomicU64::new(0),
            header_checked: AtomicBool::new(true),
            host_connections: AtomicU64::new(0),
            last_after: AtomicU64::new(0),
            acked: AtomicU64::new(0),
            drop_host: AtomicBool::new(false),
        });
        let rooms: Rooms = Arc::new(Mutex::new(BTreeMap::new()));
        let next_code = Arc::new(AtomicUsize::new(0));

        let stop_t = Arc::clone(&stop);
        let log_t = Arc::clone(&log);
        let handle = std::thread::spawn(move || {
            while !stop_t.load(Ordering::Relaxed) {
                let (stream, _) = match listener.accept() {
                    Ok(conn) => conn,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(_) => break,
                };
                // A thread per connection: the host's WebSocket stays open
                // while guests make their requests.
                let (stop, log, rooms, next_code) = (
                    Arc::clone(&stop_t),
                    Arc::clone(&log_t),
                    Arc::clone(&rooms),
                    Arc::clone(&next_code),
                );
                std::thread::spawn(move || {
                    serve_connection(stream, stun_addr, &stop, &log, &rooms, &next_code);
                });
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            stop,
            log,
            handle: Some(handle),
        }
    }
}

fn serve_connection(
    stream: TcpStream,
    stun_addr: SocketAddr,
    stop: &AtomicBool,
    log: &SignalLog,
    rooms: &Rooms,
    next_code: &AtomicUsize,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let Some(request) = read_request(&stream) else {
        return;
    };
    if request.path.starts_with("/v1/") && !request.has_client_header {
        log.header_checked.store(false, Ordering::Relaxed);
    }
    if request.has_client_header
        && request.method == "GET"
        && let Some(code) = request
            .path
            .strip_prefix("/v1/rooms/")
            .and_then(|rest| rest.strip_suffix("/host/ws"))
    {
        return serve_host_socket(stream, &request, code, stop, log, rooms);
    }
    let ice = serde_json::json!({
        "stun": stun_addr.to_string(),
        "stun_servers": [stun_addr.to_string()],
    });
    let codes = ["K7P-4MX", "M8N-2QR"];

    let (status, body) = if !request.has_client_header {
        error(403, "missing header")
    } else if request.method == "POST" && request.path == "/v1/rooms" {
        let code = codes[next_code.fetch_add(1, Ordering::Relaxed) % codes.len()].to_string();
        rooms.lock().unwrap().insert(
            code.clone(),
            MockRoom {
                host_candidates: serde_json::json!([]),
                next_guest: 1,
                next_ready_seq: 1,
                ..MockRoom::default()
            },
        );
        (
            201,
            serde_json::json!({
                "code": code,
                "host_token": HOST_TOKEN_BYTE.repeat(32),
                "ice": ice
            }),
        )
    } else if let Some(rest) = request.path.strip_prefix("/v1/rooms/") {
        let mut segs = rest.split('/');
        let code = segs.next().unwrap_or("");
        let action = segs.next().unwrap_or("");
        let body: serde_json::Value =
            serde_json::from_slice(&request.body).unwrap_or(serde_json::Value::Null);
        let mut map = rooms.lock().unwrap();
        if request.method == "DELETE" && action.is_empty() {
            // Dropping the room drops the host's queue, which closes its
            // WebSocket.
            match map.remove(code) {
                Some(_) => {
                    log.deleted_rooms.fetch_add(1, Ordering::Relaxed);
                    (200, serde_json::json!({ "ok": true }))
                }
                None => error(404, "not found"),
            }
        } else {
            match (request.method.as_str(), action, map.get_mut(code)) {
                (_, _, None) => error(404, "not found"),
                ("PUT", "host", Some(room)) => {
                    room.host_pubkey = body["pubkey"].as_str().unwrap_or("").to_string();
                    room.host_candidates = body["candidates"].clone();
                    (200, serde_json::json!({ "ok": true }))
                }
                ("POST", "join", Some(room)) => {
                    let gid = room.next_guest;
                    room.next_guest += 1;
                    room.guests.insert(gid, None);
                    (
                        200,
                        serde_json::json!({
                            "code": code,
                            "guest_id": gid,
                            "guest_token": "bb".repeat(32),
                            "host_pubkey": room.host_pubkey,
                            "host_candidates": room.host_candidates,
                            "ice": ice
                        }),
                    )
                }
                ("POST", "guests", Some(room)) => {
                    let gid: u64 = segs.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                    let ready_seq = room.next_ready_seq;
                    match room.guests.get_mut(&gid) {
                        Some(slot) => {
                            room.next_ready_seq += 1;
                            let message = serde_json::json!({
                                "type": "guest",
                                "guest_id": gid,
                                "ready_seq": ready_seq,
                                "pubkey": body["pubkey"],
                                "candidates": body["candidates"],
                            })
                            .to_string();
                            if let Some(host) = &room.host {
                                let _ = host.send(message.clone());
                            }
                            *slot = Some(ReadyGuest { ready_seq, message });
                            (200, serde_json::json!({ "ok": true }))
                        }
                        None => error(404, "not found"),
                    }
                }
                _ => error(404, "not found"),
            }
        }
    } else {
        error(404, "not found")
    };
    respond(stream, status, body);
}

/// The host's WebSocket: the backlog of ready guests after the cursor, then
/// each new guest the moment it is ready. Reads the host's acks and address
/// updates.
fn serve_host_socket(
    mut stream: TcpStream,
    request: &Request,
    code: &str,
    stop: &AtomicBool,
    log: &SignalLog,
    rooms: &Rooms,
) {
    let after: u64 = request
        .query
        .split('&')
        .find_map(|p| p.strip_prefix("after="))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let Some(key) = &request.websocket_key else {
        return respond(
            stream,
            426,
            serde_json::json!({ "error": "expected a websocket" }),
        );
    };
    let (queue, backlog) = {
        let mut map = rooms.lock().unwrap();
        let Some(room) = map.get_mut(code) else {
            return respond(stream, 404, serde_json::json!({ "error": "not found" }));
        };
        if request.bearer.as_deref() != Some(HOST_TOKEN_BYTE.repeat(32).as_str()) {
            return respond(stream, 403, serde_json::json!({ "error": "invalid token" }));
        }
        let (tx, rx) = mpsc::channel();
        room.host = Some(tx);
        let mut backlog: Vec<(u64, String)> = room
            .guests
            .values()
            .flatten()
            .filter(|g| g.ready_seq > after)
            .map(|g| (g.ready_seq, g.message.clone()))
            .collect();
        backlog.sort();
        (rx, backlog)
    };
    let accept = tungstenite::handshake::derive_accept_key(key.as_bytes());
    let upgrade = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    if stream.write_all(upgrade.as_bytes()).is_err() {
        return;
    }
    let _ = stream.set_read_timeout(Some(Duration::from_millis(20)));
    log.host_connections.fetch_add(1, Ordering::Relaxed);
    log.last_after.store(after, Ordering::Relaxed);
    let mut ws = WebSocket::from_raw_socket(stream, Role::Server, None);
    for (_, message) in backlog {
        if ws.send(Message::text(message)).is_err() {
            return;
        }
    }
    loop {
        if stop.load(Ordering::Relaxed) || log.drop_host.swap(false, Ordering::Relaxed) {
            // Dropping the socket cuts the TCP connection without a close frame.
            return;
        }
        loop {
            match queue.try_recv() {
                Ok(message) => {
                    if ws.send(Message::text(message)).is_err() {
                        return;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        match ws.read() {
            Ok(Message::Text(text)) => {
                let value: serde_json::Value =
                    serde_json::from_str(text.as_str()).unwrap_or(serde_json::Value::Null);
                if value["type"] == "ack" {
                    log.acked
                        .fetch_max(value["seq"].as_u64().unwrap_or(0), Ordering::Relaxed);
                } else if value["type"] == "candidates"
                    && let Some(room) = rooms.lock().unwrap().get_mut(code)
                {
                    room.host_candidates = value["candidates"].clone();
                }
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
    }
}

impl Drop for LoopbackSignal {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn wall_clock(epoch: Instant) -> Clock {
    Arc::new(move || NetTime(epoch.elapsed().as_micros() as u64))
}

fn run_handshake_and_exchange(
    host_sock: &mut Socket,
    guest_sock: &mut Socket,
    host_peer: Peer,
    clock: &Clock,
    secret_msg: &[u8],
) -> (Peer, Vec<u8>) {
    let creds = Credentials {
        build: "test-build".into(),
        rules_edition: 0,
        combat_modes: Vec::new(),
        sync_capable: false,
        games: Vec::new(),
        name: "player".into(),
        reconnect: None,
        player: 0,
        client_mods: handshake::ClientModsSummary::default(),
        target: Default::default(),
    };
    let mut server = handshake::Server::new([0x5Au8; 32], None);
    let mut client =
        handshake::Client::new((clock)(), host_peer, 42, creds, None).expect("handshake client");
    let mut accepted_guest = None;
    let mut client_done = false;
    let deadline = Instant::now() + Duration::from_secs(5);

    while Instant::now() < deadline && !(accepted_guest.is_some() && client_done) {
        let now = (clock)();
        if let Some(bytes) = client.poll_transmit(now) {
            guest_sock.send(host_peer, &bytes);
        }
        while let Some(dgram) = host_sock.recv() {
            let outcome = server.receive(dgram.at, dgram.from, &dgram.bytes, |_, _, _| Ok(()));
            if let Some(reply) = outcome.reply {
                host_sock.send(dgram.from, &reply);
            }
            if matches!(outcome.event, handshake::Event::Accepted { .. }) {
                accepted_guest = Some(dgram.from);
            }
        }
        while let Some(dgram) = guest_sock.recv() {
            client.receive(dgram.at, dgram.from, &dgram.bytes);
        }
        if let Some(res) = client.outcome() {
            assert!(res.is_ok(), "handshake failed: {res:?}");
            client_done = true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    let guest_peer = accepted_guest.expect("server should accept guest over P2P code");
    assert!(
        client_done,
        "client should complete handshake over P2P code"
    );

    host_sock.send(guest_peer, secret_msg);
    let mut got_payload = None;
    let msg_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < msg_deadline && got_payload.is_none() {
        let _ = host_sock.recv();
        if let Some(dgram) = guest_sock.recv()
            && dgram.from == host_peer
            && dgram.bytes == secret_msg
        {
            got_payload = Some(dgram.bytes);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    (
        guest_peer,
        got_payload.expect("guest should receive payload"),
    )
}

#[test]
fn relay_live_direct_p2p_end_to_end() {
    approved_tests::init_stage_plugins();
    let secret_msg = b"kjk-secret-snapshot-payload-never-in-cleartext";
    let stun = LoopbackStun::start();
    let signal = LoopbackSignal::start(stun.addr);
    let epoch = Instant::now();
    let clock = wall_clock(epoch);

    // Reject non-localhost http:// URLs.
    assert!(RelayConfig::resolve(Some("http://evil.example")).is_err());

    {
        let cfg = RelayConfig::resolve(Some(&signal.base_url)).expect("resolve localhost url");
        let waker = Waker::new();
        let host_relay =
            Relay::host(cfg.clone(), 3, Arc::clone(&clock), waker).expect("host relay");
        let code = host_relay.code().to_string();
        let host_peer = Peer::Relay(net::encode_relay_code(&code).expect("encode code"));

        let guest_relay = Relay::join(&code, cfg, Arc::clone(&clock)).expect("join relay");
        let mut host_sock = Socket::relay(host_relay);
        let mut guest_sock = Socket::relay(guest_relay);

        let (guest_peer, got) = run_handshake_and_exchange(
            &mut host_sock,
            &mut guest_sock,
            host_peer,
            &clock,
            secret_msg,
        );
        assert_eq!(got, secret_msg);
        assert!(matches!(guest_peer, Peer::Relay(1)));
        let route = host_sock
            .relay_end()
            .expect("host relay")
            .peer_route(1)
            .expect("peer route");
        assert!(
            matches!(route, RouteKind::Direct(_)),
            "expected Direct P2P route on loopback, got {route:?}"
        );
    }

    assert!(signal.log.header_checked.load(Ordering::Relaxed));
    // Give the detached Drop DELETE thread a brief moment to complete.
    assert!(wait_until(Duration::from_secs(2), || {
        signal.log.deleted_rooms.load(Ordering::Relaxed) == 1
    }));
}

/// Waits up to `limit` for `done`.
fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    done()
}

/// Pumps the host until its relay is punching to `guest_id`, for up to `limit`.
fn host_hears(host_sock: &mut Socket, guest_id: u64, limit: Duration) -> bool {
    wait_until(limit, || {
        let _ = host_sock.recv();
        host_sock
            .relay_end()
            .and_then(|relay| relay.peer_route(guest_id))
            .is_some()
    })
}

/// The host hears about each guest over its WebSocket within a second. After
/// the server cuts the connection, the host reconnects and asks only for the
/// guests after the last one it has.
#[test]
fn relay_host_hears_guests_at_once_and_reconnects() {
    approved_tests::init_stage_plugins();
    let stun = LoopbackStun::start();
    let signal = LoopbackSignal::start(stun.addr);
    let clock = wall_clock(Instant::now());
    let cfg = RelayConfig::resolve(Some(&signal.base_url)).expect("resolve localhost url");
    let connections = || signal.log.host_connections.load(Ordering::Relaxed);
    {
        let host_relay =
            Relay::host(cfg.clone(), 4, Arc::clone(&clock), Waker::new()).expect("host relay");
        let code = host_relay.code().to_string();
        let mut host_sock = Socket::relay(host_relay);

        let _first = Relay::join(&code, cfg.clone(), Arc::clone(&clock)).expect("first guest");
        assert!(
            host_hears(&mut host_sock, 1, Duration::from_secs(1)),
            "the host should hear about the first guest within a second"
        );

        signal.log.drop_host.store(true, Ordering::Relaxed);
        assert!(
            wait_until(Duration::from_secs(5), || connections() == 2),
            "the host should reconnect after its connection is cut, connections={}",
            connections()
        );
        assert_eq!(
            signal.log.last_after.load(Ordering::Relaxed),
            1,
            "the reconnect should ask only for the guests after the first"
        );

        let _second = Relay::join(&code, cfg.clone(), Arc::clone(&clock)).expect("second guest");
        assert!(
            host_hears(&mut host_sock, 2, Duration::from_secs(1)),
            "the host should hear about the second guest within a second of the reconnect"
        );
        assert!(wait_until(Duration::from_secs(1), || {
            signal.log.acked.load(Ordering::Relaxed) == 2
        }));
        assert!(host_sock.relay_end().expect("host relay").room_alive());
    }
    assert!(wait_until(Duration::from_secs(2), || {
        signal.log.deleted_rooms.load(Ordering::Relaxed) == 1
    }));
}

/// Live end-to-end smoke test against production `https://relay.kjkengine.com`
/// (or `KJK_RELAY_URL`) and `stun.cloudflare.com:3478`.
/// Ignored by default so CI stays offline; run with:
/// `cargo test -p approved_tests --test relay_e2e relay_live_cloudflare_production -- --ignored --nocapture`
#[test]
#[ignore]
fn relay_live_cloudflare_production() {
    approved_tests::init_stage_plugins();
    let secret_msg = b"kjk-live-stun-p2p-smoke-test";
    let epoch = Instant::now();
    let clock = wall_clock(epoch);

    let cfg = RelayConfig::resolve(None).expect("resolve relay config");
    let t0 = Instant::now();
    let waker = Waker::new();
    let host_relay = Relay::host(cfg.clone(), 3, Arc::clone(&clock), waker).expect("host relay");
    let code = host_relay.code().to_string();
    println!(
        "[STUN P2P] host room {code} ready in {:?} (srflx={:?})",
        t0.elapsed(),
        host_relay.status().srflx
    );

    let host_peer = Peer::Relay(net::encode_relay_code(&code).expect("encode code"));
    let t_join = Instant::now();
    let guest_relay = Relay::join(&code, cfg, Arc::clone(&clock)).expect("join relay");
    println!(
        "[STUN P2P] guest joined {code} in {:?} (srflx={:?})",
        t_join.elapsed(),
        guest_relay.status().srflx
    );

    let mut host_sock = Socket::relay(host_relay);
    let mut guest_sock = Socket::relay(guest_relay);

    let t_hs = Instant::now();
    let (guest_peer, got) = run_handshake_and_exchange(
        &mut host_sock,
        &mut guest_sock,
        host_peer,
        &clock,
        secret_msg,
    );
    let hs_elapsed = t_hs.elapsed();
    assert_eq!(got, secret_msg);
    assert!(matches!(guest_peer, Peer::Relay(1)));

    let host_route = host_sock.relay_end().unwrap().peer_route(1);
    let guest_route = guest_sock
        .relay_end()
        .unwrap()
        .peer_route(net::encode_relay_code(&code).unwrap());

    let mut rtts_ms = Vec::new();
    for seq in 0u8..5 {
        let ping = [b'P', b'I', b'N', b'G', seq];
        let sent = Instant::now();
        guest_sock.send(host_peer, &ping);
        let mut got_echo = false;
        let dl = Instant::now() + Duration::from_secs(2);
        while Instant::now() < dl && !got_echo {
            if let Some(d) = host_sock.recv()
                && d.bytes == ping
            {
                host_sock.send(guest_peer, &ping);
            }
            if let Some(d) = guest_sock.recv()
                && d.bytes == ping
            {
                rtts_ms.push(sent.elapsed().as_secs_f64() * 1000.0);
                got_echo = true;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(got_echo, "ping {seq} timed out");
    }
    let avg_rtt: f64 = rtts_ms.iter().sum::<f64>() / rtts_ms.len() as f64;
    println!(
        "[STUN P2P] handshake + E2E ok in {:?}; host_route={host_route:?}, guest_route={guest_route:?}, avg_rtt={avg_rtt:.1}ms",
        hs_elapsed
    );
    assert!(matches!(host_route, Some(RouteKind::Direct(_))));
    assert!(matches!(guest_route, Some(RouteKind::Direct(_))));
}
