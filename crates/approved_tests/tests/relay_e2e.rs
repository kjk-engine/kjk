//! End-to-end verification of `kjk`'s join-code relay stack (`crates/net/src/io/relay.rs`,
//! `stun_turn.rs`, `relay_peer.rs`):
//! 1. Runs all deterministic sans-IO `net::probes::relay_probes()`.
//! 2. Spins up a real in-process HTTP signaling server (matching `services/relay-signal/`)
//!    and a real loopback UDP STUN+TURN server, then runs full `io::Relay` host + guest
//!    sessions through `Socket` and `net::handshake` in both Direct P2P and forced TURN
//!    (`relay_only`) modes.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use net::handshake::{self, Credentials};
use net::io::{Clock, Relay, RelayConfig, Socket, Waker};
use net::relay_peer::RouteKind;
use net::stun_turn::{self, AuthParams};
use net::{NetTime, Peer, Transport};

#[test]
fn relay_sans_io_probes() {
    let probes = net::probes::relay_probes();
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
        probes.list.len() >= 7,
        "expected at least 7 relay probes, got {}",
        probes.list.len()
    );
}

struct LoopbackTurn {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    relayed_packets: Arc<AtomicU64>,
    deallocated: Arc<AtomicU64>,
    saw_plaintext: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LoopbackTurn {
    fn start(secret_plaintext: &'static [u8]) -> Self {
        let server_sock = UdpSocket::bind("127.0.0.1:0").expect("bind loopback TURN");
        server_sock
            .set_read_timeout(Some(Duration::from_millis(20)))
            .expect("set_read_timeout");
        let addr = server_sock.local_addr().expect("local_addr");
        let stop = Arc::new(AtomicBool::new(false));
        let relayed_packets = Arc::new(AtomicU64::new(0));
        let deallocated = Arc::new(AtomicU64::new(0));
        let saw_plaintext = Arc::new(AtomicBool::new(false));

        let stop_t = Arc::clone(&stop);
        let relayed_t = Arc::clone(&relayed_packets);
        let dealloc_t = Arc::clone(&deallocated);
        let plain_t = Arc::clone(&saw_plaintext);

        let handle = std::thread::spawn(move || {
            let realm = "cloudflare.com".to_string();
            let nonce = "loopback-nonce".to_string();
            let password = "turn-password".to_string();
            let mut next_relayed_port = 45_000u16;
            let mut allocs: BTreeMap<SocketAddr, SocketAddr> = BTreeMap::new();
            let mut by_relayed: BTreeMap<SocketAddr, SocketAddr> = BTreeMap::new();
            let mut channels: BTreeMap<(SocketAddr, u16), SocketAddr> = BTreeMap::new();
            let mut rev_channels: BTreeMap<(SocketAddr, SocketAddr), u16> = BTreeMap::new();
            let mut buf = [0u8; 2048];

            while !stop_t.load(Ordering::Relaxed) {
                let (len, from) = match server_sock.recv_from(&mut buf) {
                    Ok(got) => got,
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                        continue;
                    }
                    Err(_) => break,
                };
                let pkt = &buf[..len];

                if let Some((chan, payload)) = stun_turn::decode_channel_data(pkt) {
                    if !secret_plaintext.is_empty()
                        && payload
                            .windows(secret_plaintext.len())
                            .any(|w| w == secret_plaintext)
                    {
                        plain_t.store(true, Ordering::Relaxed);
                    }
                    if let (Some(&src_relayed), Some(&target)) =
                        (allocs.get(&from), channels.get(&(from, chan)))
                        && let Some(&dst_client) = by_relayed.get(&target)
                    {
                        relayed_t.fetch_add(1, Ordering::Relaxed);
                        if let Some(&dst_chan) = rev_channels.get(&(dst_client, src_relayed)) {
                            if let Some(framed) = stun_turn::encode_channel_data(dst_chan, payload)
                            {
                                let _ = server_sock.send_to(&framed, dst_client);
                            }
                        } else {
                            let ind =
                                stun_turn::encode_data_indication([7u8; 12], src_relayed, payload);
                            let _ = server_sock.send_to(&ind, dst_client);
                        }
                    }
                    continue;
                }

                let Ok(msg) = stun_turn::decode_message(pkt) else {
                    continue;
                };
                match msg.msg_type {
                    stun_turn::BINDING_REQUEST => {
                        let resp = stun_turn::encode_binding_success(msg.tx_id, from);
                        let _ = server_sock.send_to(&resp, from);
                    }
                    stun_turn::ALLOCATE_REQUEST => {
                        if msg.username.is_none() {
                            let resp = stun_turn::encode_error_401(
                                stun_turn::ALLOCATE_ERROR,
                                msg.tx_id,
                                &realm,
                                &nonce,
                            );
                            let _ = server_sock.send_to(&resp, from);
                        } else {
                            let auth = AuthParams {
                                username: msg.username.unwrap_or_else(String::new),
                                password: password.clone(),
                                realm: realm.clone(),
                                nonce: nonce.clone(),
                            };
                            if stun_turn::verify_message_integrity(pkt, &auth) {
                                let relayed = *allocs.entry(from).or_insert_with(|| {
                                    let port = next_relayed_port;
                                    next_relayed_port += 1;
                                    let r = SocketAddr::from(([127, 0, 0, 1], port));
                                    by_relayed.insert(r, from);
                                    r
                                });
                                let resp = stun_turn::encode_allocate_success(
                                    msg.tx_id, relayed, from, 600,
                                );
                                let _ = server_sock.send_to(&resp, from);
                            }
                        }
                    }
                    stun_turn::REFRESH_REQUEST => {
                        let life = msg.lifetime.unwrap_or(600);
                        if life == 0 {
                            dealloc_t.fetch_add(1, Ordering::Relaxed);
                        }
                        let resp = stun_turn::encode_refresh_success(msg.tx_id, life);
                        let _ = server_sock.send_to(&resp, from);
                    }
                    stun_turn::CREATE_PERMISSION_REQUEST => {
                        let resp = stun_turn::encode_empty_success(
                            stun_turn::CREATE_PERMISSION_SUCCESS,
                            msg.tx_id,
                        );
                        let _ = server_sock.send_to(&resp, from);
                    }
                    stun_turn::CHANNEL_BIND_REQUEST => {
                        if let (Some(chan), Some(peer)) = (msg.channel_number, msg.peer_addr) {
                            channels.insert((from, chan), peer);
                            rev_channels.insert((from, peer), chan);
                            let resp = stun_turn::encode_empty_success(
                                stun_turn::CHANNEL_BIND_SUCCESS,
                                msg.tx_id,
                            );
                            let _ = server_sock.send_to(&resp, from);
                        }
                    }
                    _ => {}
                }
            }
        });

        Self {
            addr,
            stop,
            relayed_packets,
            deallocated,
            saw_plaintext,
            handle: Some(handle),
        }
    }
}

