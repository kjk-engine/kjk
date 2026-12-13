//! Sans-IO join-code relay engine: STUN NAT discovery, UDP hole-punching,
//! Cloudflare Realtime TURN (`ChannelBind`) fallback, and end-to-end
//! X25519 + ChaCha20-Poly1305 encryption.
//!
//! No sockets or wall clocks live here: every step takes a `NetTime` and
//! produces `(SocketAddr, Vec<u8>)` UDP datagrams to send and decrypted
//! `Datagram`s with `Peer::Relay(id)` for the session layer above. Because
//! `Peer::Relay(id)` stays constant when a peer promotes from TURN to direct
//! UDP (or falls back), `net::session` sees zero interruption across route
//! switches.

use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::stun_turn::{
    self, ALLOCATE_ERROR, ALLOCATE_SUCCESS, AuthParams, BINDING_SUCCESS, CHANNEL_BIND_ERROR,
    CHANNEL_BIND_SUCCESS, CHANNEL_MIN, CREATE_PERMISSION_ERROR, CREATE_PERMISSION_SUCCESS,
    DATA_INDICATION, REFRESH_ERROR, REFRESH_SUCCESS,
};
use crate::{Datagram, MAX_DATAGRAM, NetTime, Peer};

/// Wire prefix for authenticated UDP hole-punch probes.
pub const PUNCH_MAGIC: [u8; 4] = *b"KJKP";
/// Wire prefix for end-to-end encrypted relay datagrams.
pub const CRYPTO_MAGIC: [u8; 4] = *b"KJKE";
/// Total length of a `KJKP` punch probe (`magic(4) + kind(1) + peer_id(8) + mac(16)`).
pub const PUNCH_LEN: usize = 29;
/// Overhead of `KJKE` framing (`magic(4) + seq(8) + Poly1305 tag(16)`).
pub const CRYPTO_OVERHEAD: usize = 28;
/// Maximum raw UDP packet emitted or accepted by the relay socket (`1120 + 28 + 4`).
pub const MAX_RELAY_UDP: usize =
    MAX_DATAGRAM + CRYPTO_OVERHEAD + stun_turn::CHANNEL_DATA_HEADER_LEN;

const PUNCH_PING: u8 = 0;
const PUNCH_PONG: u8 = 1;

const STUN_RETRY_US: u64 = 250_000;
const STUN_MAX_ATTEMPTS: u8 = 5;
const GATHER_TIMEOUT_US: u64 = 2_000_000;
const PUNCH_INTERVAL_US: u64 = 50_000;
const PUNCH_BURST_ATTEMPTS: u8 = 24;
const PUNCH_UPGRADE_INTERVAL_US: u64 = 5_000_000;
const CHANNEL_REFRESH_US: u64 = 480_000_000;
const DEFAULT_TURN_LIFETIME_SECS: u32 = 600;
const MIN_REFRESH_US: u64 = 30_000_000;
const REPLAY_WINDOW: u64 = 64;

/// Which side of the relay room this engine runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Host,
    Guest,
}

/// Kind of UDP candidate exchanged through the signaling Worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateKind {
    Srflx,
    Relay,
    Host,
}

impl CandidateKind {
    pub fn as_str(self) -> &'static str {
        match self {
            CandidateKind::Srflx => "srflx",
            CandidateKind::Relay => "relay",
            CandidateKind::Host => "host",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "srflx" => Some(CandidateKind::Srflx),
            "relay" => Some(CandidateKind::Relay),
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
    Turn(u16),
}

/// Per-peer X25519 + ChaCha20-Poly1305 session cipher with 64-packet anti-replay.
pub struct PeerCrypto {
    send_cipher: ChaCha20Poly1305,
    recv_cipher: ChaCha20Poly1305,
    punch_key: [u8; 32],
    send_seq: u64,
    recv_max_seq: u64,
    recv_window: u64,
}

impl PeerCrypto {
    /// Derives directional AEAD keys and a hole-punch MAC key from an X25519 exchange.
    pub fn new(local_secret: &StaticSecret, remote_pubkey: [u8; 32], role: Role) -> Self {
        let shared = local_secret.diffie_hellman(&PublicKey::from(remote_pubkey));
        let h2g = blake3::derive_key("kjk relay v1 host->guest", shared.as_bytes());
        let g2h = blake3::derive_key("kjk relay v1 guest->host", shared.as_bytes());
        let punch_key = blake3::derive_key("kjk relay v1 punch", shared.as_bytes());
        let (send_key, recv_key) = match role {
            Role::Host => (h2g, g2h),
            Role::Guest => (g2h, h2g),
        };
        Self {
            send_cipher: ChaCha20Poly1305::new(Key::from_slice(&send_key)),
            recv_cipher: ChaCha20Poly1305::new(Key::from_slice(&recv_key)),
            punch_key,
            send_seq: 1,
            recv_max_seq: 0,
            recv_window: 0,
        }
    }

