//! Deterministic sans-IO probes for join-code STUN UDP hole-punching and
//! E2E X25519 + ChaCha20-Poly1305 encryption (`kjk net probes`, group "relay").

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::Arc;

use x25519_dalek::{PublicKey, StaticSecret};

use crate::io::{Clock, MAX_READS_IN_A_ROW, Relay, Socket, Udp};
use crate::probes::Probes;
use crate::relay_peer::{
    Candidate, CandidateKind, PeerCrypto, RelayEngine, Role, RouteKind, STUN_REFRESH_US,
    decode_hex32, encode_hex32, is_valid_candidate_addr,
};
use crate::stun;
use crate::{MAX_DATAGRAM, NetTime, Peer, Transport};

/// Runs all deterministic sans-IO STUN/P2P/crypto probes.
pub fn probes() -> Probes {
    let mut probes = Probes::default();

    // 1. Join code parsing, packing, and UTF-8 slicing safety.
    let parsed_prefixed = crate::parse_relay_code("code:k7p4mx");
    let parsed_bare = crate::parse_relay_code("k7p-4mx");
    let rejected_ambiguous = crate::parse_relay_code("code:O0I1L2");
    let rejected_plain_word = crate::parse_relay_code("Bastila");
    let unicode_safe =
        crate::parse_relay_code("aaaaé").is_none() && crate::parse_relay_code("ééééé").is_none();
    let encoded = crate::encode_relay_code("k7p-4mx");
    let decoded = encoded.and_then(crate::decode_relay_code);
    let guest_not_code = crate::decode_relay_code(1);
    let hex_utf8_safe = decode_hex32(&"é".repeat(32)).is_none()
        && decode_hex32(&format!("+1{}", "0".repeat(62))).is_none();
    probes.check(
        "relay: join code & hex parsing (UTF-8 safe)",
        "accepts prefixed/hyphenated codes, rejects ambiguous/Unicode/plain words, round-trips Peer::Relay",
        parsed_prefixed.as_deref() == Some("K7P-4MX")
            && parsed_bare.as_deref() == Some("K7P-4MX")
            && rejected_ambiguous.is_none()
            && rejected_plain_word.is_none()
            && unicode_safe
            && decoded.as_deref() == Some("K7P-4MX")
            && guest_not_code.is_none()
            && hex_utf8_safe,
        format!(
            "prefixed={parsed_prefixed:?} bare={parsed_bare:?} decoded={decoded:?} unicode_safe={unicode_safe} hex_safe={hex_utf8_safe}"
        ),
    );

    // The join screen types every letter as a capital, so `steam:` and
    // `code:` must be read in any case.
    let steam_ids = [
        "steam:76561197960287930",
        "STEAM:76561197960287930",
        "Steam:76561197960287930",
        "STEAM:0",
        "STEAM:SPACEWAR",
        "STEAM",
        "é",
    ]
    .map(crate::parse_steam);
    let capital_code = crate::parse_relay_code("CODE:K7P-4MX");
    probes.check(
        "relay: steam: and code: addresses in any case",
        "steam:<id> parses in small letters, capitals or mixed case; a zero, a word or a cut-off prefix does not; CODE:XXX-XXX parses",
        steam_ids
            == [
                Some(76_561_197_960_287_930),
                Some(76_561_197_960_287_930),
                Some(76_561_197_960_287_930),
                None,
                None,
                None,
                None,
            ]
            && capital_code.as_deref() == Some("K7P-4MX"),
        format!("steam={steam_ids:?} code={capital_code:?}"),
    );

    // 2. Pure STUN Binding codec (IPv4 & IPv6) + malformed input safety.
    let tx_id = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let req = stun::encode_binding_request(tx_id);
    let req_dec = stun::decode_message(&req);
    let mapped_v4 = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10)), 50_001);
    let resp_v4 = stun::encode_binding_success(tx_id, mapped_v4);
    let dec_v4 = stun::decode_message(&resp_v4);
    let mapped_v6 = SocketAddr::new(
        IpAddr::V6(Ipv6Addr::new(0x2001, 0x0db8, 0, 0, 0, 0, 0, 1)),
        51_234,
    );
    let resp_v6 = stun::encode_binding_success(tx_id, mapped_v6);
    let dec_v6 = stun::decode_message(&resp_v6);
    let malformed_safe = [&b""[..], &b"\x00\x01\x00\x04"[..], &[0u8; 20]]
        .iter()
        .all(|bad| stun::decode_message(bad).is_err());
    probes.check(
        "relay: STUN Binding codec (IPv4/IPv6) and malformed rejection",
        "Binding request/response round-trip for IPv4 & IPv6; malformed inputs rejected",
        req_dec.as_ref().map(|m| m.msg_type) == Ok(stun::BINDING_REQUEST)
            && dec_v4.as_ref().ok().and_then(|m| m.mapped_addr) == Some(mapped_v4)
            && dec_v6.as_ref().ok().and_then(|m| m.mapped_addr) == Some(mapped_v6)
            && malformed_safe,
        format!("v4={dec_v4:?} v6={dec_v6:?} malformed_safe={malformed_safe}"),
    );

    // 3. E2E PeerCrypto: low-order point rejection, transcript binding, anti-replay,
    //    tamper rejection, and directional punch MACs (blocks self-reflection).
    let host_secret = StaticSecret::from([0x11u8; 32]);
    let guest_secret = StaticSecret::from([0x22u8; 32]);
    let host_pub = PublicKey::from(&host_secret).to_bytes();
    let guest_pub = PublicKey::from(&guest_secret).to_bytes();
    let hex_ok = decode_hex32(&encode_hex32(&host_pub)) == Some(host_pub);
    let low_order_rejected =
        PeerCrypto::new(&host_secret, [0u8; 32], Role::Host, "K7P-4MX", 1).is_none();

    let mut c_host =
        PeerCrypto::new(&host_secret, guest_pub, Role::Host, "K7P-4MX", 1).expect("host crypto");
    let mut c_guest =
        PeerCrypto::new(&guest_secret, host_pub, Role::Guest, "K7P-4MX", 1).expect("guest crypto");
    let mut c_other_room =
        PeerCrypto::new(&guest_secret, host_pub, Role::Guest, "M8N-2QR", 1).expect("other room");
    let mut c_other_peer =
        PeerCrypto::new(&guest_secret, host_pub, Role::Guest, "K7P-4MX", 2).expect("other peer");

    let pkt1 = c_host.seal(1, b"snapshot-1").expect("seal 1");
    let pkt2 = c_host.seal(1, b"snapshot-2").expect("seal 2");
    let room_bound = c_other_room.open(&pkt1).is_none();
    let peer_bound = c_other_peer.open(&pkt1).is_none();
    let ooo2 = c_guest.open(&pkt2);
    let ooo1 = c_guest.open(&pkt1);
    let replay_blocked = c_guest.open(&pkt1).is_none();

    let mut tampered = c_host.seal(1, b"snapshot-3").expect("seal 3");
    let last = tampered.len() - 1;
    tampered[last] ^= 0x01;
    let tamper_blocked = c_guest.open(&tampered).is_none();

    let nonce = [1, 2, 3, 4, 5, 6, 7, 8];
    let punch = c_host.make_punch(0, 1, nonce);
    let punch_ok = c_guest.verify_punch(&punch) == Some((0, 1, nonce));
    // Directional MAC must reject reflecting our own probe back at ourselves.
    let self_reflect_blocked = c_host.verify_punch(&punch).is_none();
    let mut bad_punch = punch;
    bad_punch[36] ^= 0x80;
    let punch_tamper_blocked = c_guest.verify_punch(&bad_punch).is_none();

    probes.check(
        "relay: E2E crypto, low-order rejection, transcript binding, directional punch",
        "low-order rejected, room/peer bound, out-of-order works, replay/tamper/self-reflection blocked",
        hex_ok
            && low_order_rejected
            && room_bound
            && peer_bound
            && ooo2.as_deref() == Some(b"snapshot-2".as_slice())
            && ooo1.as_deref() == Some(b"snapshot-1".as_slice())
            && replay_blocked
            && tamper_blocked
            && punch_ok
            && self_reflect_blocked
            && punch_tamper_blocked,
        format!(
            "low_order_rejected={low_order_rejected} room_bound={room_bound} peer_bound={peer_bound} self_reflect_blocked={self_reflect_blocked}"
        ),
    );

    // 4. Candidate address validation (rejects privileged ports, broadcast, private srflx).
    let cand_checks = is_valid_candidate_addr(mapped_v4, CandidateKind::Srflx)
        && is_valid_candidate_addr(
            SocketAddr::from(([192, 168, 1, 5], 50_000)),
            CandidateKind::Host,
        )
        && !is_valid_candidate_addr(
            SocketAddr::from(([192, 168, 1, 5], 50_000)),
            CandidateKind::Srflx,
        )
        && !is_valid_candidate_addr(
            SocketAddr::from(([127, 0, 0, 1], 50_000)),
            CandidateKind::Srflx,
        )
        && !is_valid_candidate_addr(
            SocketAddr::from(([203, 0, 113, 10], 53)),
            CandidateKind::Srflx,
        )
        && !is_valid_candidate_addr(
            SocketAddr::from(([255, 255, 255, 255], 5000)),
            CandidateKind::Host,
        )
        && !is_valid_candidate_addr(
            SocketAddr::from(([169, 254, 1, 1], 5000)),
            CandidateKind::Host,
        )
        && !is_valid_candidate_addr(
            SocketAddr::from(([224, 0, 0, 1], 5000)),
            CandidateKind::Host,
        );
    probes.check(
        "relay: candidate address validation",
        "rejects privileged ports, broadcast/multicast/link-local, and private srflx",
        cand_checks,
        format!("cand_checks={cand_checks}"),
    );

    // 5. Full STUN gather + challenged UDP hole-punching + spoofed STUN/Pong rejection
    //    + duplicate peer rejection.
    let stun_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 99)), 3478);
    let spoof_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 66)), 3478);
    let host_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10)), 50_001);
    let guest_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 20)), 50_002);

    let mut host = RelayEngine::new(
        Role::Host,
        "K7P-4MX".into(),
        0,
        [0x31u8; 32],
        [0x91u8; 32],
        vec![stun_addr],
    );
    let mut guest = RelayEngine::new(
        Role::Guest,
        "K7P-4MX".into(),
        1,
        [0x42u8; 32],
        [0x92u8; 32],
        vec![stun_addr],
    );

    let mut t = NetTime(0);
    host.start_gather(t);
    guest.start_gather(t);

    // Spoofed STUN response from wrong IP must be ignored.
    if let Some((to, pkt)) = host.poll_udp_out() {
        let req = stun::decode_message(&pkt).expect("host stun req");
        let spoofed = stun::encode_binding_success(req.tx_id, spoof_addr);
        host.on_udp(t, spoof_addr, &spoofed);
        let ignored_spoof = host.status().srflx.is_none();
        let real = stun::encode_binding_success(req.tx_id, host_addr);
        host.on_udp(t, to, &real);
        probes.check(
            "relay: ignores spoofed STUN response from non-STUN IP",
            "only accepts BINDING_SUCCESS from a configured STUN server",
            ignored_spoof && host.status().srflx == Some(host_addr),
            format!(
                "ignored_spoof={ignored_spoof} srflx={:?}",
                host.status().srflx
            ),
        );
    }
    if let Some((to, pkt)) = guest.poll_udp_out() {
        let req = stun::decode_message(&pkt).expect("guest stun req");
        let real = stun::encode_binding_success(req.tx_id, guest_addr);
        guest.on_udp(t, to, &real);
    }

    let h_cands = host.local_candidates();
    let g_cands = guest.local_candidates();
    let code_id = crate::encode_relay_code("K7P-4MX").expect("code");
    let added = host.add_peer(t, 1, guest.local_pubkey(), &g_cands);
    let dup_rejected = !host.add_peer(t, 1, guest.local_pubkey(), &g_cands);
    let low_order_peer_rejected = !host.add_peer(t, 2, [0u8; 32], &g_cands);
    let guest_added = guest.add_peer(t, code_id, host.local_pubkey(), &h_cands);

    // Pump direct UDP between host and guest; verify spoofed Pong with wrong nonce
    // does NOT hijack direct_active, then real Ping/Pong promotes both sides!
    let fake_pong = {
        let g_crypto = PeerCrypto::new(
            &StaticSecret::from([0x42u8; 32]),
            host.local_pubkey(),
            Role::Guest,
            "K7P-4MX",
            1,
        )
        .expect("crypto");
        g_crypto.make_punch(1, 1, [0xEE; 8])
    };
    host.on_udp(t, spoof_addr, &fake_pong);
    let hijack_blocked = host.peer_route(1) == Some(RouteKind::Connecting);

    for _ in 0..4 {
        t = t.plus(10_000);
        host.poll_timers(t);
        guest.poll_timers(t);
        while let Some((to, pkt)) = host.poll_udp_out() {
            if to == guest_addr {
                guest.on_udp(t, host_addr, &pkt);
            }
        }
        while let Some((to, pkt)) = guest.poll_udp_out() {
            if to == host_addr {
                host.on_udp(t, guest_addr, &pkt);
            }
        }
    }

    host.send_app(t, 1, b"direct-from-host");
    guest.send_app(t, code_id, b"direct-from-guest");
    while let Some((to, pkt)) = host.poll_udp_out() {
        if to == guest_addr {
            guest.on_udp(t, host_addr, &pkt);
        }
    }
    while let Some((to, pkt)) = guest.poll_udp_out() {
        if to == host_addr {
            host.on_udp(t, guest_addr, &pkt);
        }
    }

    let got_at_guest = guest.recv_app();
    let got_at_host = host.recv_app();
    let direct_ok = added
        && dup_rejected
        && low_order_peer_rejected
        && guest_added
        && hijack_blocked
        && host.peer_route(1) == Some(RouteKind::Direct(guest_addr))
        && guest.peer_route(code_id) == Some(RouteKind::Direct(host_addr))
        && got_at_guest.as_ref().map(|d| (d.from, d.bytes.as_slice()))
            == Some((Peer::Relay(code_id), b"direct-from-host"))
        && got_at_host.as_ref().map(|d| (d.from, d.bytes.as_slice()))
            == Some((Peer::Relay(1), b"direct-from-guest"));

    probes.check(
        "relay: challenged hole-punch promotes Direct & blocks hijack/duplicates",
        "blocks bogus Pong hijack & dup peer_id; promotes both ends to Direct & exchanges encrypted payloads",
        direct_ok,
        format!(
            "dup_rejected={dup_rejected} hijack_blocked={hijack_blocked} host_route={:?} guest_route={:?}",
            host.peer_route(1),
            guest.peer_route(code_id)
        ),
    );

    // 7. NAT rebind / address migration: authenticated app packet from a new port triggers a
    //    pinned challenge PING, does NOT immediately switch route, and migrates only after the
    //    verified PONG returns from that exact new port.
    t = t.plus(2_000_000);
    let rebound_guest: SocketAddr = "198.51.100.77:59999".parse().expect("addr");
    guest.send_app(t, code_id, b"after-rebind");
    while let Some((to, pkt)) = guest.poll_udp_out() {
        if to == host_addr {
            host.on_udp(t, rebound_guest, &pkt);
        }
    }
    // Payload is decrypted immediately, but route stays on old address until PONG confirms!
    let rebind_payload = host.recv_app();
    let stayed_before_pong = host.peer_route(1) == Some(RouteKind::Direct(guest_addr));
    // Relay the challenge PING from host to guest, and return PONG from rebound_guest
    let mut saw_challenge = false;
    while let Some((to, pkt)) = host.poll_udp_out() {
        if to == rebound_guest {
            saw_challenge = true;
            guest.on_udp(t, host_addr, &pkt);
        }
    }
    // First test that replaying the PONG from a spoofed address does NOT migrate!
    let mut guest_pongs = Vec::new();
    while let Some((to, pkt)) = guest.poll_udp_out() {
        if to == host_addr {
            guest_pongs.push(pkt);
        }
    }
    for pkt in &guest_pongs {
        host.on_udp(t, spoof_addr, pkt);
    }
    let spoof_migration_blocked = host.peer_route(1) == Some(RouteKind::Direct(guest_addr));
    for pkt in &guest_pongs {
        host.on_udp(t, rebound_guest, pkt);
    }
    let migrated_after_pong = host.peer_route(1) == Some(RouteKind::Direct(rebound_guest));
    let active_now = host.direct_peer_count(t) == 1;
    let idle_after_drop = host.direct_peer_count(t.plus(16_000_000)) == 0;

    probes.check(
        "relay: NAT rebind migrates Direct route only after pinned challenge Pong",
        "decrypts rebound packet, challenges new addr, blocks spoofed Pong, migrates on verified Pong, drops idle peer count",
        rebind_payload
            .as_ref()
            .map(|d| d.bytes.as_slice())
            == Some(b"after-rebind")
            && stayed_before_pong
            && saw_challenge
            && spoof_migration_blocked
            && migrated_after_pong
            && active_now
            && idle_after_drop,
        format!(
            "stayed={stayed_before_pong} challenge={saw_challenge} spoof_blocked={spoof_migration_blocked} migrated={migrated_after_pong} active={active_now} idle_drop={idle_after_drop} route={:?}",
            host.peer_route(1)
        ),
    );

    stun_servers_and_refresh(&mut probes);
    flood_beside_the_relay(&mut probes);

    probes
}

