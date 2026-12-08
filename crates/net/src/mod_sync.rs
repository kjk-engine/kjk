//! Lobby/Idle-Only Sandboxed `.kjkmod` Co-op Sync (PR 4.7, `PROTOCOL_VERSION = 19`).
//!
//! Design invariants locked by Spike P4-4:
//! - **Lobby / Idle Only:** Active gameplay (`HostPhase::RunningGameplay`) returns
//!   [`Refusal::SyncUnavailable`] so 5 Mbit/s uplinks never suffer packet-serialization
//!   jitter during live combat.
//! - **Redistributable `KJKM` Archives Only:** [`SyncCatalog`] accepts only
//!   `LayerKind::KjkMod` archives whose manifest sets `redistributable = true`
//!   and whose entries pass the commercial-asset denylist (`chitin.key`,
//!   `dialog.tlk`, `*.bif`, `*.rim`, `*.erf`, `*.pk3`, etc.).
//! - **Chunk-Level `blake3::hazmat` Verification:** Every `32 KiB` chunk carries
//!   a 32-byte offset-bound BLAKE3 digest (`0.098%` overhead) verified on arrival,
//!   catching any corruption or tampering before writing to disk.
//! - **Pre-Seat Hardened Pool:** [`SyncConnectionPool`] caps concurrent sync peers
//!   at `MAX_SYNC_PEERS = 4`, at most `1` peer per IP, evicts idle peers after
//!   `15 s`, evicts slowloris peers below `16 KiB/s` over `10 s`, echoes a
//!   server-issued 64-bit token in [`SyncAck`], and runs a `2 -> 8` slow-start
//!   chunk window.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use blake3::hazmat::HasherExt;

use crate::NetTime;
use crate::wire::{
    Credentials, Reader, Refusal, WireError, put_text, put_u16, put_u32, put_u64, put_varint,
};

/// Locked transfer chunk size: 32 KiB (`32_768` B).
pub const SYNC_CHUNK_SIZE: usize = 32_768;

/// Maximum concurrent pre-seat sync peers on a host.
pub const MAX_SYNC_PEERS: usize = 4;

/// Maximum concurrent sync peers allowed from any single IP address.
pub const MAX_SYNC_PEERS_PER_IP: usize = 1;

/// Idle eviction timeout for a sync peer (`15 s` in microseconds).
pub const SYNC_IDLE_TIMEOUT_US: u64 = 15_000_000;

/// Rolling measurement window for the minimum throughput floor (`10 s`).
pub const SYNC_SPEED_WINDOW_US: u64 = 10_000_000;

/// Minimum throughput floor (`16 KiB/s`) enforced after `SYNC_SPEED_WINDOW_US`.
pub const SYNC_MIN_SPEED_BYTES_PER_SEC: u64 = 16_384;

/// Slow-start initial chunk window per peer (`2` chunks = 64 KiB in flight).
pub const SYNC_INITIAL_WINDOW_CHUNKS: usize = 2;

/// Maximum in-flight chunk window per peer (`8` chunks = 256 KiB in flight).
pub const SYNC_MAX_WINDOW_CHUNKS: usize = 8;

/// Maximum number of `.kjkmod` archives offered in one `SyncOffer`.
pub const MAX_SYNC_MODS: usize = 32;

/// Maximum size of a single synced `.kjkmod` archive (`64 MiB`).
pub const MAX_SYNC_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum chunk count per archive (`MAX_SYNC_ARCHIVE_BYTES / SYNC_CHUNK_SIZE`).
pub const MAX_SYNC_CHUNKS_PER_MOD: usize = (MAX_SYNC_ARCHIVE_BYTES as usize) / SYNC_CHUNK_SIZE;

/// Host session phase used by the lobby-only sync gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostPhase {
    /// Host is in the co-op lobby or idle staging screen (mod sync allowed).
    LobbyOrIdle,
    /// Host is actively stepping gameplay (mod sync refused with `Refusal::SyncUnavailable`).
    RunningGameplay,
}

/// Capabilities of a mod's optional `[view_wasm]` module surfaced in the
/// client's opt-in consent UI before downloading or mounting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ViewSyncCapabilities {
    pub has_view_wasm: bool,
    pub camera: bool,
    pub audio: bool,
    pub look_steer: bool,
}

impl ViewSyncCapabilities {
    pub fn to_bits(self) -> u8 {
        (u8::from(self.has_view_wasm))
            | (u8::from(self.camera) << 1)
            | (u8::from(self.audio) << 2)
            | (u8::from(self.look_steer) << 3)
    }