    /// Encrypts `plaintext` into a `KJKE` datagram.
    pub fn seal(&mut self, plaintext: &[u8]) -> Option<Vec<u8>> {
        if plaintext.len() > MAX_DATAGRAM {
            return None;
        }
        let seq = self.send_seq;
        self.send_seq = self.send_seq.checked_add(1)?;
        let mut header = [0u8; 12];
        header[0..4].copy_from_slice(&CRYPTO_MAGIC);
        header[4..12].copy_from_slice(&seq.to_le_bytes());
        let mut nonce_bytes = [0u8; 12];
        nonce_bytes[4..12].copy_from_slice(&seq.to_le_bytes());
        let ciphertext = self
            .send_cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: plaintext,
                    aad: &header,
                },
            )
            .ok()?;
        let mut out = Vec::with_capacity(12 + ciphertext.len());
        out.extend_from_slice(&header);
        out.extend_from_slice(&ciphertext);
        Some(out)
    }

    /// Decrypts and authenticates a `KJKE` datagram, rejecting replays and tampering.
    pub fn open(&mut self, datagram: &[u8]) -> Option<Vec<u8>> {
        if datagram.len() < CRYPTO_OVERHEAD || datagram[0..4] != CRYPTO_MAGIC {
            return None;
        }
        let seq = u64::from_le_bytes([
            datagram[4],
            datagram[5],
            datagram[6],
            datagram[7],
            datagram[8],
            datagram[9],
            datagram[10],
            datagram[11],
        ]);
        if seq == 0 || !self.check_replay_candidate(seq) {
            return None;
        }
        let mut nonce_bytes = [0u8; 12];
        nonce_bytes[4..12].copy_from_slice(&seq.to_le_bytes());
        let plaintext = self
            .recv_cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &datagram[12..],
                    aad: &datagram[0..12],
                },
            )
            .ok()?;
        if plaintext.len() > MAX_DATAGRAM {
            return None;
        }
        self.record_replay(seq);
        Some(plaintext)
    }

    /// Encodes an authenticated `KJKP` UDP hole-punch probe.
    pub fn make_punch(&self, kind: u8, peer_id: u64) -> [u8; PUNCH_LEN] {
        let mut out = [0u8; PUNCH_LEN];
        out[0..4].copy_from_slice(&PUNCH_MAGIC);
        out[4] = kind;
        out[5..13].copy_from_slice(&peer_id.to_le_bytes());
        let tag = blake3::keyed_hash(&self.punch_key, &out[0..13]);
        out[13..29].copy_from_slice(&tag.as_bytes()[0..16]);
        out
    }

    /// Verifies an authenticated `KJKP` probe and returns `(kind, peer_id)`.
    pub fn verify_punch(&self, datagram: &[u8]) -> Option<(u8, u64)> {
        if datagram.len() != PUNCH_LEN || datagram[0..4] != PUNCH_MAGIC {
            return None;
        }
        let expected = blake3::keyed_hash(&self.punch_key, &datagram[0..13]);
        let mut diff = 0u8;
        for (a, b) in expected.as_bytes()[0..16].iter().zip(&datagram[13..29]) {
            diff |= a ^ b;
        }
        if diff != 0 {
            return None;
        }
        let kind = datagram[4];
        let peer_id = u64::from_le_bytes([
            datagram[5],
            datagram[6],
            datagram[7],
            datagram[8],
            datagram[9],
            datagram[10],
            datagram[11],
            datagram[12],
        ]);
        Some((kind, peer_id))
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

#[derive(Debug, Clone)]
struct PendingTx {
    tx_id: [u8; 12],
    packet: Vec<u8>,
    to: SocketAddr,
    next_retry_at: NetTime,
    attempts: u8,
}

#[derive(Debug, Clone)]
enum TurnState {
    Disabled,
    Unauthenticated {
        pending: PendingTx,
    },
    Authenticating {
        auth: AuthParams,
        pending: PendingTx,
    },
    Active {
        relayed_addr: SocketAddr,
        auth: AuthParams,
        next_refresh_at: NetTime,
        refresh_tx: Option<PendingTx>,
    },
    Failed(String),
}

#[derive(Debug, Clone)]
enum ChannelState {
    Unbound,
    CreatingPermission {
        channel: u16,
        target: SocketAddr,
        pending: PendingTx,
    },
    Binding {
        channel: u16,
        target: SocketAddr,
        pending: PendingTx,
    },
    Bound {
        channel: u16,
        target: SocketAddr,
        next_refresh_at: NetTime,
        refresh_tx: Option<PendingTx>,
    },
}

struct RelayPeerState {
    id: u64,
    crypto: PeerCrypto,
    direct_candidates: Vec<SocketAddr>,
    turn_target: Option<SocketAddr>,
    direct_active: Option<SocketAddr>,
    channel_state: ChannelState,
    punch_attempts: u8,
    next_punch_at: Option<NetTime>,
    route: RouteKind,
}

/// Snapshot of the engine's status for telemetry and UI badges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayStatus {
    pub srflx: Option<SocketAddr>,
    pub relayed: Option<SocketAddr>,
    pub turn_error: Option<String>,
    pub peer_routes: Vec<(u64, RouteKind)>,
}

/// Sans-IO STUN/TURN + hole-punching + E2E encryption engine.
pub struct RelayEngine {
    role: Role,
    relay_only: bool,
    local_secret: StaticSecret,
    local_pubkey: [u8; 32],
    tx_counter: u64,
    tx_seed: u64,
    stun_server: Option<SocketAddr>,
    turn_server: Option<SocketAddr>,
    turn_creds: Option<(String, String)>,
    gather_started: Option<NetTime>,
    stun_tx: Option<PendingTx>,
    srflx_addr: Option<SocketAddr>,
    turn_state: TurnState,
    next_channel: u16,
    peers: BTreeMap<u64, RelayPeerState>,
    channel_to_peer: BTreeMap<u16, u64>,
    outbox: VecDeque<(SocketAddr, Vec<u8>)>,
    inbox: VecDeque<Datagram>,
}