impl Drop for LoopbackTurn {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct MockRoom {
    host_token: String,
    host_pubkey: String,
    host_candidates: serde_json::Value,
    next_guest: u64,
    guests: BTreeMap<u64, (String, Option<(String, serde_json::Value)>)>,
}

struct LoopbackSignal {
    base_url: String,
    stop: Arc<AtomicBool>,
    deleted_rooms: Arc<AtomicU64>,
    handle: Option<JoinHandle<()>>,
}

impl LoopbackSignal {
    fn start(turn_addr: SocketAddr) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback signal");
        listener.set_nonblocking(true).expect("set_nonblocking");
        let addr = listener.local_addr().expect("local_addr");
        let stop = Arc::new(AtomicBool::new(false));
        let deleted_rooms = Arc::new(AtomicU64::new(0));
        let rooms: Arc<Mutex<BTreeMap<String, MockRoom>>> = Arc::new(Mutex::new(BTreeMap::new()));

        let stop_t = Arc::clone(&stop);
        let del_t = Arc::clone(&deleted_rooms);
        let rooms_t = Arc::clone(&rooms);
        let mut next_code = 0usize;
        let codes = ["K7P-4MX", "M8N-2QR", "W3Z-9TV"];

        let handle = std::thread::spawn(move || {
            while !stop_t.load(Ordering::Relaxed) {
                let (mut stream, _) = match listener.accept() {
                    Ok(conn) => conn,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(_) => break,
                };
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
                let mut req_line = String::new();
                if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
                    continue;
                }
                let parts: Vec<&str> = req_line.split_whitespace().collect();
                if parts.len() < 2 {
                    continue;
                }
                let method = parts[0].to_string();
                let target = parts[1].to_string();
                let mut content_len = 0usize;
                let mut auth_header = None;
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
                        if k.eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse().unwrap_or(0);
                        } else if k.eq_ignore_ascii_case("authorization") {
                            auth_header = Some(v.trim().to_string());
                        }
                    }
                }
                let mut body = vec![0u8; content_len];
                if content_len > 0 {
                    let _ = reader.read_exact(&mut body);
                }
                let _ = auth_header;

                let (path, query) = target.split_once('?').unwrap_or((&target, ""));
                let ice = serde_json::json!({
                    "stun": turn_addr.to_string(),
                    "turn": turn_addr.to_string(),
                    "username": "loopback-user",
                    "credential": "turn-password",
                    "ttl": 14400
                });