    pub fn from_bits(bits: u8) -> Self {
        Self {
            has_view_wasm: (bits & 1) != 0,
            camera: (bits & 2) != 0,
            audio: (bits & 4) != 0,
            look_steer: (bits & 8) != 0,
        }
    }
}

/// Computes the offset-bound 32-byte BLAKE3 chunk hash using `blake3::hazmat`
/// (`HasherExt::set_input_offset`) so every chunk is cryptographically bound to
/// its exact position in the archive (catching both bit flips and chunk swaps).
pub fn chunk_hash(chunk_index: u32, chunk_bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    let offset = u64::from(chunk_index).saturating_mul(SYNC_CHUNK_SIZE as u64);
    hasher.set_input_offset(offset);
    hasher.update(chunk_bytes);
    hasher.finalize_non_root()
}

/// Computes the complete table of per-`32 KiB` chunk hashes for `archive_bytes`.
pub fn compute_chunk_hashes(archive_bytes: &[u8]) -> Vec<[u8; 32]> {
    if archive_bytes.is_empty() {
        return Vec::new();
    }
    archive_bytes
        .chunks(SYNC_CHUNK_SIZE)
        .enumerate()
        .map(|(idx, slice)| chunk_hash(idx as u32, slice))
        .collect()
}

/// Constant-time verification of one received chunk against its promised
/// `blake3::hazmat` chunk hash from `SyncOffer`.
pub fn verify_chunk_hash(chunk_index: u32, chunk_bytes: &[u8], expected: &[u8; 32]) -> bool {
    let actual = blake3::Hash::from(chunk_hash(chunk_index, chunk_bytes));
    actual == blake3::Hash::from(*expected)
}

/// Returns `true` if `path` matches a commercial base-game file or container
/// that must NEVER be redistributed via co-op mod sync.
pub fn is_denied_sync_filename(path: &str) -> bool {
    let lower = path.trim().to_ascii_lowercase();
    let base = lower.rsplit(['/', '\\']).next().unwrap_or(lower.as_str());
    if matches!(
        base,
        "chitin.key"
            | "dialog.tlk"
            | "dialogf.tlk"
            | "swkotor.exe"
            | "swkotor2.exe"
            | "jasp.exe"
            | "jamp.exe"
            | "assets0.pk3"
            | "assets1.pk3"
            | "assets2.pk3"
            | "assets3.pk3"
    ) {
        return true;
    }
    matches!(
        base.rsplit_once('.').map(|(_, ext)| ext),
        Some("bif" | "rim" | "erf" | "pk3" | "key" | "exe" | "dll" | "so" | "dylib")
    )
}

/// Errors when registering a mod archive into [`SyncCatalog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncCatalogError {
    NotKjkModLayer { mod_id: String },
    NotRedistributable { mod_id: String },
    DeniedEntry { mod_id: String, path: String },
    ArchiveTooLarge { mod_id: String, bytes: u64 },
    TooManyMods { max: usize },
    DuplicateMod { mod_id: String },
}

impl fmt::Display for SyncCatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotKjkModLayer { mod_id } => write!(
                f,
                "mod {mod_id:?} is mounted from a loose folder, not a `.kjkmod` archive"
            ),
            Self::NotRedistributable { mod_id } => write!(
                f,
                "mod {mod_id:?} does not set `[mod].redistributable = true`"
            ),
            Self::DeniedEntry { mod_id, path } => write!(
                f,
                "mod {mod_id:?} contains commercial/denied entry {path:?}"
            ),
            Self::ArchiveTooLarge { mod_id, bytes } => write!(
                f,
                "mod {mod_id:?} archive is {bytes} bytes (limit {MAX_SYNC_ARCHIVE_BYTES} B)"
            ),
            Self::TooManyMods { max } => write!(f, "sync catalog exceeds limit of {max} mods"),
            Self::DuplicateMod { mod_id } => write!(f, "duplicate mod {mod_id:?} in sync catalog"),
        }
    }
}

impl std::error::Error for SyncCatalogError {}

/// Metadata and chunk hashes for one redistributable `.kjkmod` archive on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncModOffer {
    pub mod_id: String,
    pub version: String,
    pub mod_digest: [u8; 32],
    pub archive_len: u64,
    pub pubkey: Option<[u8; 32]>,
    pub view_capabilities: ViewSyncCapabilities,
    pub chunk_hashes: Vec<[u8; 32]>,
}

