//! Sans-IO join-code STUN UDP hole-punching engine with end-to-end
//! X25519 + BLAKE3 + ChaCha20-Poly1305 encryption.
//!
//! No sockets or wall clocks live here: every step takes a `NetTime` and
//! produces `(SocketAddr, Vec<u8>)` control datagrams, zero-allocation
//! encrypted application datagrams (`seal_app_into`), and decrypted
//! `Datagram`s with `Peer::Relay(id)` for the session layer above.
//!
//! Security properties:
//! - Rejects non-contributory / low-order X25519 points (`was_contributory`).
//! - Binds directional AEAD and hole-punch MAC keys to the full transcript
//!   (`shared || host_pubkey || guest_pubkey || room_code || peer_id`) and
//!   rejects duplicate `peer_id`s so `(key, nonce)` pairs are never reused.
//! - Uses directional `KJKP` hole-punch probes with random 8-byte challenge
//!   nonces verified before promoting `direct_active` (prevents replay /
//!   reflection / route hijacking).
//! - Accepts a STUN answer only from a configured STUN server, with the
//!   `tx_id` sent to that server. The `tx_id`s come from a keyed BLAKE3 PRF.
//! - The host asks STUN again every 20 seconds, so its NAT keeps the public
//!   mapping open while it waits for guests. A changed public address is
//!   reported through `take_srflx_change`.
//! - Rejects privileged/multicast/broadcast/link-local candidates and only
//!   punches LAN `Host` candidates when both peers share the same `srflx` IP
//!   (or when `srflx` is absent in local/LAN-only dev).
//! - Includes `wire_peer_id` in `KJKE` headers (authenticated via AAD) for
//!   O(1) peer dispatch without trial decryption, and bounds `inbox`/`outbox`.

use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, SocketAddr};

use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce, Tag};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::stun::{self, BINDING_SUCCESS};
use crate::{Datagram, MAX_DATAGRAM, NetTime, Peer};

/// Wire prefix for authenticated directional UDP hole-punch probes.
pub const PUNCH_MAGIC: [u8; 4] = *b"KJKP";
/// Wire prefix for end-to-end encrypted datagrams.
pub const CRYPTO_MAGIC: [u8; 4] = *b"KJKE";
/// Length of a `KJKP` probe (`magic(4) + kind(1) + peer_id(8) + nonce(8) + mac(16)`).
pub const PUNCH_LEN: usize = 37;
/// Header length of `KJKE` (`magic(4) + peer_id(8) + seq(8)`).
pub const CRYPTO_HEADER_LEN: usize = 20;
/// Total overhead of `KJKE` (`header(20) + Poly1305 tag(16)`).
pub const CRYPTO_OVERHEAD: usize = CRYPTO_HEADER_LEN + 16;
/// Maximum raw UDP packet emitted or accepted for encrypted app payloads (`1120 + 36 = 1156`).
pub const MAX_RELAY_UDP: usize = MAX_DATAGRAM + CRYPTO_OVERHEAD;

const PUNCH_PING: u8 = 0;
const PUNCH_PONG: u8 = 1;

const STUN_RETRY_US: u64 = 250_000;
/// Tries per STUN server while gathering. Five tries 250 ms apart fill the
/// 1.5 second gather limit.
const STUN_GATHER_ATTEMPTS: u8 = 5;
/// Tries per STUN server when the host refreshes its public address.
const STUN_REFRESH_ATTEMPTS: u8 = 3;
const GATHER_TIMEOUT_US: u64 = 1_500_000;
/// How often the host asks STUN for its public address again. Most NATs close
/// an idle UDP mapping after 30 seconds or more, so a 20 second refresh keeps
/// the address that the guests were given open.
pub const STUN_REFRESH_US: u64 = 20_000_000;
const PUNCH_INTERVAL_US: u64 = 50_000;
const PUNCH_BURST_ATTEMPTS: u8 = 30;
const PUNCH_SLOW_INTERVAL_US: u64 = 1_000_000;
const PUNCH_MAX_DURATION_US: u64 = 30_000_000;
const REACTIVE_CHALLENGE_MIN_US: u64 = 250_000;
const MIGRATION_CHALLENGE_MIN_US: u64 = 1_000_000;
/// A direct peer silent for >15s is no longer counted as occupying an active seat
/// for poll throttling, so a dropped guest can reconnect immediately.
const PEER_ACTIVE_WINDOW_US: u64 = 15_000_000;
const REPLAY_WINDOW: u64 = 64;
const MAX_INBOX: usize = 256;
const MAX_OUTBOX: usize = 512;
/// Enough for a 1.6-second round trip during the 50 ms punch burst, so a
/// slow path's replies still match a nonce we sent.
const MAX_PENDING_NONCES: usize = 32;

/// Which side of the join-code room this engine runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Host,
    Guest,
}

/// Kind of UDP candidate exchanged through the signaling Worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateKind {
    Srflx,
    Host,
}