/// Every control datagram the engine has queued.
fn drain(engine: &mut RelayEngine) -> Vec<(SocketAddr, Vec<u8>)> {
    std::iter::from_fn(|| engine.poll_udp_out()).collect()
}

/// Feeds `engine` a STUN answer from `from` to `request`, mapped to `mapped`.
fn answer_stun(
    engine: &mut RelayEngine,
    now: NetTime,
    from: SocketAddr,
    request: &[u8],
    mapped: SocketAddr,
) {
    let req = stun::decode_message(request).expect("stun request");
    engine.on_udp(now, from, &stun::encode_binding_success(req.tx_id, mapped));
}

/// 6. Two STUN servers with a `tx_id` each, the host's 20 second refresh, a
///    changed public address, and a failed refresh that keeps the old address.
fn stun_servers_and_refresh(probes: &mut Probes) {
    let server_a: SocketAddr = "198.51.100.99:3478".parse().expect("addr");
    let server_b: SocketAddr = "192.0.2.53:19302".parse().expect("addr");
    let first: SocketAddr = "203.0.113.10:50001".parse().expect("addr");
    let rebound: SocketAddr = "203.0.113.10:50077".parse().expect("addr");
    let engine = |role| {
        RelayEngine::new(
            role,
            "K7P-4MX".into(),
            1,
            [0x51u8; 32],
            [0x93u8; 32],
            vec![server_a, server_b],
        )
    };
    let mut host = engine(Role::Host);
    let mut guest = engine(Role::Guest);
    let t0 = NetTime(0);
    host.start_gather(t0);
    guest.start_gather(t0);

    let gather = drain(&mut host);
    let to = |requests: &[(SocketAddr, Vec<u8>)], server| {
        requests
            .iter()
            .find(|(addr, _)| *addr == server)
            .map(|(_, pkt)| pkt.clone())
    };
    let (Some(req_a), Some(req_b)) = (to(&gather, server_a), to(&gather, server_b)) else {
        probes.check(
            "relay: two STUN servers, each with its own tx_id",
            "the gather sends one Binding request to each STUN server",
            false,
            format!(
                "requests={:?}",
                gather.iter().map(|(a, _)| a).collect::<Vec<_>>()
            ),
        );
        return;
    };
    let tx_a = stun::decode_message(&req_a).map(|m| m.tx_id);
    let tx_b = stun::decode_message(&req_b).map(|m| m.tx_id);
    // Server B answering with the tx_id sent to server A is ignored.
    answer_stun(&mut host, t0, server_b, &req_a, first);
    let crossed_ignored = host.status().srflx.is_none();
    answer_stun(&mut host, t0, server_b, &req_b, first);
    let first_change = host.take_srflx_change();
    let change_taken = !host.take_srflx_change();
    probes.check(
        "relay: two STUN servers, each with its own tx_id",
        "one request per server with different tx_ids, a crossed answer ignored, the first answer ends the gather",
        gather.len() == 2
            && tx_a.is_ok()
            && tx_a != tx_b
            && crossed_ignored
            && host.status().srflx == Some(first)
            && first_change
            && change_taken
            && host.gather_ready(t0),
        format!(
            "requests={} crossed_ignored={crossed_ignored} srflx={:?} first_change={first_change}",
            gather.len(),
            host.status().srflx
        ),
    );

    let guest_gather = drain(&mut guest);
    if let Some((from, pkt)) = guest_gather.first() {
        answer_stun(&mut guest, t0, *from, pkt, first);
    }

    // The refresh asks only server B, which answered last, and reports a new
    // public address. A guest never refreshes.
    let deadline_has_refresh = host.next_deadline() == Some(t0.plus(STUN_REFRESH_US));
    let t1 = t0.plus(STUN_REFRESH_US);
    host.poll_timers(t1);
    guest.poll_timers(t1);
    let refresh = drain(&mut host);
    let guest_quiet = drain(&mut guest).is_empty() && guest.next_deadline().is_none();
    if let Some((_, pkt)) = refresh.first() {
        answer_stun(&mut host, t1, server_b, pkt, rebound);
    }
    let rebound_seen = host.status().srflx == Some(rebound) && host.take_srflx_change();

    // A refresh that nobody answers keeps the old address. The refresh after
    // it asks both servers again.
    let t2 = t1.plus(STUN_REFRESH_US);
    host.poll_timers(t2);
    let mut unanswered = drain(&mut host).len();
    for step in 1..=3 {
        host.poll_timers(t2.plus(step * 300_000));
        unanswered += drain(&mut host).len();
    }
    let kept = host.status().srflx == Some(rebound) && !host.take_srflx_change();
    let round_over = host.next_deadline() == Some(t2.plus(STUN_REFRESH_US));
    host.poll_timers(t2.plus(STUN_REFRESH_US));
    let retry_all = drain(&mut host).len();
    probes.check(
        "relay: host refreshes its public address every 20 seconds",
        "a refresh to the server that answered last, a new address reported, a lost refresh keeps the address, then every server is asked",
        deadline_has_refresh
            && refresh.len() == 1
            && refresh.first().map(|(addr, _)| *addr) == Some(server_b)
            && guest_quiet
            && rebound_seen
            && unanswered == 3
            && kept
            && round_over
            && retry_all == 2,
        format!(
            "deadline_has_refresh={deadline_has_refresh} refresh={:?} guest_quiet={guest_quiet} rebound_seen={rebound_seen} unanswered={unanswered} kept={kept} round_over={round_over} retry_all={retry_all}",
            refresh.iter().map(|(a, _)| a).collect::<Vec<_>>()
        ),
    );
}