impl RelayEngine {
    /// Creates a new sans-IO engine. `secret_bytes` seeds the ephemeral X25519 key;
    /// `tx_seed` seeds deterministic STUN/TURN transaction IDs.
    pub fn new(
        role: Role,
        secret_bytes: [u8; 32],
        tx_seed: u64,
        stun_server: Option<SocketAddr>,
        turn_server: Option<SocketAddr>,
        turn_creds: Option<(String, String)>,
        relay_only: bool,
    ) -> Self {
        let local_secret = StaticSecret::from(secret_bytes);
        let local_pubkey = PublicKey::from(&local_secret).to_bytes();
        Self {
            role,
            relay_only,
            local_secret,
            local_pubkey,
            tx_counter: 1,
            tx_seed,
            stun_server,
            turn_server,
            turn_creds,
            gather_started: None,
            stun_tx: None,
            srflx_addr: None,
            turn_state: TurnState::Disabled,
            next_channel: CHANNEL_MIN,
            peers: BTreeMap::new(),
            channel_to_peer: BTreeMap::new(),
            outbox: VecDeque::new(),
            inbox: VecDeque::new(),
        }
    }

    /// Our 32-byte X25519 public key (sent to the signaling Worker as 64 hex chars).
    pub fn local_pubkey(&self) -> [u8; 32] {
        self.local_pubkey
    }

    /// Starts STUN discovery and TURN allocation in parallel.
    pub fn start_gather(&mut self, now: NetTime) {
        self.gather_started = Some(now);
        if !self.relay_only
            && let Some(stun_addr) = self.stun_server
        {
            let tx_id = self.next_tx_id();
            let packet = stun_turn::encode_binding_request(tx_id);
            self.outbox.push_back((stun_addr, packet.clone()));
            self.stun_tx = Some(PendingTx {
                tx_id,
                packet,
                to: stun_addr,
                next_retry_at: now.plus(STUN_RETRY_US),
                attempts: 1,
            });
        }
        if let (Some(turn_addr), Some(_)) = (self.turn_server, &self.turn_creds) {
            let tx_id = self.next_tx_id();
            let packet = stun_turn::encode_allocate_request(tx_id, None);
            self.outbox.push_back((turn_addr, packet.clone()));
            self.turn_state = TurnState::Unauthenticated {
                pending: PendingTx {
                    tx_id,
                    packet,
                    to: turn_addr,
                    next_retry_at: now.plus(STUN_RETRY_US),
                    attempts: 1,
                },
            };
        }
    }

    /// Whether candidate gathering finished (both STUN and TURN settled, or timed out).
    pub fn gather_ready(&self, now: NetTime) -> bool {
        let Some(started) = self.gather_started else {
            return false;
        };
        if now.since(started) >= GATHER_TIMEOUT_US {
            return true;
        }
        let stun_done = self.stun_tx.is_none();
        let turn_done = matches!(
            self.turn_state,
            TurnState::Disabled | TurnState::Active { .. } | TurnState::Failed(_)
        );
        stun_done && turn_done
    }

    /// Gathered local candidates (`srflx` and/or `relay`) ready to upload to signaling.
    pub fn local_candidates(&self) -> Vec<Candidate> {
        let mut out = Vec::new();
        if !self.relay_only
            && let Some(srflx) = self.srflx_addr
        {
            out.push(Candidate {
                kind: CandidateKind::Srflx,
                addr: srflx,
            });
        }
        if let TurnState::Active { relayed_addr, .. } = &self.turn_state {
            out.push(Candidate {
                kind: CandidateKind::Relay,
                addr: *relayed_addr,
            });
        }
        out
    }

    /// Registers a peer discovered through signaling and begins hole-punching + TURN bind.
    pub fn add_peer(
        &mut self,
        now: NetTime,
        peer_id: u64,
        remote_pubkey: [u8; 32],
        candidates: &[Candidate],
    ) {
        let crypto = PeerCrypto::new(&self.local_secret, remote_pubkey, self.role);
        let mut direct_candidates = Vec::new();
        let mut relay_cand = None;
        let mut srflx_cand = None;
        for cand in candidates {
            match cand.kind {
                CandidateKind::Host => {
                    if !self.relay_only && !direct_candidates.contains(&cand.addr) {
                        direct_candidates.push(cand.addr);
                    }
                }
                CandidateKind::Srflx => {
                    srflx_cand = Some(cand.addr);
                    if !self.relay_only && !direct_candidates.contains(&cand.addr) {
                        direct_candidates.push(cand.addr);
                    }
                }
                CandidateKind::Relay => {
                    relay_cand = Some(cand.addr);
                }
            }
        }
        // If we do not have our own TURN allocation, a peer's TURN relay address
        // is still reachable by direct UDP from us.
        if !self.relay_only
            && matches!(self.turn_state, TurnState::Disabled | TurnState::Failed(_))
            && let Some(r) = relay_cand
            && !direct_candidates.contains(&r)
        {
            direct_candidates.push(r);
        }
        let turn_target = relay_cand.or(srflx_cand);

        let next_punch_at = if !self.relay_only && !direct_candidates.is_empty() {
            Some(now)
        } else {
            None
        };

        let peer = RelayPeerState {
            id: peer_id,
            crypto,
            direct_candidates,
            turn_target,
            direct_active: None,
            channel_state: ChannelState::Unbound,
            punch_attempts: 0,
            next_punch_at,
            route: RouteKind::Connecting,
        };
        self.peers.insert(peer_id, peer);
        self.send_punch_burst(now, peer_id);
        self.maybe_start_channel_bind(now, peer_id);
    }