impl CandidateKind {
    pub fn as_str(self) -> &'static str {
        match self {
            CandidateKind::Srflx => "srflx",
            CandidateKind::Host => "host",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "srflx" => Some(CandidateKind::Srflx),
            "host" => Some(CandidateKind::Host),
            _ => None,
        }
    }
}

/// A UDP candidate address exchanged through signaling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub kind: CandidateKind,
    pub addr: SocketAddr,
}

/// Active transport route for a single `Peer::Relay(id)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteKind {
    Connecting,
    Direct(SocketAddr),
}

/// Per-peer X25519 + BLAKE3 + ChaCha20-Poly1305 session cipher with 64-packet
/// anti-replay and directional authenticated hole-punch MACs.
pub struct PeerCrypto {
    send_cipher: ChaCha20Poly1305,
    recv_cipher: ChaCha20Poly1305,
    send_punch_key: Zeroizing<[u8; 32]>,
    recv_punch_key: Zeroizing<[u8; 32]>,
    send_seq: u64,
    recv_max_seq: u64,
    recv_window: u64,
}

impl PeerCrypto {
    /// Derives directional AEAD keys and directional hole-punch MAC keys bound
    /// to the full session transcript. Returns `None` if `remote_pubkey` is a
    /// low-order / non-contributory Curve25519 point.
    pub fn new(
        local_secret: &StaticSecret,
        remote_pubkey: [u8; 32],
        role: Role,
        room_code: &str,
        wire_peer_id: u64,
    ) -> Option<Self> {
        let shared = local_secret.diffie_hellman(&PublicKey::from(remote_pubkey));
        if !shared.was_contributory() {
            return None;
        }
        let local_pub = PublicKey::from(local_secret).to_bytes();
        let (host_pub, guest_pub) = match role {
            Role::Host => (local_pub, remote_pubkey),
            Role::Guest => (remote_pubkey, local_pub),
        };

        let derive = |label: &str| -> Zeroizing<[u8; 32]> {
            let mut hasher = blake3::Hasher::new_derive_key(label);
            hasher.update(shared.as_bytes());
            hasher.update(&host_pub);
            hasher.update(&guest_pub);
            hasher.update(room_code.as_bytes());
            hasher.update(&wire_peer_id.to_le_bytes());
            Zeroizing::new(*hasher.finalize().as_bytes())
        };

        let h2g = derive("kjk p2p v2 aead host->guest");
        let g2h = derive("kjk p2p v2 aead guest->host");
        let punch_h2g = derive("kjk p2p v2 punch host->guest");
        let punch_g2h = derive("kjk p2p v2 punch guest->host");

        let (send_key, recv_key, send_punch_key, recv_punch_key) = match role {
            Role::Host => (h2g, g2h, punch_h2g, punch_g2h),
            Role::Guest => (g2h, h2g, punch_g2h, punch_h2g),
        };

        Some(Self {
            send_cipher: ChaCha20Poly1305::new(Key::from_slice(&*send_key)),
            recv_cipher: ChaCha20Poly1305::new(Key::from_slice(&*recv_key)),
            send_punch_key,
            recv_punch_key,
            send_seq: 1,
            recv_max_seq: 0,
            recv_window: 0,
        })
    }

    /// Encrypts `plaintext` in-place into `out` as a `KJKE` datagram with zero
    /// intermediate heap allocations.
    pub fn seal_into(&mut self, wire_peer_id: u64, plaintext: &[u8], out: &mut Vec<u8>) -> bool {
        if plaintext.len() > MAX_DATAGRAM {
            return false;
        }
        let Some(next_seq) = self.send_seq.checked_add(1) else {
            return false;
        };
        let seq = self.send_seq;
        self.send_seq = next_seq;

        let mut header = [0u8; CRYPTO_HEADER_LEN];
        header[0..4].copy_from_slice(&CRYPTO_MAGIC);
        header[4..12].copy_from_slice(&wire_peer_id.to_le_bytes());
        header[12..20].copy_from_slice(&seq.to_le_bytes());

        let mut nonce_bytes = [0u8; 12];
        nonce_bytes[4..12].copy_from_slice(&seq.to_le_bytes());

        out.clear();
        out.reserve(CRYPTO_OVERHEAD + plaintext.len());
        out.extend_from_slice(&header);
        out.extend_from_slice(plaintext);

        let Ok(tag) = self.send_cipher.encrypt_in_place_detached(
            Nonce::from_slice(&nonce_bytes),
            &header,
            &mut out[CRYPTO_HEADER_LEN..],
        ) else {
            out.clear();
            return false;
        };
        out.extend_from_slice(&tag);
        true
    }