impl SyncModOffer {
    /// Short 12-hex-character display digest for consent UIs and logs.
    pub fn short_digest(&self) -> String {
        let hex = blake3::Hash::from(self.mod_digest).to_hex();
        hex.as_str()[..12].to_string()
    }

    pub fn encode(&self, out: &mut Vec<u8>) -> Result<(), WireError> {
        put_text(out, &self.mod_id);
        put_text(out, &self.version);
        out.extend_from_slice(&self.mod_digest);
        put_u64(out, self.archive_len);
        match self.pubkey {
            Some(pk) => {
                out.push(1);
                out.extend_from_slice(&pk);
            }
            None => out.push(0),
        }
        out.push(self.view_capabilities.to_bits());
        if self.chunk_hashes.len() > MAX_SYNC_CHUNKS_PER_MOD {
            return Err(WireError::Limit {
                what: "sync chunk_hashes",
                len: self.chunk_hashes.len(),
                max: MAX_SYNC_CHUNKS_PER_MOD,
            });
        }
        put_varint(out, self.chunk_hashes.len() as u64);
        for hash in &self.chunk_hashes {
            out.extend_from_slice(hash);
        }
        Ok(())
    }

    pub fn decode(input: &mut Reader<'_>) -> Result<Self, WireError> {
        let mod_id = input.text("sync mod_id")?;
        let version = input.text("sync version")?;
        let mod_digest = input.array("sync mod_digest")?;
        let archive_len = input.u64("sync archive_len")?;
        if archive_len > MAX_SYNC_ARCHIVE_BYTES {
            return Err(WireError::Limit {
                what: "sync archive_len",
                len: archive_len as usize,
                max: MAX_SYNC_ARCHIVE_BYTES as usize,
            });
        }
        let pubkey = match input.u8("sync pubkey flag")? {
            0 => None,
            1 => Some(input.array("sync pubkey")?),
            _ => {
                return Err(WireError::Invalid {
                    what: "sync pubkey flag",
                });
            }
        };
        let view_capabilities = ViewSyncCapabilities::from_bits(input.u8("sync view_caps")?);
        let chunk_count = input.count("sync chunk_hashes", MAX_SYNC_CHUNKS_PER_MOD)?;
        let mut chunk_hashes = Vec::with_capacity(chunk_count);
        for _ in 0..chunk_count {
            chunk_hashes.push(input.array("sync chunk_hash")?);
        }
        Ok(Self {
            mod_id,
            version,
            mod_digest,
            archive_len,
            pubkey,
            view_capabilities,
            chunk_hashes,
        })
    }
}

/// Host's catalog of redistributable `.kjkmod` archives eligible for lobby sync.
#[derive(Debug, Default, Clone)]
pub struct SyncCatalog {
    entries: Vec<SyncCatalogEntry>,
}

#[derive(Debug, Clone)]
struct SyncCatalogEntry {
    offer: SyncModOffer,
    archive_bytes: Vec<u8>,
}

/// Registration input describing one mounted mod candidate for [`SyncCatalog`].
pub struct SyncCatalogCandidate<'a> {
    pub mod_id: &'a str,
    pub version: &'a str,
    pub mod_digest: [u8; 32],
    pub layer_is_kjkm: bool,
    pub redistributable: bool,
    pub entry_paths: &'a [String],
    pub pubkey: Option<[u8; 32]>,
    pub view_capabilities: ViewSyncCapabilities,
    pub archive_bytes: Vec<u8>,
}

impl SyncCatalog {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Registers one archive after enforcing:
    /// 1. `layer_is_kjkm == true` (never sync loose directories)
    /// 2. `redistributable == true` (explicit manifest opt-in)
    /// 3. CleanManifest/commercial filename denylist across all archive entries
    /// 4. Size ceiling (`<= MAX_SYNC_ARCHIVE_BYTES`)
    pub fn register(&mut self, cand: SyncCatalogCandidate<'_>) -> Result<(), SyncCatalogError> {
        if self.entries.len() >= MAX_SYNC_MODS {
            return Err(SyncCatalogError::TooManyMods { max: MAX_SYNC_MODS });
        }
        let mod_id = cand.mod_id.to_ascii_lowercase();
        if self.entries.iter().any(|e| e.offer.mod_id == mod_id) {
            return Err(SyncCatalogError::DuplicateMod { mod_id });
        }
        if !cand.layer_is_kjkm {
            return Err(SyncCatalogError::NotKjkModLayer { mod_id });
        }
        if !cand.redistributable {
            return Err(SyncCatalogError::NotRedistributable { mod_id });
        }
        let archive_len = cand.archive_bytes.len() as u64;
        if archive_len > MAX_SYNC_ARCHIVE_BYTES {
            return Err(SyncCatalogError::ArchiveTooLarge {
                mod_id,
                bytes: archive_len,
            });
        }
        for path in cand.entry_paths {
            if is_denied_sync_filename(path) {
                return Err(SyncCatalogError::DeniedEntry {
                    mod_id,
                    path: path.clone(),
                });
            }
        }
        let chunk_hashes = compute_chunk_hashes(&cand.archive_bytes);
        self.entries.push(SyncCatalogEntry {
            offer: SyncModOffer {
                mod_id,
                version: cand.version.to_string(),
                mod_digest: cand.mod_digest,
                archive_len,
                pubkey: cand.pubkey,
                view_capabilities: cand.view_capabilities,
                chunk_hashes,
            },
            archive_bytes: cand.archive_bytes,
        });
        Ok(())
    }