                let (status, resp_json) = if method == "POST" && path == "/v1/rooms" {
                    let code = codes[next_code % codes.len()].to_string();
                    next_code += 1;
                    let token = "aa".repeat(32);
                    rooms_t.lock().unwrap().insert(
                        code.clone(),
                        MockRoom {
                            host_token: token.clone(),
                            host_pubkey: String::new(),
                            host_candidates: serde_json::json!([]),
                            next_guest: 1,
                            guests: BTreeMap::new(),
                        },
                    );
                    (
                        201,
                        serde_json::json!({
                            "code": code,
                            "host_token": token,
                            "expires_in": 10800,
                            "ice": ice
                        }),
                    )
                } else if let Some(rest) = path.strip_prefix("/v1/rooms/") {
                    let mut segs = rest.split('/');
                    let code = segs.next().unwrap_or("");
                    let action = segs.next().unwrap_or("");
                    let mut map = rooms_t.lock().unwrap();
                    match (method.as_str(), action) {
                        ("PUT", "host") => {
                            let val: serde_json::Value =
                                serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
                            if let Some(room) = map.get_mut(code) {
                                room.host_pubkey = val["pubkey"].as_str().unwrap_or("").to_string();
                                room.host_candidates = val["candidates"].clone();
                                (200, serde_json::json!({ "ok": true }))
                            } else {
                                (404, serde_json::json!({ "error": "not found" }))
                            }
                        }
                        ("POST", "join") => {
                            if let Some(room) = map.get_mut(code) {
                                let gid = room.next_guest;
                                room.next_guest += 1;
                                let gtok = "bb".repeat(32);
                                room.guests.insert(gid, (gtok.clone(), None));
                                (
                                    200,
                                    serde_json::json!({
                                        "code": code,
                                        "guest_id": gid,
                                        "guest_token": gtok,
                                        "host_pubkey": room.host_pubkey,
                                        "host_candidates": room.host_candidates,
                                        "ice": ice
                                    }),
                                )
                            } else {
                                (404, serde_json::json!({ "error": "not found" }))
                            }
                        }
                        ("POST", "guests") => {
                            let gid: u64 = segs.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                            let val: serde_json::Value =
                                serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
                            if let Some(room) = map.get_mut(code)
                                && let Some(slot) = room.guests.get_mut(&gid)
                            {
                                slot.1 = Some((
                                    val["pubkey"].as_str().unwrap_or("").to_string(),
                                    val["candidates"].clone(),
                                ));
                                (200, serde_json::json!({ "ok": true }))
                            } else {
                                (404, serde_json::json!({ "error": "not found" }))
                            }
                        }
                        ("GET", "poll") => {
                            let after: u64 = query
                                .strip_prefix("after=")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0);
                            if let Some(room) = map.get(code) {
                                let _ = &room.host_token;
                                let guests: Vec<serde_json::Value> = room
                                    .guests
                                    .iter()
                                    .filter(|(gid, _)| **gid > after)
                                    .filter_map(|(gid, (_, info))| {
                                        let (pk, cands) = info.as_ref()?;
                                        Some(serde_json::json!({
                                            "guest_id": gid,
                                            "pubkey": pk,
                                            "candidates": cands
                                        }))
                                    })
                                    .collect();
                                (
                                    200,
                                    serde_json::json!({ "guests": guests, "expires_in": 10800 }),
                                )
                            } else {
                                (404, serde_json::json!({ "error": "not found" }))
                            }
                        }
                        ("DELETE", "") => {
                            map.remove(code);
                            del_t.fetch_add(1, Ordering::Relaxed);
                            (200, serde_json::json!({ "ok": true }))
                        }
                        _ => (404, serde_json::json!({ "error": "not found" })),
                    }
                } else {
                    (404, serde_json::json!({ "error": "not found" }))
                };

                let payload = resp_json.to_string();
                let header = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(payload.as_bytes());
                let _ = stream.flush();
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            stop,
            deleted_rooms,
            handle: Some(handle),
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
        sync_capable: false,
        games: Vec::new(),
        name: "player".into(),
        reconnect: None,
        client_mods: handshake::ClientModsSummary::default(),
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

    let guest_peer = accepted_guest.expect("server should accept guest over relay");
    assert!(client_done, "client should complete handshake over relay");

    // Exchange an application payload to verify E2E encryption on the wire.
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
fn relay_live_direct_p2p_and_forced_turn_end_to_end() {
    let secret_msg = b"kjk-secret-snapshot-payload-never-in-cleartext";
    let turn = LoopbackTurn::start(secret_msg);
    let signal = LoopbackSignal::start(turn.addr);
    let epoch = Instant::now();
    let clock = wall_clock(epoch);

    // Scenario A: Direct P2P hole-punching over real loopback sockets + HTTP signaling.
    {
        let cfg = RelayConfig {
            signal_url: signal.base_url.clone(),
            relay_only: false,
        };
        let waker = Waker::new();
        let host_relay = Relay::host(cfg.clone(), Arc::clone(&clock), waker).expect("host relay");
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

    // Drop of host_relay should have cleaned up the room and deallocated TURN.
    assert_eq!(signal.deleted_rooms.load(Ordering::Relaxed), 1);
    assert!(turn.deallocated.load(Ordering::Relaxed) >= 2);

    // Scenario B: Forced TURN (`relay_only = true`), verifying ChannelData relay + E2E encryption.
    let relayed_before = turn.relayed_packets.load(Ordering::Relaxed);
    {
        let cfg = RelayConfig {
            signal_url: signal.base_url.clone(),
            relay_only: true,
        };
        let waker = Waker::new();
        let host_relay =
            Relay::host(cfg.clone(), Arc::clone(&clock), waker).expect("host relay-only");
        let code = host_relay.code().to_string();
        let host_peer = Peer::Relay(net::encode_relay_code(&code).expect("encode code"));

        let guest_relay = Relay::join(&code, cfg, Arc::clone(&clock)).expect("join relay-only");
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

        let host_route = host_sock
            .relay_end()
            .expect("host relay")
            .peer_route(1)
            .expect("host peer route");
        assert!(
            matches!(host_route, RouteKind::Turn(_)),
            "expected TURN route in relay_only mode, got {host_route:?}"
        );
    }

    assert!(
        turn.relayed_packets.load(Ordering::Relaxed) > relayed_before,
        "expected TURN server to forward ChannelData packets in relay_only mode"
    );
    assert!(
        !turn.saw_plaintext.load(Ordering::Relaxed),
        "TURN relay must never see cleartext payload bytes"
    );
    assert_eq!(signal.deleted_rooms.load(Ordering::Relaxed), 2);
}

/// Live end-to-end smoke test against production `https://relay.kjkengine.com`
/// (or `KJK_RELAY_URL`), `stun.cloudflare.com:3478`, and `turn.cloudflare.com:3478`.
/// Ignored by default so CI stays offline; run with:
/// `cargo test -p approved_tests --test relay_e2e relay_live_cloudflare_production -- --ignored --nocapture`
#[test]
#[ignore]
fn relay_live_cloudflare_production() {
    let secret_msg = b"kjk-live-cloudflare-turn-smoke-test";
    let epoch = Instant::now();
    let clock = wall_clock(epoch);

    for relay_only in [false, true] {
        let mode = if relay_only {
            "TURN-only"
        } else {
            "Direct P2P"
        };
        let cfg = RelayConfig::resolve(None, relay_only).expect("resolve relay config");
        let t0 = Instant::now();
        let waker = Waker::new();
        let host_relay = Relay::host(cfg.clone(), Arc::clone(&clock), waker).expect("host relay");
        let code = host_relay.code().to_string();
        let host_status = host_relay.status();
        println!(
            "[{mode}] host room {code} ready in {:?} (srflx={:?}, relayed={:?}, turn_err={:?})",
            t0.elapsed(),
            host_status.srflx,
            host_status.relayed,
            host_status.turn_error
        );
        assert!(
            host_status.relayed.is_some(),
            "[{mode}] host failed to allocate Cloudflare TURN: {:?}",
            host_status.turn_error
        );

        let host_peer = Peer::Relay(net::encode_relay_code(&code).expect("encode code"));
        let t_join = Instant::now();
        let guest_relay = Relay::join(&code, cfg, Arc::clone(&clock)).expect("join relay");
        let guest_status = guest_relay.status();
        println!(
            "[{mode}] guest joined {code} in {:?} (srflx={:?}, relayed={:?}, turn_err={:?})",
            t_join.elapsed(),
            guest_status.srflx,
            guest_status.relayed,
            guest_status.turn_error
        );
        assert!(
            guest_status.relayed.is_some(),
            "[{mode}] guest failed to allocate Cloudflare TURN: {:?}",
            guest_status.turn_error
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

        // Measure 5 round-trip pings over the live route.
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
            assert!(got_echo, "[{mode}] ping {seq} timed out");
        }
        let avg_rtt: f64 = rtts_ms.iter().sum::<f64>() / rtts_ms.len() as f64;
        println!(
            "[{mode}] handshake + E2E payload ok in {:?}; host_route={host_route:?}, guest_route={guest_route:?}, avg_rtt={avg_rtt:.1}ms",
            hs_elapsed
        );
        if relay_only {
            assert!(
                matches!(host_route, Some(RouteKind::Turn(_))),
                "expected TURN route in relay_only mode, got {host_route:?}"
            );
            assert!(
                matches!(guest_route, Some(RouteKind::Turn(_))),
                "expected TURN route in relay_only mode, got {guest_route:?}"
            );
        }
    }
}