    /// Convenience wrapper allocating a `Vec<u8>` (used by tests/probes).
    pub fn seal(&mut self, wire_peer_id: u64, plaintext: &[u8]) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(CRYPTO_OVERHEAD + plaintext.len());
        self.seal_into(wire_peer_id, plaintext, &mut out)
            .then_some(out)
    }

    /// Decrypts and authenticates a `KJKE` datagram, rejecting replays and tampering.
    pub fn open(&mut self, datagram: &[u8]) -> Option<Vec<u8>> {
        if datagram.len() < CRYPTO_OVERHEAD
            || datagram.len() > MAX_RELAY_UDP
            || datagram[0..4] != CRYPTO_MAGIC
        {
            return None;
        }
        let seq = u64::from_le_bytes([
            datagram[12],
            datagram[13],
            datagram[14],
            datagram[15],
            datagram[16],
            datagram[17],
            datagram[18],
            datagram[19],
        ]);
        if seq == 0 || !self.check_replay_candidate(seq) {
            return None;
        }
        let mut nonce_bytes = [0u8; 12];
        nonce_bytes[4..12].copy_from_slice(&seq.to_le_bytes());

        let tag_start = datagram.len() - 16;
        let mut plaintext = datagram[CRYPTO_HEADER_LEN..tag_start].to_vec();
        let tag = Tag::from_slice(&datagram[tag_start..]);
        self.recv_cipher
            .decrypt_in_place_detached(
                Nonce::from_slice(&nonce_bytes),
                &datagram[0..CRYPTO_HEADER_LEN],
                &mut plaintext,
                tag,
            )
            .ok()?;
        if plaintext.len() > MAX_DATAGRAM {
            return None;
        }
        self.record_replay(seq);
        Some(plaintext)
    }

    /// Encodes a directional authenticated `KJKP` hole-punch probe.
    pub fn make_punch(&self, kind: u8, wire_peer_id: u64, nonce: [u8; 8]) -> [u8; PUNCH_LEN] {
        let mut out = [0u8; PUNCH_LEN];
        out[0..4].copy_from_slice(&PUNCH_MAGIC);
        out[4] = kind;
        out[5..13].copy_from_slice(&wire_peer_id.to_le_bytes());
        out[13..21].copy_from_slice(&nonce);
        let tag = blake3::keyed_hash(&self.send_punch_key, &out[0..21]);
        out[21..37].copy_from_slice(&tag.as_bytes()[0..16]);
        out
    }

    /// Verifies a directional `KJKP` probe from the remote peer, returning
    /// `(kind, wire_peer_id, nonce)`.
    pub fn verify_punch(&self, datagram: &[u8]) -> Option<(u8, u64, [u8; 8])> {
        if datagram.len() != PUNCH_LEN || datagram[0..4] != PUNCH_MAGIC {
            return None;
        }
        let expected = blake3::keyed_hash(&self.recv_punch_key, &datagram[0..21]);
        let mut diff = 0u8;
        for (a, b) in expected.as_bytes()[0..16].iter().zip(&datagram[21..37]) {
            diff |= a ^ b;
        }
        if diff != 0 {
            return None;
        }
        let kind = datagram[4];
        let wire_peer_id = u64::from_le_bytes([
            datagram[5],
            datagram[6],
            datagram[7],
            datagram[8],
            datagram[9],
            datagram[10],
            datagram[11],
            datagram[12],
        ]);
        let mut nonce = [0u8; 8];
        nonce.copy_from_slice(&datagram[13..21]);
        Some((kind, wire_peer_id, nonce))
    }

    fn check_replay_candidate(&self, seq: u64) -> bool {
        if seq > self.recv_max_seq {
            return true;
        }
        let delta = self.recv_max_seq - seq;
        if delta >= REPLAY_WINDOW {
            return false;
        }
        (self.recv_window & (1u64 << delta)) == 0
    }

    fn record_replay(&mut self, seq: u64) {
        if seq > self.recv_max_seq {
            let shift = seq - self.recv_max_seq;
            if shift >= REPLAY_WINDOW {
                self.recv_window = 1;
            } else {
                self.recv_window = (self.recv_window << shift) | 1;
            }
            self.recv_max_seq = seq;
        } else {
            let delta = self.recv_max_seq - seq;
            if delta < REPLAY_WINDOW {
                self.recv_window |= 1u64 << delta;
            }
        }
    }
}

/// Validates a remote UDP candidate address against port/IP abuse vectors.
pub fn is_valid_candidate_addr(addr: SocketAddr, kind: CandidateKind) -> bool {
    if addr.port() < 1024 {
        return false;
    }
    match addr.ip() {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            if a == 0 || a >= 224 || (a == 169 && b == 254) {
                return false;
            }
            if kind == CandidateKind::Srflx
                && (a == 127
                    || a == 10
                    || (a == 172 && (16..=31).contains(&b))
                    || (a == 192 && b == 168)
                    || (a == 100 && (64..=127).contains(&b)))
            {
                return false;
            }
            true
        }
        IpAddr::V6(v6) => {
            if v6.is_unspecified() || v6.is_multicast() {
                return false;
            }
            let seg0 = v6.segments()[0];
            if (seg0 & 0xffc0) == 0xfe80 {
                return false;
            }
            if kind == CandidateKind::Srflx && (v6.is_loopback() || (seg0 & 0xfe00) == 0xfc00) {
                return false;
            }
            true
        }
    }
}