    /// Returns `true` iff every required sim-affecting overlay mod on the host
    /// is present in this redistributable `KjkMod` catalog.
    pub fn covers_all_sim_overlays(&self, required_sim_mod_ids: &[String]) -> bool {
        required_sim_mod_ids.iter().all(|req| {
            let id = req.to_ascii_lowercase();
            self.entries.iter().any(|e| e.offer.mod_id == id)
        })
    }

    /// Builds a [`SyncOffer`] message bound to a server-issued 64-bit `token`.
    pub fn build_offer(&self, token: u64, rules_edition: u64) -> SyncOffer {
        SyncOffer {
            token,
            rules_edition,
            mods: self.entries.iter().map(|e| e.offer.clone()).collect(),
        }
    }

    /// Reads one `32 KiB` chunk slice for `(mod_index, chunk_index)`.
    pub fn read_chunk(&self, mod_index: u16, chunk_index: u32) -> Option<Vec<u8>> {
        let entry = self.entries.get(usize::from(mod_index))?;
        let start = (chunk_index as usize).checked_mul(SYNC_CHUNK_SIZE)?;
        if start >= entry.archive_bytes.len() {
            return None;
        }
        let end = (start + SYNC_CHUNK_SIZE).min(entry.archive_bytes.len());
        Some(entry.archive_bytes[start..end].to_vec())
    }
}

/// Wire message: host offers redistributable `.kjkmod` archives during lobby sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncOffer {
    pub token: u64,
    pub rules_edition: u64,
    pub mods: Vec<SyncModOffer>,
}

impl SyncOffer {
    pub fn encode(&self, out: &mut Vec<u8>) -> Result<(), WireError> {
        put_u64(out, self.token);
        put_u64(out, self.rules_edition);
        if self.mods.len() > MAX_SYNC_MODS {
            return Err(WireError::Limit {
                what: "sync offer mods",
                len: self.mods.len(),
                max: MAX_SYNC_MODS,
            });
        }
        put_varint(out, self.mods.len() as u64);
        for m in &self.mods {
            m.encode(out)?;
        }
        Ok(())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, WireError> {
        let mut input = Reader::new(bytes);
        let token = input.u64("sync token")?;
        let rules_edition = input.u64("sync rules_edition")?;
        let count = input.count("sync offer mods", MAX_SYNC_MODS)?;
        let mut mods = Vec::with_capacity(count);
        for _ in 0..count {
            mods.push(SyncModOffer::decode(&mut input)?);
        }
        input.finish()?;
        Ok(Self {
            token,
            rules_edition,
            mods,
        })
    }
}

/// Wire message: client requests missing chunk ranges after explicit user opt-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncRequest {
    pub token: u64,
    pub mod_index: u16,
    pub start_chunk: u32,
    pub chunk_count: u16,
}

impl SyncRequest {
    pub fn encode(&self, out: &mut Vec<u8>) {
        put_u64(out, self.token);
        put_u16(out, self.mod_index);
        put_u32(out, self.start_chunk);
        put_u16(out, self.chunk_count);
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, WireError> {
        let mut input = Reader::new(bytes);
        let token = input.u64("sync token")?;
        let mod_index = input.u16("sync mod_index")?;
        let start_chunk = input.u32("sync start_chunk")?;
        let chunk_count = input.u16("sync chunk_count")?;
        input.finish()?;
        Ok(Self {
            token,
            mod_index,
            start_chunk,
            chunk_count,
        })
    }
}

/// Wire message: one `<= 32 KiB` archive chunk sent by the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncChunk {
    pub token: u64,
    pub mod_index: u16,
    pub chunk_index: u32,
    pub data: Vec<u8>,
}