    /// Encrypts and queues an application datagram (`kjk` wire bytes) for `peer_id`.
    pub fn send_app(&mut self, _now: NetTime, peer_id: u64, bytes: &[u8]) {
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return;
        };
        let Some(sealed) = peer.crypto.seal(bytes) else {
            return;
        };
        if !self.relay_only
            && let Some(direct) = peer.direct_active
        {
            self.outbox.push_back((direct, sealed));
            return;
        }
        if let (Some(turn_addr), ChannelState::Bound { channel, .. }) =
            (self.turn_server, &peer.channel_state)
            && let Some(framed) = stun_turn::encode_channel_data(*channel, &sealed)
        {
            self.outbox.push_back((turn_addr, framed));
            return;
        }
        // Before punching settles, also try the first direct candidate opportunistically.
        if !self.relay_only
            && let Some(&candidate) = peer.direct_candidates.first()
        {
            self.outbox.push_back((candidate, sealed));
        }
    }

    /// Feeds one raw UDP datagram read from the socket.
    pub fn on_udp(&mut self, now: NetTime, from: SocketAddr, bytes: &[u8]) {
        // 1. TURN ChannelData from the TURN server.
        if self.turn_server == Some(from) && stun_turn::is_channel_data(bytes) {
            if let Some((channel, payload)) = stun_turn::decode_channel_data(bytes)
                && let Some(&peer_id) = self.channel_to_peer.get(&channel)
            {
                self.handle_peer_payload(now, peer_id, from, payload, true);
            }
            return;
        }

        // 2. STUN / TURN control message or Data Indication.
        if stun_turn::is_stun(bytes) {
            if let Ok(msg) = stun_turn::decode_message(bytes) {
                self.handle_stun_message(now, from, msg);
            }
            return;
        }

        // 3. Direct UDP punch probe or encrypted datagram.
        if self.relay_only {
            return;
        }
        if bytes.len() == PUNCH_LEN && bytes[0..4] == PUNCH_MAGIC {
            self.handle_direct_punch(now, from, bytes);
            return;
        }
        if bytes.len() >= CRYPTO_OVERHEAD && bytes[0..4] == CRYPTO_MAGIC {
            self.handle_direct_encrypted(now, from, bytes);
        }
    }

    /// Drives STUN/TURN retries, hole-punch intervals, and TURN refreshes.
    pub fn poll_timers(&mut self, now: NetTime) {
        // STUN binding retries.
        if let Some(tx) = &mut self.stun_tx
            && now >= tx.next_retry_at
        {
            if tx.attempts >= STUN_MAX_ATTEMPTS {
                self.stun_tx = None;
            } else {
                tx.attempts += 1;
                tx.next_retry_at = now.plus(STUN_RETRY_US);
                self.outbox.push_back((tx.to, tx.packet.clone()));
            }
        }

        // TURN allocate / refresh retries.
        let mut trigger_refresh = false;
        let mut fail_turn = None;
        match &mut self.turn_state {
            TurnState::Unauthenticated { pending } | TurnState::Authenticating { pending, .. } => {
                if now >= pending.next_retry_at {
                    if pending.attempts >= STUN_MAX_ATTEMPTS {
                        fail_turn = Some("TURN allocation timed out".to_string());
                    } else {
                        pending.attempts += 1;
                        pending.next_retry_at = now.plus(STUN_RETRY_US);
                        self.outbox.push_back((pending.to, pending.packet.clone()));
                    }
                }
            }
            TurnState::Active {
                next_refresh_at,
                refresh_tx,
                ..
            } => {
                if let Some(tx) = refresh_tx {
                    if now >= tx.next_retry_at {
                        if tx.attempts >= STUN_MAX_ATTEMPTS {
                            *refresh_tx = None;
                        } else {
                            tx.attempts += 1;
                            tx.next_retry_at = now.plus(STUN_RETRY_US);
                            self.outbox.push_back((tx.to, tx.packet.clone()));
                        }
                    }
                } else if now >= *next_refresh_at {
                    trigger_refresh = true;
                }
            }
            TurnState::Disabled | TurnState::Failed(_) => {}
        }
        if let Some(err) = fail_turn {
            self.turn_state = TurnState::Failed(err);
        } else if trigger_refresh {
            self.send_turn_refresh(now);
        }

        // Per-peer hole-punch timers and TURN channel retries/refreshes.
        let peer_ids: Vec<u64> = self.peers.keys().copied().collect();
        for peer_id in peer_ids {
            let needs_punch = self
                .peers
                .get(&peer_id)
                .and_then(|p| p.next_punch_at)
                .is_some_and(|at| now >= at);
            if needs_punch {
                self.send_punch_burst(now, peer_id);
            }
            self.poll_peer_channel(now, peer_id);
        }
    }

    /// Queues a TURN `Refresh(lifetime = 0)` to cleanly release the allocation.
    pub fn deallocate(&mut self) {
        if let (Some(turn_addr), TurnState::Active { auth, .. }) =
            (self.turn_server, &self.turn_state)
        {
            let auth = auth.clone();
            let tx_id = self.next_tx_id();
            let packet = stun_turn::encode_refresh_request(tx_id, 0, &auth);
            self.outbox.push_back((turn_addr, packet));
        }
        self.turn_state = TurnState::Disabled;
    }

    /// Next raw UDP datagram to transmit on the socket.
    pub fn poll_udp_out(&mut self) -> Option<(SocketAddr, Vec<u8>)> {
        self.outbox.pop_front()
    }

    /// Next decrypted application datagram (`Peer::Relay(id)`).
    pub fn recv_app(&mut self) -> Option<Datagram> {
        self.inbox.pop_front()
    }

    /// Next time `poll_timers` needs to run.
    pub fn next_deadline(&self) -> Option<NetTime> {
        let mut best: Option<NetTime> = None;
        let mut consider = |t: NetTime| {
            best = Some(best.map_or(t, |cur| cur.min(t)));
        };
        if let Some(tx) = &self.stun_tx {
            consider(tx.next_retry_at);
        }
        match &self.turn_state {
            TurnState::Unauthenticated { pending } | TurnState::Authenticating { pending, .. } => {
                consider(pending.next_retry_at);
            }
            TurnState::Active {
                next_refresh_at,
                refresh_tx,
                ..
            } => {
                if let Some(tx) = refresh_tx {
                    consider(tx.next_retry_at);
                } else {
                    consider(*next_refresh_at);
                }
            }
            TurnState::Disabled | TurnState::Failed(_) => {}
        }
        for peer in self.peers.values() {
            if let Some(at) = peer.next_punch_at {
                consider(at);
            }
            match &peer.channel_state {
                ChannelState::CreatingPermission { pending, .. }
                | ChannelState::Binding { pending, .. } => consider(pending.next_retry_at),
                ChannelState::Bound {
                    next_refresh_at,
                    refresh_tx,
                    ..
                } => {
                    if let Some(tx) = refresh_tx {
                        consider(tx.next_retry_at);
                    } else {
                        consider(*next_refresh_at);
                    }
                }
                ChannelState::Unbound => {}
            }
        }
        best
    }

    /// Current route for `peer_id`, if registered.
    pub fn peer_route(&self, peer_id: u64) -> Option<RouteKind> {
        self.peers.get(&peer_id).map(|p| p.route)
    }

    /// Diagnostic snapshot of gathered addresses and per-peer routes.
    pub fn status(&self) -> RelayStatus {
        let (relayed, turn_error) = match &self.turn_state {
            TurnState::Active { relayed_addr, .. } => (Some(*relayed_addr), None),
            TurnState::Failed(err) => (None, Some(err.clone())),
            _ => (None, None),
        };
        RelayStatus {
            srflx: self.srflx_addr,
            relayed,
            turn_error,
            peer_routes: self.peers.iter().map(|(&id, p)| (id, p.route)).collect(),
        }
    }

    fn next_tx_id(&mut self) -> [u8; 12] {
        let count = self.tx_counter;
        self.tx_counter = self.tx_counter.wrapping_add(1);
        let mixed = (self.tx_seed ^ count.wrapping_mul(0x9E37_79B9_7F4A_7C15))
            .wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mut id = [0u8; 12];
        id[0..8].copy_from_slice(&mixed.to_le_bytes());
        id[8..12].copy_from_slice(&(count as u32).to_le_bytes());
        id
    }

    fn send_punch_burst(&mut self, now: NetTime, peer_id: u64) {
        if self.relay_only {
            return;
        }
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return;
        };
        if peer.direct_active.is_some() || peer.direct_candidates.is_empty() {
            peer.next_punch_at = None;
            return;
        }
        let wire_id = match self.role {
            Role::Host => peer.id,
            Role::Guest => peer.id,
        };
        let probe = peer.crypto.make_punch(PUNCH_PING, wire_id);
        for &addr in &peer.direct_candidates {
            self.outbox.push_back((addr, probe.to_vec()));
        }
        peer.punch_attempts = peer.punch_attempts.saturating_add(1);
        let interval = if peer.punch_attempts < PUNCH_BURST_ATTEMPTS {
            PUNCH_INTERVAL_US
        } else {
            PUNCH_UPGRADE_INTERVAL_US
        };
        peer.next_punch_at = Some(now.plus(interval));
    }

    fn maybe_start_channel_bind(&mut self, now: NetTime, peer_id: u64) {
        let (Some(turn_addr), TurnState::Active { auth, .. }) =
            (self.turn_server, &self.turn_state)
        else {
            return;
        };
        let auth = auth.clone();
        let target = match self.peers.get(&peer_id) {
            Some(peer) if matches!(peer.channel_state, ChannelState::Unbound) => peer.turn_target,
            _ => return,
        };
        let Some(target) = target else {
            return;
        };
        let channel = self.next_channel;
        if channel > stun_turn::CHANNEL_MAX {
            return;
        }
        self.next_channel = self.next_channel.saturating_add(1);
        let tx_id = self.next_tx_id();
        let packet = stun_turn::encode_create_permission_request(tx_id, target, &auth);
        self.outbox.push_back((turn_addr, packet.clone()));
        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.channel_state = ChannelState::CreatingPermission {
                channel,
                target,
                pending: PendingTx {
                    tx_id,
                    packet,
                    to: turn_addr,
                    next_retry_at: now.plus(STUN_RETRY_US),
                    attempts: 1,
                },
            };
        }
    }

    fn send_turn_refresh(&mut self, now: NetTime) {
        let (Some(turn_addr), TurnState::Active { auth, .. }) =
            (self.turn_server, &self.turn_state)
        else {
            return;
        };
        let auth = auth.clone();
        let tx_id = self.next_tx_id();
        let packet = stun_turn::encode_refresh_request(tx_id, DEFAULT_TURN_LIFETIME_SECS, &auth);
        self.outbox.push_back((turn_addr, packet.clone()));
        if let TurnState::Active { refresh_tx, .. } = &mut self.turn_state {
            *refresh_tx = Some(PendingTx {
                tx_id,
                packet,
                to: turn_addr,
                next_retry_at: now.plus(STUN_RETRY_US),
                attempts: 1,
            });
        }
    }

    fn poll_peer_channel(&mut self, now: NetTime, peer_id: u64) {
        let mut start_refresh = None;
        if let Some(peer) = self.peers.get_mut(&peer_id) {
            match &mut peer.channel_state {
                ChannelState::CreatingPermission { pending, .. }
                | ChannelState::Binding { pending, .. } => {
                    if now >= pending.next_retry_at {
                        if pending.attempts >= STUN_MAX_ATTEMPTS {
                            peer.channel_state = ChannelState::Unbound;
                        } else {
                            pending.attempts += 1;
                            pending.next_retry_at = now.plus(STUN_RETRY_US);
                            self.outbox.push_back((pending.to, pending.packet.clone()));
                        }
                    }
                }
                ChannelState::Bound {
                    channel,
                    target,
                    next_refresh_at,
                    refresh_tx,
                } => {
                    if let Some(tx) = refresh_tx {
                        if now >= tx.next_retry_at {
                            if tx.attempts >= STUN_MAX_ATTEMPTS {
                                *refresh_tx = None;
                            } else {
                                tx.attempts += 1;
                                tx.next_retry_at = now.plus(STUN_RETRY_US);
                                self.outbox.push_back((tx.to, tx.packet.clone()));
                            }
                        }
                    } else if now >= *next_refresh_at && peer.direct_active.is_none() {
                        start_refresh = Some((*channel, *target));
                    }
                }
                ChannelState::Unbound => {}
            }
        }
        if let Some((channel, target)) = start_refresh
            && let (Some(turn_addr), TurnState::Active { auth, .. }) =
                (self.turn_server, &self.turn_state)
        {
            let auth = auth.clone();
            let tx_id = self.next_tx_id();
            let packet = stun_turn::encode_channel_bind_request(tx_id, channel, target, &auth);
            self.outbox.push_back((turn_addr, packet.clone()));
            if let Some(peer) = self.peers.get_mut(&peer_id)
                && let ChannelState::Bound { refresh_tx, .. } = &mut peer.channel_state
            {
                *refresh_tx = Some(PendingTx {
                    tx_id,
                    packet,
                    to: turn_addr,
                    next_retry_at: now.plus(STUN_RETRY_US),
                    attempts: 1,
                });
            }
        }
    }

    fn handle_stun_message(&mut self, now: NetTime, from: SocketAddr, msg: stun_turn::StunMessage) {
        // STUN Binding response.
        if msg.msg_type == BINDING_SUCCESS
            && self
                .stun_tx
                .as_ref()
                .is_some_and(|tx| tx.tx_id == msg.tx_id)
        {
            if let Some(mapped) = msg.mapped_addr {
                self.srflx_addr = Some(mapped);
            }
            self.stun_tx = None;
            return;
        }

        // TURN Data Indication (fallback delivery before ChannelBind settles).
        if msg.msg_type == DATA_INDICATION && self.turn_server == Some(from) {
            if let (Some(peer_addr), Some(data)) = (msg.peer_addr, msg.data)
                && let Some(peer_id) = self.find_peer_by_turn_target(peer_addr)
            {
                self.handle_peer_payload(now, peer_id, from, &data, true);
            }
            return;
        }

        // TURN Allocate 401 challenge.
        if msg.msg_type == ALLOCATE_ERROR
            && let TurnState::Unauthenticated { pending } = &self.turn_state
            && pending.tx_id == msg.tx_id
        {
            if let (
                Some((401, _)),
                Some(realm),
                Some(nonce),
                Some((username, password)),
                Some(turn_addr),
            ) = (
                msg.error_code,
                msg.realm,
                msg.nonce,
                self.turn_creds.clone(),
                self.turn_server,
            ) {
                let auth = AuthParams {
                    username,
                    password,
                    realm,
                    nonce,
                };
                let tx_id = self.next_tx_id();
                let packet = stun_turn::encode_allocate_request(tx_id, Some(&auth));
                self.outbox.push_back((turn_addr, packet.clone()));
                self.turn_state = TurnState::Authenticating {
                    auth,
                    pending: PendingTx {
                        tx_id,
                        packet,
                        to: turn_addr,
                        next_retry_at: now.plus(STUN_RETRY_US),
                        attempts: 1,
                    },
                };
            } else {
                self.turn_state = TurnState::Failed("TURN allocate rejected".into());
            }
            return;
        }

        // TURN Allocate 438 stale nonce or hard error during auth.
        if msg.msg_type == ALLOCATE_ERROR
            && let TurnState::Authenticating { auth, pending } = &self.turn_state
            && pending.tx_id == msg.tx_id
        {
            if let (Some((438, _)), Some(nonce), Some(turn_addr)) =
                (msg.error_code, msg.nonce, self.turn_server)
            {
                let mut next_auth = auth.clone();
                next_auth.nonce = nonce;
                let tx_id = self.next_tx_id();
                let packet = stun_turn::encode_allocate_request(tx_id, Some(&next_auth));
                self.outbox.push_back((turn_addr, packet.clone()));
                self.turn_state = TurnState::Authenticating {
                    auth: next_auth,
                    pending: PendingTx {
                        tx_id,
                        packet,
                        to: turn_addr,
                        next_retry_at: now.plus(STUN_RETRY_US),
                        attempts: 1,
                    },
                };
            } else {
                self.turn_state = TurnState::Failed("TURN authentication failed".into());
            }
            return;
        }

        // TURN Allocate success.
        if msg.msg_type == ALLOCATE_SUCCESS
            && let TurnState::Authenticating { auth, pending } = &self.turn_state
            && pending.tx_id == msg.tx_id
        {
            if let Some(relayed_addr) = msg.relayed_addr {
                if self.srflx_addr.is_none() && !self.relay_only {
                    self.srflx_addr = msg.mapped_addr;
                }
                let lifetime_secs = msg.lifetime.unwrap_or(DEFAULT_TURN_LIFETIME_SECS);
                let refresh_us = (u64::from(lifetime_secs) * 500_000).max(MIN_REFRESH_US);
                self.turn_state = TurnState::Active {
                    relayed_addr,
                    auth: auth.clone(),
                    next_refresh_at: now.plus(refresh_us),
                    refresh_tx: None,
                };
                let peer_ids: Vec<u64> = self.peers.keys().copied().collect();
                for peer_id in peer_ids {
                    self.maybe_start_channel_bind(now, peer_id);
                }
            }
            return;
        }

        // TURN Refresh success / stale nonce.
        if (msg.msg_type == REFRESH_SUCCESS || msg.msg_type == REFRESH_ERROR)
            && let TurnState::Active {
                auth,
                next_refresh_at,
                refresh_tx,
                ..
            } = &mut self.turn_state
            && refresh_tx.as_ref().is_some_and(|tx| tx.tx_id == msg.tx_id)
        {
            if msg.msg_type == REFRESH_SUCCESS {
                let lifetime_secs = msg.lifetime.unwrap_or(DEFAULT_TURN_LIFETIME_SECS);
                let refresh_us = (u64::from(lifetime_secs) * 500_000).max(MIN_REFRESH_US);
                *next_refresh_at = now.plus(refresh_us);
                *refresh_tx = None;
            } else if let (Some((438, _)), Some(nonce)) = (msg.error_code, msg.nonce) {
                auth.nonce = nonce;
                *refresh_tx = None;
                self.send_turn_refresh(now);
            } else {
                *refresh_tx = None;
            }
            return;
        }

        // Per-peer CreatePermission / ChannelBind responses.
        self.handle_channel_stun_response(now, msg);
    }

    fn handle_channel_stun_response(&mut self, now: NetTime, msg: stun_turn::StunMessage) {
        enum StaleKind {
            Perm(u64, u16, SocketAddr),
            Bind(u64, u16, SocketAddr),
            BindRefresh(u64, u16, SocketAddr),
        }
        let mut matched_perm = None;
        let mut matched_bind = None;
        let mut matched_bind_refresh = None;
        let mut stale_retry: Option<(String, StaleKind)> = None;

        for (&peer_id, peer) in &self.peers {
            match &peer.channel_state {
                ChannelState::CreatingPermission {
                    channel,
                    target,
                    pending,
                } if pending.tx_id == msg.tx_id => {
                    if msg.msg_type == CREATE_PERMISSION_SUCCESS {
                        matched_perm = Some((peer_id, *channel, *target));
                    } else if msg.msg_type == CREATE_PERMISSION_ERROR
                        && matches!(msg.error_code, Some((438, _)))
                        && let Some(nonce) = msg.nonce.clone()
                    {
                        stale_retry = Some((nonce, StaleKind::Perm(peer_id, *channel, *target)));
                    }
                    break;
                }
                ChannelState::Binding {
                    channel,
                    target,
                    pending,
                } if pending.tx_id == msg.tx_id => {
                    if msg.msg_type == CHANNEL_BIND_SUCCESS {
                        matched_bind = Some((peer_id, *channel, *target));
                    } else if msg.msg_type == CHANNEL_BIND_ERROR
                        && matches!(msg.error_code, Some((438, _)))
                        && let Some(nonce) = msg.nonce.clone()
                    {
                        stale_retry = Some((nonce, StaleKind::Bind(peer_id, *channel, *target)));
                    }
                    break;
                }
                ChannelState::Bound {
                    channel,
                    target,
                    refresh_tx: Some(tx),
                    ..
                } if tx.tx_id == msg.tx_id => {
                    if msg.msg_type == CHANNEL_BIND_SUCCESS {
                        matched_bind_refresh = Some(peer_id);
                    } else if msg.msg_type == CHANNEL_BIND_ERROR
                        && matches!(msg.error_code, Some((438, _)))
                        && let Some(nonce) = msg.nonce.clone()
                    {
                        stale_retry =
                            Some((nonce, StaleKind::BindRefresh(peer_id, *channel, *target)));
                    }
                    break;
                }
                _ => {}
            }
        }

        if let Some((nonce, kind)) = stale_retry {
            let fresh_auth = if let TurnState::Active { auth, .. } = &mut self.turn_state {
                auth.nonce = nonce;
                Some(auth.clone())
            } else {
                None
            };
            if let (Some(turn_addr), Some(auth)) = (self.turn_server, fresh_auth) {
                let tx_id = self.next_tx_id();
                match kind {
                    StaleKind::Perm(peer_id, channel, target) => {
                        let packet =
                            stun_turn::encode_create_permission_request(tx_id, target, &auth);
                        self.outbox.push_back((turn_addr, packet.clone()));
                        if let Some(peer) = self.peers.get_mut(&peer_id) {
                            peer.channel_state = ChannelState::CreatingPermission {
                                channel,
                                target,
                                pending: PendingTx {
                                    tx_id,
                                    packet,
                                    to: turn_addr,
                                    next_retry_at: now.plus(STUN_RETRY_US),
                                    attempts: 1,
                                },
                            };
                        }
                    }
                    StaleKind::Bind(peer_id, channel, target) => {
                        let packet =
                            stun_turn::encode_channel_bind_request(tx_id, channel, target, &auth);
                        self.outbox.push_back((turn_addr, packet.clone()));
                        if let Some(peer) = self.peers.get_mut(&peer_id) {
                            peer.channel_state = ChannelState::Binding {
                                channel,
                                target,
                                pending: PendingTx {
                                    tx_id,
                                    packet,
                                    to: turn_addr,
                                    next_retry_at: now.plus(STUN_RETRY_US),
                                    attempts: 1,
                                },
                            };
                        }
                    }
                    StaleKind::BindRefresh(peer_id, channel, target) => {
                        let packet =
                            stun_turn::encode_channel_bind_request(tx_id, channel, target, &auth);
                        self.outbox.push_back((turn_addr, packet.clone()));
                        if let Some(peer) = self.peers.get_mut(&peer_id)
                            && let ChannelState::Bound { refresh_tx, .. } = &mut peer.channel_state
                        {
                            *refresh_tx = Some(PendingTx {
                                tx_id,
                                packet,
                                to: turn_addr,
                                next_retry_at: now.plus(STUN_RETRY_US),
                                attempts: 1,
                            });
                        }
                    }
                }
            }
            return;
        }

        if let Some((peer_id, channel, target)) = matched_perm
            && let (Some(turn_addr), TurnState::Active { auth, .. }) =
                (self.turn_server, &self.turn_state)
        {
            let auth = auth.clone();
            let tx_id = self.next_tx_id();
            let packet = stun_turn::encode_channel_bind_request(tx_id, channel, target, &auth);
            self.outbox.push_back((turn_addr, packet.clone()));
            if let Some(peer) = self.peers.get_mut(&peer_id) {
                peer.channel_state = ChannelState::Binding {
                    channel,
                    target,
                    pending: PendingTx {
                        tx_id,
                        packet,
                        to: turn_addr,
                        next_retry_at: now.plus(STUN_RETRY_US),
                        attempts: 1,
                    },
                };
            }
            return;
        }

        if let Some((peer_id, channel, target)) = matched_bind {
            self.channel_to_peer.insert(channel, peer_id);
            if let Some(peer) = self.peers.get_mut(&peer_id) {
                peer.channel_state = ChannelState::Bound {
                    channel,
                    target,
                    next_refresh_at: now.plus(CHANNEL_REFRESH_US),
                    refresh_tx: None,
                };
                if peer.direct_active.is_none() {
                    peer.route = RouteKind::Turn(channel);
                }
            }
            return;
        }

        if let Some(peer_id) = matched_bind_refresh
            && let Some(peer) = self.peers.get_mut(&peer_id)
            && let ChannelState::Bound {
                next_refresh_at,
                refresh_tx,
                ..
            } = &mut peer.channel_state
        {
            *next_refresh_at = now.plus(CHANNEL_REFRESH_US);
            *refresh_tx = None;
        }
    }

    fn find_peer_by_turn_target(&self, addr: SocketAddr) -> Option<u64> {
        self.peers
            .iter()
            .find(|(_, peer)| {
                peer.turn_target == Some(addr) || peer.direct_candidates.contains(&addr)
            })
            .map(|(&id, _)| id)
    }

    fn handle_direct_punch(&mut self, _now: NetTime, from: SocketAddr, bytes: &[u8]) {
        let mut matched = None;
        for (&id, peer) in &self.peers {
            if let Some((kind, wire_id)) = peer.crypto.verify_punch(bytes) {
                matched = Some((id, kind, wire_id));
                break;
            }
        }
        let Some((peer_id, kind, wire_id)) = matched else {
            return;
        };
        if let Some(peer) = self.peers.get_mut(&peer_id) {
            peer.direct_active = Some(from);
            peer.route = RouteKind::Direct(from);
            peer.next_punch_at = None;
            if kind == PUNCH_PING {
                let pong = peer.crypto.make_punch(PUNCH_PONG, wire_id);
                self.outbox.push_back((from, pong.to_vec()));
            }
        }
    }

    fn handle_direct_encrypted(&mut self, now: NetTime, from: SocketAddr, bytes: &[u8]) {
        // Fast path: match known direct address first.
        let fast_id = self
            .peers
            .iter()
            .find(|(_, p)| p.direct_active == Some(from))
            .map(|(&id, _)| id);
        if let Some(peer_id) = fast_id {
            self.handle_peer_payload(now, peer_id, from, bytes, false);
            return;
        }
        // Slow path (first direct packet or NAT rebind): try decrypting against registered peers.
        let ids: Vec<u64> = self.peers.keys().copied().collect();
        for peer_id in ids {
            if self.handle_peer_payload(now, peer_id, from, bytes, false) {
                return;
            }
        }
    }

    fn handle_peer_payload(
        &mut self,
        now: NetTime,
        peer_id: u64,
        from: SocketAddr,
        bytes: &[u8],
        via_turn: bool,
    ) -> bool {
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return false;
        };
        let Some(plaintext) = peer.crypto.open(bytes) else {
            return false;
        };
        if !via_turn && !self.relay_only {
            peer.direct_active = Some(from);
            peer.route = RouteKind::Direct(from);
            peer.next_punch_at = None;
        }
        self.inbox.push_back(Datagram {
            from: Peer::Relay(peer_id),
            at: now,
            bytes: plaintext,
        });
        true
    }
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

/// Parses 64 hex characters into a 32-byte key.
pub fn decode_hex32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}