/// One STUN Binding request to one server. Each server gets its own `tx_id`.
#[derive(Debug, Clone)]
struct StunProbe {
    to: SocketAddr,
    tx_id: [u8; 12],
    packet: [u8; stun::HEADER_LEN],
}

/// A round of STUN requests. The round ends at the first valid answer, or
/// after `max_attempts` sends to every server in it.
#[derive(Debug, Clone)]
struct PendingStun {
    probes: Vec<StunProbe>,
    next_retry_at: NetTime,
    attempts: u8,
    max_attempts: u8,
}

struct RelayPeerState {
    wire_peer_id: u64,
    crypto: PeerCrypto,
    direct_candidates: Vec<SocketAddr>,
    direct_active: Option<SocketAddr>,
    /// Outstanding `PUNCH_PING` challenge nonces (`(nonce, pinned_addr)`).
    pending_nonces: VecDeque<([u8; 8], Option<SocketAddr>)>,
    last_challenge_at: Option<NetTime>,
    last_rx_at: NetTime,
    punch_started: NetTime,
    punch_attempts: u8,
    next_punch_at: Option<NetTime>,
    route: RouteKind,
}

impl RelayPeerState {
    fn record_nonce(&mut self, nonce: [u8; 8], pinned: Option<SocketAddr>) {
        if self.pending_nonces.len() >= MAX_PENDING_NONCES {
            self.pending_nonces.pop_front();
        }
        self.pending_nonces.push_back((nonce, pinned));
    }

    fn consume_nonce(&mut self, nonce: [u8; 8], from: SocketAddr) -> bool {
        if let Some(pos) = self
            .pending_nonces
            .iter()
            .position(|(n, pinned)| *n == nonce && pinned.is_none_or(|p| p == from))
        {
            self.pending_nonces.remove(pos);
            true
        } else {
            false
        }
    }

    fn can_challenge(&self, now: NetTime, min_interval_us: u64) -> bool {
        self.last_challenge_at
            .is_none_or(|last| now.since(last) >= min_interval_us)
    }
}

/// Snapshot of the engine's status for telemetry and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayStatus {
    pub srflx: Option<SocketAddr>,
    pub peer_routes: Vec<(u64, RouteKind)>,
}

/// Sans-IO STUN UDP hole-punching and E2E encryption engine.
pub struct RelayEngine {
    role: Role,
    room_code: String,
    /// Guest's signaling-assigned sequential ID (used as `wire_peer_id` on guest).
    local_guest_id: u64,
    local_secret: StaticSecret,
    local_pubkey: [u8; 32],
    prf_key: Zeroizing<[u8; 32]>,
    prf_counter: u64,
    stun_servers: Vec<SocketAddr>,
    gather_started: Option<NetTime>,
    /// Set when the first STUN round ends, with or without an answer.
    gather_done: bool,
    stun_tx: Option<PendingStun>,
    /// The server that sent the last valid answer. A refresh asks only this
    /// server. After a failed refresh it is cleared, and the next refresh asks
    /// every server again.
    stun_answered_by: Option<SocketAddr>,
    /// When the host asks STUN again (`None` on a guest).
    stun_refresh_at: Option<NetTime>,
    srflx_addr: Option<SocketAddr>,
    srflx_changed: bool,
    peers: BTreeMap<u64, RelayPeerState>,
    outbox: VecDeque<(SocketAddr, Vec<u8>)>,
    inbox: VecDeque<Datagram>,
    cached_deadline: Option<NetTime>,
}

impl RelayEngine {
    /// Creates a new sans-IO engine. `secret_bytes` seeds the ephemeral X25519
    /// key; `prf_key` seeds deterministic STUN `tx_id`s and punch nonces.
    pub fn new(
        role: Role,
        room_code: String,
        local_guest_id: u64,
        secret_bytes: [u8; 32],
        prf_key: [u8; 32],
        stun_servers: Vec<SocketAddr>,
    ) -> Self {
        let local_secret = StaticSecret::from(secret_bytes);
        let local_pubkey = PublicKey::from(&local_secret).to_bytes();
        Self {
            role,
            room_code,
            local_guest_id,
            local_secret,
            local_pubkey,
            prf_key: Zeroizing::new(prf_key),
            prf_counter: 1,
            stun_servers,
            gather_started: None,
            gather_done: false,
            stun_tx: None,
            stun_answered_by: None,
            stun_refresh_at: None,
            srflx_addr: None,
            srflx_changed: false,
            peers: BTreeMap::new(),
            outbox: VecDeque::new(),
            inbox: VecDeque::new(),
            cached_deadline: None,
        }
    }

    /// Our 32-byte X25519 public key (sent to the signaling Worker as 64 hex chars).
    pub fn local_pubkey(&self) -> [u8; 32] {
        self.local_pubkey
    }