impl SyncChunk {
    pub fn encode(&self, out: &mut Vec<u8>) -> Result<(), WireError> {
        if self.data.len() > SYNC_CHUNK_SIZE {
            return Err(WireError::Limit {
                what: "sync chunk data",
                len: self.data.len(),
                max: SYNC_CHUNK_SIZE,
            });
        }
        put_u64(out, self.token);
        put_u16(out, self.mod_index);
        put_u32(out, self.chunk_index);
        put_varint(out, self.data.len() as u64);
        out.extend_from_slice(&self.data);
        Ok(())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, WireError> {
        let mut input = Reader::new(bytes);
        let token = input.u64("sync token")?;
        let mod_index = input.u16("sync mod_index")?;
        let chunk_index = input.u32("sync chunk_index")?;
        let len = input.count("sync chunk data", SYNC_CHUNK_SIZE)?;
        let data = input.take(len, "sync chunk payload")?.to_vec();
        input.finish()?;
        Ok(Self {
            token,
            mod_index,
            chunk_index,
            data,
        })
    }
}

/// Wire message: client acknowledges a verified chunk, echoing the host's
/// server-issued 64-bit `token`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncAck {
    pub token: u64,
    pub mod_index: u16,
    pub chunk_index: u32,
}

impl SyncAck {
    pub fn encode(&self, out: &mut Vec<u8>) {
        put_u64(out, self.token);
        put_u16(out, self.mod_index);
        put_u32(out, self.chunk_index);
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, WireError> {
        let mut input = Reader::new(bytes);
        let token = input.u64("sync token")?;
        let mod_index = input.u16("sync mod_index")?;
        let chunk_index = input.u32("sync chunk_index")?;
        input.finish()?;
        Ok(Self {
            token,
            mod_index,
            chunk_index,
        })
    }
}

/// Outcome of the host's lobby-only mod-sync handshake gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncGateDecision {
    /// Credentials already match completely — proceed directly to normal Accept.
    ReadyToJoin,
    /// Only mod overlays / `rules_edition` differ, host is in lobby/idle, and
    /// `SyncCatalog` covers every required sim mod — offer `.kjkmod` sync!
    OfferMods(SyncOffer),
}

/// Evaluates the exact PR 4.7 handshake gate order:
/// 1. `build` (pure `KJK_GIT_SHA`)
/// 2. Base commercial groups (non-`profile`/`wasm` groups must already match!)
/// 3. Duel `allow_client_mods` policy
/// 4. If `rules_edition` and mod groups match -> `ReadyToJoin`
/// 5. If peer is not `sync_capable` -> refuse (`RulesEdition` or `GameData`)
/// 6. If host is in active `HostPhase::RunningGameplay` -> `Refusal::SyncUnavailable`
/// 7. If `catalog` does not cover every required sim mod -> refuse
/// 8. Otherwise -> `SyncGateDecision::OfferMods`
pub fn evaluate_sync_gate(
    host_phase: HostPhase,
    catalog: &SyncCatalog,
    required_sim_mods: &[String],
    host_creds: &Credentials,
    peer_creds: &Credentials,
    allow_client_mods: bool,
    session_token: u64,
) -> Result<SyncGateDecision, Refusal> {
    if host_creds.build != peer_creds.build {
        return Err(Refusal::Build {
            host: host_creds.build.clone(),
            here: peer_creds.build.clone(),
        });
    }
    if !allow_client_mods && peer_creds.client_mods.count > 0 {
        return Err(Refusal::ClientMods {
            count: peer_creds.client_mods.count,
        });
    }

    // Check commercial base groups first (never synced over the wire!).
    let mut mod_overlay_mismatch = host_creds.rules_edition != peer_creds.rules_edition;
    let mut first_mod_game_mismatch: Option<(String, Vec<String>)> = None;

    for game in &host_creds.games {
        let Some(theirs) = peer_creds.games.iter().find(|g| g.game == game.game) else {
            return Err(Refusal::GameData {
                game: game.game.clone(),
                groups: game.groups.iter().map(|(n, _)| n.clone()).collect(),
            });
        };
        if theirs.digest == game.digest {
            continue;
        }
        if theirs.groups.is_empty() {
            return Err(Refusal::GameData {
                game: game.game.clone(),
                groups: Vec::new(),
            });
        }
        let mut differing: Vec<String> = game
            .groups
            .iter()
            .filter(|g| !theirs.groups.contains(g))
            .chain(theirs.groups.iter().filter(|g| !game.groups.contains(g)))
            .map(|(n, _)| n.clone())
            .collect();
        differing.sort();
        differing.dedup();
        let has_commercial_diff = differing
            .iter()
            .any(|g| !matches!(g.as_str(), "profile" | "wasm" | "additive_txi"));
        if has_commercial_diff {
            return Err(Refusal::GameData {
                game: game.game.clone(),
                groups: differing,
            });
        }
        mod_overlay_mismatch = true;
        if first_mod_game_mismatch.is_none() {
            first_mod_game_mismatch = Some((game.game.clone(), differing));
        }
    }

    if !mod_overlay_mismatch {
        return Ok(SyncGateDecision::ReadyToJoin);
    }

    if !peer_creds.sync_capable {
        if host_creds.rules_edition != peer_creds.rules_edition {
            return Err(Refusal::RulesEdition {
                host: host_creds.rules_edition,
                here: peer_creds.rules_edition,
            });
        }
        if let Some((game, groups)) = first_mod_game_mismatch {
            return Err(Refusal::GameData { game, groups });
        }
    }

    if host_phase == HostPhase::RunningGameplay {
        return Err(Refusal::SyncUnavailable);
    }

    if catalog.is_empty() || !catalog.covers_all_sim_overlays(required_sim_mods) {
        if let Some((game, groups)) = first_mod_game_mismatch {
            return Err(Refusal::GameData { game, groups });
        }
        return Err(Refusal::RulesEdition {
            host: host_creds.rules_edition,
            here: peer_creds.rules_edition,
        });
    }

    Ok(SyncGateDecision::OfferMods(
        catalog.build_offer(session_token, host_creds.rules_edition),
    ))
}