/// 7. Datagrams that are too long come by UDP without an end, and datagrams of a guest wait in the
///    relay meanwhile. The ones that are thrown away count for the whole socket.
fn flood_beside_the_relay(probes: &mut Probes) {
    let most = u64::from(MAX_READS_IN_A_ROW);
    let (passed, saw) = match flooded() {
        Ok((reads, thrown_away, later)) => (
            reads == WAITING && thrown_away == most && later > 0,
            format!(
                "{reads} of the relay were read and {thrown_away} long ones thrown away, and {later} at the next read"
            ),
        ),
        Err(why) => (false, format!("no socket: {why}")),
    };
    probes.check(
        "relay: a flood of long datagrams beside it",
        "a loop that reads until nothing is there reads all 240 datagrams of the relay and throws 1,024 long ones away, and the next loop reads again",
        passed,
        saw,
    );
}

/// How many datagrams wait in the relay.
const WAITING: u32 = 240;

/// The datagrams of the relay that a loop reads until nothing is there, how many long ones it
/// throws away, and how many the next read throws away.
fn flooded() -> std::io::Result<(u32, u64, u64)> {
    /// So many long datagrams come before each read.
    const LONG: u32 = 32;
    let now = NetTime(0);
    let engine = |role, secret| {
        RelayEngine::new(
            role,
            "K7P-4MX".into(),
            1,
            [secret; 32],
            [0x94u8; 32],
            Vec::new(),
        )
    };
    let (mut host, mut guest) = (engine(Role::Host, 0x61), engine(Role::Guest, 0x62));
    let at = SocketAddr::from(([192, 168, 0, 2], 50_000));
    let lan = [Candidate {
        kind: CandidateKind::Host,
        addr: at,
    }];
    host.add_peer(now, 1, guest.local_pubkey(), &lan);
    guest.add_peer(now, 1, host.local_pubkey(), &lan);
    drain(&mut guest);
    for _ in 0..WAITING {
        guest.send_app(now, 1, &[0; 32]);
        for (_, bytes) in drain(&mut guest) {
            host.on_udp(now, at, &bytes);
        }
    }
    // Nothing leaves this computer: the clock stands still, so no timer of the engine ends.
    drain(&mut host);
    let clock: Clock = Arc::new(|| NetTime(0));
    let udp = Udp::bind((Ipv4Addr::LOCALHOST, 0).into(), clock.clone())?;
    let Peer::Addr(to) = udp.local() else {
        return Err(std::io::Error::other("the socket has no address"));
    };
    let mut socket = Socket::udp(udp).with_relay(Relay::without_server(host, clock)?);
    let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    let long = |socket: &Socket| socket.udp_end().map_or(0, |udp| udp.stats().oversized);
    let mut reads = 0;
    loop {
        for _ in 0..LONG {
            sender.send_to(&[0; MAX_DATAGRAM + 1], to)?;
        }
        if socket.recv().is_none() {
            break;
        }
        reads += 1;
    }
    let thrown_away = long(&socket);
    socket.recv();
    Ok((reads, thrown_away, long(&socket) - thrown_away))
}