    /// Starts STUN Binding discovery against every configured STUN server.
    /// On the host it also starts the 20 second refresh.
    pub fn start_gather(&mut self, now: NetTime) {
        self.gather_started = Some(now);
        if self.stun_servers.is_empty() {
            self.gather_done = true;
            return;
        }
        self.start_stun_round(now, STUN_GATHER_ATTEMPTS);
        if self.role == Role::Host {
            self.stun_refresh_at = Some(now.plus(STUN_REFRESH_US));
        }
        self.recompute_deadline();
    }

    /// Whether STUN gathering finished or timed out.
    pub fn gather_ready(&self, now: NetTime) -> bool {
        let Some(started) = self.gather_started else {
            return false;
        };
        self.gather_done || now.since(started) >= GATHER_TIMEOUT_US
    }

    /// Whether the public (`srflx`) address changed since the last call. The
    /// first answer counts as a change too, so an answer that comes after the
    /// gather limit still reaches the signaling server.
    pub fn take_srflx_change(&mut self) -> bool {
        std::mem::take(&mut self.srflx_changed)
    }

    /// Gathered STUN `srflx` candidate (if discovered).
    pub fn local_candidates(&self) -> Vec<Candidate> {
        let mut out = Vec::new();
        if let Some(srflx) = self.srflx_addr {
            out.push(Candidate {
                kind: CandidateKind::Srflx,
                addr: srflx,
            });
        }
        out
    }

    /// Registers a peer discovered through signaling and begins authenticated
    /// UDP hole-punching. Returns `false` if `peer_id` is already registered or
    /// `remote_pubkey` is a non-contributory Curve25519 point.
    pub fn add_peer(
        &mut self,
        now: NetTime,
        peer_id: u64,
        remote_pubkey: [u8; 32],
        candidates: &[Candidate],
    ) -> bool {
        if self.peers.contains_key(&peer_id) {
            return false;
        }
        let wire_peer_id = match self.role {
            Role::Host => peer_id,
            Role::Guest => self.local_guest_id,
        };
        let Some(crypto) = PeerCrypto::new(
            &self.local_secret,
            remote_pubkey,
            self.role,
            &self.room_code,
            wire_peer_id,
        ) else {
            return false;
        };

        // Allow LAN/Host candidates only when both peers share the same public
        // srflx IP (same LAN/NAT) or when we have no srflx (local/LAN dev mode).
        let peer_srflx_ip = candidates
            .iter()
            .find(|c| c.kind == CandidateKind::Srflx && is_valid_candidate_addr(c.addr, c.kind))
            .map(|c| c.addr.ip());
        let allow_lan_host = match (self.srflx_addr.map(|s| s.ip()), peer_srflx_ip) {
            (Some(mine), Some(theirs)) => mine == theirs,
            (None, _) => true,
            (Some(_), None) => false,
        };

        // Order LAN `Host` candidates ahead of `Srflx` when allowed so same-LAN
        // peers connect directly without hair-pinning through their ISP router.
        let mut direct_candidates = Vec::new();
        if allow_lan_host {
            for cand in candidates.iter().filter(|c| {
                c.kind == CandidateKind::Host && is_valid_candidate_addr(c.addr, c.kind)
            }) {
                if !direct_candidates.contains(&cand.addr) {
                    direct_candidates.push(cand.addr);
                }
            }
        }
        for cand in candidates
            .iter()
            .filter(|c| c.kind == CandidateKind::Srflx && is_valid_candidate_addr(c.addr, c.kind))
        {
            if !direct_candidates.contains(&cand.addr) {
                direct_candidates.push(cand.addr);
            }
        }

        let next_punch_at = (!direct_candidates.is_empty()).then_some(now);
        let peer = RelayPeerState {
            wire_peer_id,
            crypto,
            direct_candidates,
            direct_active: None,
            pending_nonces: VecDeque::with_capacity(MAX_PENDING_NONCES),
            last_challenge_at: None,
            last_rx_at: now,
            punch_started: now,
            punch_attempts: 0,
            next_punch_at,
            route: RouteKind::Connecting,
        };
        self.peers.insert(peer_id, peer);
        self.send_punch_for_peer(now, peer_id);
        self.recompute_deadline();
        true
    }

    /// Removes a disconnected peer and stops all probing for it.
    pub fn remove_peer(&mut self, peer_id: u64) -> bool {
        let removed = self.peers.remove(&peer_id).is_some();
        if removed {
            self.recompute_deadline();
        }
        removed
    }

    /// Zero-allocation fast path: encrypts `bytes` into `scratch` and returns
    /// the destination `SocketAddr` for immediate `socket.send_to`.
    pub fn seal_app_into(
        &mut self,
        peer_id: u64,
        bytes: &[u8],
        scratch: &mut Vec<u8>,
    ) -> Option<SocketAddr> {
        let peer = self.peers.get_mut(&peer_id)?;
        let dest = peer
            .direct_active
            .or_else(|| peer.direct_candidates.first().copied())?;
        if !peer.crypto.seal_into(peer.wire_peer_id, bytes, scratch) {
            return None;
        }
        Some(dest)
    }