/// Reason a pre-seat sync peer was rejected or evicted by [`SyncConnectionPool`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncPoolReject {
    PoolFull,
    DuplicateIp,
    IdleTimeout,
    BelowSpeedFloor,
    InvalidToken,
}

/// Active pre-seat sync peer tracked by [`SyncConnectionPool`].
#[derive(Debug, Clone)]
pub struct SyncPeerState {
    pub ip: IpAddr,
    pub token: u64,
    pub started_at: NetTime,
    pub last_activity: NetTime,
    pub bytes_acked: u64,
    pub window_chunks: usize,
}

/// Hardened pre-seat sync peer pool enforcing `MAX_SYNC_PEERS = 4`,
/// `MAX_SYNC_PEERS_PER_IP = 1`, `15 s` idle timeout, `16 KiB/s` over `10 s`
/// speed floor, server-issued 64-bit token verification, and `2 -> 8` slow-start.
#[derive(Debug, Default)]
pub struct SyncConnectionPool {
    peers: BTreeMap<u64, SyncPeerState>,
    active_ips: BTreeSet<IpAddr>,
}

impl SyncConnectionPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.peers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }

    pub fn get(&self, token: u64) -> Option<&SyncPeerState> {
        self.peers.get(&token)
    }

    /// Admits a new pre-seat sync peer if pool and per-IP limits allow.
    pub fn admit(&mut self, ip: IpAddr, token: u64, now: NetTime) -> Result<(), SyncPoolReject> {
        if self.active_ips.contains(&ip) {
            return Err(SyncPoolReject::DuplicateIp);
        }
        if self.peers.len() >= MAX_SYNC_PEERS {
            return Err(SyncPoolReject::PoolFull);
        }
        self.active_ips.insert(ip);
        self.peers.insert(
            token,
            SyncPeerState {
                ip,
                token,
                started_at: now,
                last_activity: now,
                bytes_acked: 0,
                window_chunks: SYNC_INITIAL_WINDOW_CHUNKS,
            },
        );
        Ok(())
    }

    /// Validates a [`SyncAck`]'s echoed server token, updates throughput stats,
    /// and advances slow-start window (`2 -> 8`).
    pub fn record_ack(
        &mut self,
        ack: SyncAck,
        chunk_bytes: usize,
        now: NetTime,
    ) -> Result<usize, SyncPoolReject> {
        let Some(peer) = self.peers.get_mut(&ack.token) else {
            return Err(SyncPoolReject::InvalidToken);
        };
        peer.last_activity = now;
        peer.bytes_acked = peer.bytes_acked.saturating_add(chunk_bytes as u64);
        if peer.window_chunks < SYNC_MAX_WINDOW_CHUNKS {
            peer.window_chunks += 1;
        }
        Ok(peer.window_chunks)
    }

    /// Halves a peer's slow-start window on chunk timeout/loss (min 1).
    pub fn record_loss(&mut self, token: u64) -> Result<usize, SyncPoolReject> {
        let Some(peer) = self.peers.get_mut(&token) else {
            return Err(SyncPoolReject::InvalidToken);
        };
        peer.window_chunks = (peer.window_chunks / 2).max(1);
        Ok(peer.window_chunks)
    }

    /// Evicts peers that exceeded `SYNC_IDLE_TIMEOUT_US` (15 s) or fell below
    /// `SYNC_MIN_SPEED_BYTES_PER_SEC` (16 KiB/s) after `SYNC_SPEED_WINDOW_US` (10 s).
    pub fn evict_stale(&mut self, now: NetTime) -> Vec<(u64, SyncPoolReject)> {
        let mut evicted = Vec::new();
        for (&token, peer) in &self.peers {
            if now.since(peer.last_activity) >= SYNC_IDLE_TIMEOUT_US {
                evicted.push((token, SyncPoolReject::IdleTimeout));
                continue;
            }
            let elapsed_us = now.since(peer.started_at);
            if elapsed_us >= SYNC_SPEED_WINDOW_US {
                let min_expected_bytes =
                    (elapsed_us / 1_000_000).saturating_mul(SYNC_MIN_SPEED_BYTES_PER_SEC);
                if peer.bytes_acked < min_expected_bytes {
                    evicted.push((token, SyncPoolReject::BelowSpeedFloor));
                }
            }
        }
        for &(token, _) in &evicted {
            if let Some(removed) = self.peers.remove(&token) {
                self.active_ips.remove(&removed.ip);
            }
        }
        evicted
    }

    pub fn remove(&mut self, token: u64) {
        if let Some(removed) = self.peers.remove(&token) {
            self.active_ips.remove(&removed.ip);
        }
    }
}