    /// Queues an encrypted application datagram onto `outbox` (used by sans-IO probes).
    pub fn send_app(&mut self, _now: NetTime, peer_id: u64, bytes: &[u8]) {
        let mut buf = Vec::with_capacity(CRYPTO_OVERHEAD + bytes.len());
        if let Some(dest) = self.seal_app_into(peer_id, bytes, &mut buf) {
            self.push_outbox(dest, buf);
        }
    }

    /// Feeds one raw UDP datagram read from the socket.
    pub fn on_udp(&mut self, now: NetTime, from: SocketAddr, bytes: &[u8]) {
        // 1. STUN Binding response, only from a configured STUN server and
        //    only with the `tx_id` that was sent to that server.
        if self.stun_servers.contains(&from) && stun::is_stun(bytes) {
            if let Ok(msg) = stun::decode_message(bytes)
                && msg.msg_type == BINDING_SUCCESS
                && self.stun_tx.as_ref().is_some_and(|tx| {
                    tx.probes
                        .iter()
                        .any(|p| p.to == from && p.tx_id == msg.tx_id)
                })
            {
                if let Some(mapped) = msg.mapped_addr
                    && is_valid_candidate_addr(mapped, CandidateKind::Srflx)
                {
                    if self.srflx_addr != Some(mapped) {
                        self.srflx_addr = Some(mapped);
                        self.srflx_changed = true;
                    }
                    self.stun_answered_by = Some(from);
                }
                self.stun_tx = None;
                self.gather_done = true;
                self.recompute_deadline();
            }
            return;
        }

        // 2. Authenticated directional `KJKP` hole-punch probe (O(1) peer lookup).
        if bytes.len() == PUNCH_LEN && bytes[0..4] == PUNCH_MAGIC {
            self.handle_punch(now, from, bytes);
            return;
        }

        // 3. End-to-end encrypted `KJKE` datagram (O(1) peer lookup via header peer_id).
        if bytes.len() >= CRYPTO_OVERHEAD
            && bytes.len() <= MAX_RELAY_UDP
            && bytes[0..4] == CRYPTO_MAGIC
        {
            self.handle_encrypted(now, from, bytes);
        }
    }

    /// Drives the STUN retry and refresh timers and the hole-punch timers.
    /// Only a STUN resend allocates, a few times a minute at most.
    pub fn poll_timers(&mut self, now: NetTime) {
        if let Some(deadline) = self.cached_deadline
            && now < deadline
        {
            return;
        }

        let mut changed = false;
        if let Some(tx) = &mut self.stun_tx
            && now >= tx.next_retry_at
        {
            changed = true;
            if tx.attempts >= tx.max_attempts {
                // No server answered. The old public address stays, because a
                // lost answer does not mean the NAT mapping changed.
                self.stun_tx = None;
                self.stun_answered_by = None;
                self.gather_done = true;
            } else {
                tx.attempts += 1;
                tx.next_retry_at = now.plus(STUN_RETRY_US);
                let resend: Vec<(SocketAddr, Vec<u8>)> = tx
                    .probes
                    .iter()
                    .map(|p| (p.to, p.packet.to_vec()))
                    .collect();
                for (to, pkt) in resend {
                    self.push_outbox(to, pkt);
                }
            }
        }
        if let Some(at) = self.stun_refresh_at
            && now >= at
        {
            changed = true;
            self.stun_refresh_at = Some(now.plus(STUN_REFRESH_US));
            if self.stun_tx.is_none() {
                self.start_stun_round(now, STUN_REFRESH_ATTEMPTS);
            }
        }

        let prf_key = *self.prf_key;
        let mut prf_counter = self.prf_counter;
        let outbox = &mut self.outbox;

        for peer in self.peers.values_mut() {
            let Some(at) = peer.next_punch_at else {
                continue;
            };
            if now < at {
                continue;
            }
            changed = true;
            if peer.direct_active.is_some()
                || peer.direct_candidates.is_empty()
                || now.since(peer.punch_started) >= PUNCH_MAX_DURATION_US
            {
                peer.next_punch_at = None;
                continue;
            }
            let nonce = next_prf_nonce(&prf_key, &mut prf_counter);
            peer.record_nonce(nonce, None);
            let probe = peer.crypto.make_punch(PUNCH_PING, peer.wire_peer_id, nonce);
            for &addr in &peer.direct_candidates {
                if outbox.len() < MAX_OUTBOX {
                    outbox.push_back((addr, probe.to_vec()));
                }
            }
            peer.punch_attempts = peer.punch_attempts.saturating_add(1);
            let interval = if peer.punch_attempts < PUNCH_BURST_ATTEMPTS {
                PUNCH_INTERVAL_US
            } else {
                PUNCH_SLOW_INTERVAL_US
            };
            peer.next_punch_at = Some(now.plus(interval));
        }

        self.prf_counter = prf_counter;
        if changed {
            self.recompute_deadline();
        }
    }

    /// Next control UDP datagram queued to transmit.
    pub fn poll_udp_out(&mut self) -> Option<(SocketAddr, Vec<u8>)> {
        self.outbox.pop_front()
    }

    /// Next decrypted application datagram (`Peer::Relay(id)`).
    pub fn recv_app(&mut self) -> Option<Datagram> {
        self.inbox.pop_front()
    }

    /// Next time `poll_timers` needs to run.
    pub fn next_deadline(&self) -> Option<NetTime> {
        self.cached_deadline
    }

    /// Current route for `peer_id`, if registered.
    pub fn peer_route(&self, peer_id: u64) -> Option<RouteKind> {
        self.peers.get(&peer_id).map(|p| p.route)
    }

    /// Number of peers with a validated direct route that received authenticated
    /// traffic within the last 15 seconds.
    pub fn direct_peer_count(&self, now: NetTime) -> usize {
        self.peers
            .values()
            .filter(|p| {
                p.direct_active.is_some() && now.since(p.last_rx_at) < PEER_ACTIVE_WINDOW_US
            })
            .count()
    }

    /// Diagnostic snapshot of STUN address and per-peer routes.
    pub fn status(&self) -> RelayStatus {
        RelayStatus {
            srflx: self.srflx_addr,
            peer_routes: self.peers.iter().map(|(&id, p)| (id, p.route)).collect(),
        }
    }

    fn push_outbox(&mut self, to: SocketAddr, bytes: Vec<u8>) {
        if self.outbox.len() < MAX_OUTBOX {
            self.outbox.push_back((to, bytes));
        }
    }

    /// Sends one Binding request to the server that answered last, or to every
    /// server when none has answered yet.
    fn start_stun_round(&mut self, now: NetTime, max_attempts: u8) {
        let targets = match self.stun_answered_by {
            Some(server) => vec![server],
            None => self.stun_servers.clone(),
        };
        let mut probes = Vec::with_capacity(targets.len());
        for to in targets {
            let tx_id = self.next_tx_id();
            let packet = stun::encode_binding_request(tx_id);
            self.push_outbox(to, packet.to_vec());
            probes.push(StunProbe { to, tx_id, packet });
        }
        self.stun_tx = Some(PendingStun {
            probes,
            next_retry_at: now.plus(STUN_RETRY_US),
            attempts: 1,
            max_attempts,
        });
    }

    fn next_tx_id(&mut self) -> [u8; 12] {
        let count = self.prf_counter;
        self.prf_counter = self.prf_counter.wrapping_add(1);
        let mut msg = [0u8; 12];
        msg[0..4].copy_from_slice(b"STUN");
        msg[4..12].copy_from_slice(&count.to_le_bytes());
        let hash = blake3::keyed_hash(&self.prf_key, &msg);
        let mut out = [0u8; 12];
        out.copy_from_slice(&hash.as_bytes()[0..12]);
        out
    }

    fn send_punch_for_peer(&mut self, now: NetTime, peer_id: u64) {
        let prf_key = *self.prf_key;
        let mut prf_counter = self.prf_counter;
        let outbox = &mut self.outbox;
        if let Some(peer) = self.peers.get_mut(&peer_id) {
            if peer.direct_active.is_some() || peer.direct_candidates.is_empty() {
                peer.next_punch_at = None;
            } else {
                let nonce = next_prf_nonce(&prf_key, &mut prf_counter);
                peer.record_nonce(nonce, None);
                let probe = peer.crypto.make_punch(PUNCH_PING, peer.wire_peer_id, nonce);
                for &addr in &peer.direct_candidates {
                    if outbox.len() < MAX_OUTBOX {
                        outbox.push_back((addr, probe.to_vec()));
                    }
                }
                peer.punch_attempts = peer.punch_attempts.saturating_add(1);
                peer.next_punch_at = Some(now.plus(PUNCH_INTERVAL_US));
            }
        }
        self.prf_counter = prf_counter;
    }

    fn resolve_peer_key(&self, wire_peer_id: u64) -> Option<u64> {
        match self.role {
            Role::Host => self
                .peers
                .contains_key(&wire_peer_id)
                .then_some(wire_peer_id),
            Role::Guest => {
                if wire_peer_id != self.local_guest_id {
                    return None;
                }
                self.peers.keys().next().copied()
            }
        }
    }