/// Errors while receiving and staging `.kjkmod` chunks on the joining client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncTransferError {
    TokenMismatch,
    UnknownMod(u16),
    ChunkOutOfRange {
        mod_id: String,
        chunk_index: u32,
    },
    ChunkTampered {
        mod_id: String,
        chunk_index: u32,
    },
    Incomplete {
        mod_id: String,
        received: usize,
        expected: usize,
    },
    SizeMismatch {
        mod_id: String,
        got: usize,
        expected: u64,
    },
    Io(String),
}

impl fmt::Display for SyncTransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TokenMismatch => write!(f, "sync chunk token does not match active offer"),
            Self::UnknownMod(idx) => write!(f, "sync chunk names unknown mod index {idx}"),
            Self::ChunkOutOfRange {
                mod_id,
                chunk_index,
            } => write!(f, "mod {mod_id:?} chunk {chunk_index} out of range"),
            Self::ChunkTampered {
                mod_id,
                chunk_index,
            } => write!(
                f,
                "mod {mod_id:?} chunk {chunk_index} failed blake3::hazmat integrity check"
            ),
            Self::Incomplete {
                mod_id,
                received,
                expected,
            } => write!(
                f,
                "mod {mod_id:?} transfer incomplete ({received}/{expected} chunks)"
            ),
            Self::SizeMismatch {
                mod_id,
                got,
                expected,
            } => write!(
                f,
                "mod {mod_id:?} assembled size {got} != promised {expected}"
            ),
            Self::Io(why) => write!(f, "sync disk error: {why}"),
        }
    }
}

impl std::error::Error for SyncTransferError {}

/// Canonical filename for a synced `.kjkmod` inside `KJK_HOME/synced-mods/`.
pub fn synced_archive_path(synced_mods_dir: &Path, mod_digest: &[u8; 32]) -> PathBuf {
    let hex = blake3::Hash::from(*mod_digest).to_hex();
    synced_mods_dir.join(format!("{hex}.kjkmod"))
}

/// Client-side receiver for one `SyncOffer` that skips cached archives, verifies
/// every chunk immediately via `blake3::hazmat`, and atomically commits files
/// into `synced_mods_dir/<mod_digest>.kjkmod`.
pub struct SyncDownloadSession {
    offer: SyncOffer,
    synced_mods_dir: PathBuf,
    cached_mods: Vec<bool>,
    received_chunks: Vec<BTreeMap<u32, Vec<u8>>>,
}

impl SyncDownloadSession {
    pub fn new(offer: SyncOffer, synced_mods_dir: impl Into<PathBuf>) -> Self {
        let synced_mods_dir = synced_mods_dir.into();
        let cached_mods: Vec<bool> = offer
            .mods
            .iter()
            .map(|m| synced_archive_path(&synced_mods_dir, &m.mod_digest).is_file())
            .collect();
        let received_chunks = vec![BTreeMap::new(); offer.mods.len()];
        Self {
            offer,
            synced_mods_dir,
            cached_mods,
            received_chunks,
        }
    }

    pub fn is_cached(&self, mod_index: usize) -> bool {
        self.cached_mods.get(mod_index).copied().unwrap_or(false)
    }

    /// Returns the list of `(mod_index, chunk_index)` still needed for download.
    pub fn missing_chunks(&self) -> Vec<(u16, u32)> {
        let mut out = Vec::new();
        for (mi, m) in self.offer.mods.iter().enumerate() {
            if self.cached_mods[mi] {
                continue;
            }
            for ci in 0..m.chunk_hashes.len() {
                let ci_u32 = ci as u32;
                if !self.received_chunks[mi].contains_key(&ci_u32) {
                    out.push((mi as u16, ci_u32));
                }
            }
        }
        out
    }

    /// Verifies an incoming [`SyncChunk`] immediately via `blake3::hazmat` and
    /// produces the [`SyncAck`] echoing the host's token.
    pub fn receive_chunk(&mut self, chunk: SyncChunk) -> Result<SyncAck, SyncTransferError> {
        if chunk.token != self.offer.token {
            return Err(SyncTransferError::TokenMismatch);
        }
        let mi = usize::from(chunk.mod_index);
        let Some(offer_mod) = self.offer.mods.get(mi) else {
            return Err(SyncTransferError::UnknownMod(chunk.mod_index));
        };
        let Some(expected_hash) = offer_mod.chunk_hashes.get(chunk.chunk_index as usize) else {
            return Err(SyncTransferError::ChunkOutOfRange {
                mod_id: offer_mod.mod_id.clone(),
                chunk_index: chunk.chunk_index,
            });
        };
        if !verify_chunk_hash(chunk.chunk_index, &chunk.data, expected_hash) {
            return Err(SyncTransferError::ChunkTampered {
                mod_id: offer_mod.mod_id.clone(),
                chunk_index: chunk.chunk_index,
            });
        }
        self.received_chunks[mi].insert(chunk.chunk_index, chunk.data);
        Ok(SyncAck {
            token: self.offer.token,
            mod_index: chunk.mod_index,
            chunk_index: chunk.chunk_index,
        })
    }

    /// Assembles all newly downloaded archives and atomically writes them into
    /// `synced_mods_dir/<mod_digest>.kjkmod` (returning paths for every mod in
    /// the offer, both newly downloaded and previously cached).
    pub fn commit_atomic(&self) -> Result<Vec<PathBuf>, SyncTransferError> {
        std::fs::create_dir_all(&self.synced_mods_dir)
            .map_err(|e| SyncTransferError::Io(e.to_string()))?;
        let mut paths = Vec::with_capacity(self.offer.mods.len());
        for (mi, m) in self.offer.mods.iter().enumerate() {
            let final_path = synced_archive_path(&self.synced_mods_dir, &m.mod_digest);
            if self.cached_mods[mi] {
                paths.push(final_path);
                continue;
            }
            let expected_chunks = m.chunk_hashes.len();
            let got_chunks = self.received_chunks[mi].len();
            if got_chunks != expected_chunks {
                return Err(SyncTransferError::Incomplete {
                    mod_id: m.mod_id.clone(),
                    received: got_chunks,
                    expected: expected_chunks,
                });
            }
            let mut full = Vec::with_capacity(m.archive_len as usize);
            for ci in 0..expected_chunks {
                if let Some(slice) = self.received_chunks[mi].get(&(ci as u32)) {
                    full.extend_from_slice(slice);
                }
            }
            if full.len() as u64 != m.archive_len {
                return Err(SyncTransferError::SizeMismatch {
                    mod_id: m.mod_id.clone(),
                    got: full.len(),
                    expected: m.archive_len,
                });
            }
            let tmp_path = self.synced_mods_dir.join(format!(
                "{}.kjkmod.tmp.{:016x}",
                blake3::Hash::from(m.mod_digest).to_hex(),
                self.offer.token
            ));
            std::fs::write(&tmp_path, &full).map_err(|e| SyncTransferError::Io(e.to_string()))?;
            std::fs::rename(&tmp_path, &final_path).map_err(|e| {
                let _ = std::fs::remove_file(&tmp_path);
                SyncTransferError::Io(e.to_string())
            })?;
            paths.push(final_path);
        }
        Ok(paths)
    }
}