    fn handle_punch(&mut self, now: NetTime, from: SocketAddr, bytes: &[u8]) {
        let wire_id = u64::from_le_bytes([
            bytes[5], bytes[6], bytes[7], bytes[8], bytes[9], bytes[10], bytes[11], bytes[12],
        ]);
        let Some(peer_key) = self.resolve_peer_key(wire_id) else {
            return;
        };
        let prf_key = *self.prf_key;
        let mut prf_counter = self.prf_counter;
        let mut replies: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
        let mut changed_deadline = false;

        if let Some(peer) = self.peers.get_mut(&peer_key)
            && let Some((kind, verified_wire_id, nonce)) = peer.crypto.verify_punch(bytes)
            && verified_wire_id == peer.wire_peer_id
        {
            peer.last_rx_at = now;
            match kind {
                PUNCH_PING => {
                    // Always answer a valid authenticated Ping with a Pong echoing its nonce.
                    let pong = peer.crypto.make_punch(PUNCH_PONG, peer.wire_peer_id, nonce);
                    replies.push((from, pong.to_vec()));
                    // If we haven't validated a direct route yet, send our own challenged Ping
                    // to `from` (rate-limited to avoid 2x reflection amplification).
                    if peer.direct_active.is_none()
                        && peer.can_challenge(now, REACTIVE_CHALLENGE_MIN_US)
                    {
                        let challenge = next_prf_nonce(&prf_key, &mut prf_counter);
                        peer.record_nonce(challenge, Some(from));
                        peer.last_challenge_at = Some(now);
                        let ping = peer
                            .crypto
                            .make_punch(PUNCH_PING, peer.wire_peer_id, challenge);
                        replies.push((from, ping.to_vec()));
                    }
                }
                // Promote or migrate `direct_active` ONLY when the remote peer echoes one
                // of our pending challenge nonces from the matching address.
                PUNCH_PONG if peer.consume_nonce(nonce, from) => {
                    peer.direct_active = Some(from);
                    peer.route = RouteKind::Direct(from);
                    peer.next_punch_at = None;
                    changed_deadline = true;
                }
                _ => {}
            }
        }

        self.prf_counter = prf_counter;
        for (to, pkt) in replies {
            self.push_outbox(to, pkt);
        }
        if changed_deadline {
            self.recompute_deadline();
        }
    }

    fn handle_encrypted(&mut self, now: NetTime, from: SocketAddr, bytes: &[u8]) {
        let wire_id = u64::from_le_bytes([
            bytes[4], bytes[5], bytes[6], bytes[7], bytes[8], bytes[9], bytes[10], bytes[11],
        ]);
        let Some(peer_key) = self.resolve_peer_key(wire_id) else {
            return;
        };
        let Some(peer) = self.peers.get_mut(&peer_key) else {
            return;
        };
        let Some(plaintext) = peer.crypto.open(bytes) else {
            return;
        };
        peer.last_rx_at = now;
        // Never overwrite `direct_active` on a passive packet; if the peer has no
        // route yet or its NAT rebound to a new address, send a rate-limited
        // challenge PING pinned to `from` and switch only once PONG returns.
        let mut probe_reply = None;
        let should_challenge = match peer.direct_active {
            None => {
                peer.direct_candidates.contains(&from)
                    && peer.can_challenge(now, REACTIVE_CHALLENGE_MIN_US)
            }
            Some(active) if active != from => peer.can_challenge(now, MIGRATION_CHALLENGE_MIN_US),
            Some(_) => false,
        };
        if should_challenge {
            let prf_key = *self.prf_key;
            let mut prf_counter = self.prf_counter;
            let challenge = next_prf_nonce(&prf_key, &mut prf_counter);
            peer.record_nonce(challenge, Some(from));
            peer.last_challenge_at = Some(now);
            probe_reply = Some((
                from,
                peer.crypto
                    .make_punch(PUNCH_PING, peer.wire_peer_id, challenge)
                    .to_vec(),
            ));
            self.prf_counter = prf_counter;
        }
        if self.inbox.len() < MAX_INBOX {
            self.inbox.push_back(Datagram {
                from: Peer::Relay(peer_key),
                at: now,
                bytes: plaintext,
            });
        }
        if let Some((to, pkt)) = probe_reply {
            self.push_outbox(to, pkt);
        }
    }

    fn recompute_deadline(&mut self) {
        let mut best: Option<NetTime> = None;
        let mut consider = |t: NetTime| {
            best = Some(best.map_or(t, |cur| cur.min(t)));
        };
        if let Some(tx) = &self.stun_tx {
            consider(tx.next_retry_at);
        }
        if let Some(at) = self.stun_refresh_at {
            consider(at);
        }
        for peer in self.peers.values() {
            if let Some(at) = peer.next_punch_at {
                consider(at);
            }
        }
        self.cached_deadline = best;
    }
}

fn next_prf_nonce(prf_key: &[u8; 32], counter: &mut u64) -> [u8; 8] {
    let count = *counter;
    *counter = counter.wrapping_add(1);
    let mut msg = [0u8; 12];
    msg[0..4].copy_from_slice(b"PNCH");
    msg[4..12].copy_from_slice(&count.to_le_bytes());
    let hash = blake3::keyed_hash(prf_key, &msg);
    let mut out = [0u8; 8];
    out.copy_from_slice(&hash.as_bytes()[0..8]);
    out
}

/// Formats a 32-byte key as 64 lowercase hex characters.
pub fn encode_hex32(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Parses 64 ASCII hex characters into a 32-byte key without UTF-8 slicing.
pub fn decode_hex32(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let hex_val = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = hex_val(bytes[i * 2])?;
        let lo = hex_val(bytes[i * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}
