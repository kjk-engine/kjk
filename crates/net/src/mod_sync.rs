//! Lobby/Idle-Only Sandboxed `.kjkmod` Co-op Sync (PR 4.7, `PROTOCOL_VERSION = 19`).
//!
//! Design invariants locked by Spike P4-4 and hardened by the Track B security audit:
//! - **Lobby / Idle Only:** Active gameplay (`HostPhase::RunningGameplay`) returns
//!   [`Refusal::SyncUnavailable`] and evicts in-flight sync peers so 5 Mbit/s uplinks
//!   never suffer packet-serialization jitter during live combat.
//! - **Redistributable `KJKM` Archives Only:** [`SyncCatalog`] parses each candidate via
//!   `KjkmArchive::from_bytes`, verifying `mod.toml`'s `redistributable = true`, real
//!   `mod_digest`, real `SIG1` signature metadata, and the hardened commercial-asset
//!   denylist across every archive entry (`chitin.key`, `*.tlk`, `*.bif`, `*.rim`,
//!   `*.erf`, `*.mod`, `*.pk3`, `*.sav`, executables/libraries).
//! - **Pre-Download & Post-Download Cryptographic Verification:** Each [`SyncModOffer`]
//!   carries both `pubkey` and its 64-byte `SIG1` signature so clients run strict Ed25519
//!   (`verify_strict`), revocation, and TOFU verification before downloading. Unsigned
//!   sync over unencrypted direct UDP is refused unless explicitly opted in
//!   (`allow_unsigned = true`); direct UDP provides no transport encryption, so unsigned
//!   mods are exposed to on-path substitution.
//! - **Chunk-Level `blake3::hazmat` Verification + Full Archive Validation:** Every
//!   non-empty `<= 32 KiB` chunk is length-checked and verified against its offset-bound
//!   BLAKE3 digest on arrival; before any atomic `create_new` + `sync_all` + `rename`
//!   commit, every archive is parsed via `KjkmArchive::from_bytes`, checked against the
//!   offered `mod_digest`, every entry's BLAKE3 hash is verified, `mod.toml` & view
//!   capabilities are cross-checked, the denylist is re-applied, and `verify_kjkm` is
//!   re-run (likewise on every cache hit).
//! - **Pre-Seat Hardened Pool:** [`SyncConnectionPool`] caps concurrent sync peers
//!   at `MAX_SYNC_PEERS = 4`, at most `1` peer per canonical IPv4 or IPv6 `/64` prefix,
//!   evicts idle peers after `15 s`, enforces a rolling `10 s` two-bucket `16 KiB/s`
//!   speed floor, requires server-tracked in-flight chunks + matching peer IP on every
//!   [`SyncAck`], rejects duplicate tokens, and runs a `2 -> 8` slow-start chunk window.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use blake3::hazmat::HasherExt;
use record::ModManifest;
use record::trust::{TofuStore, TrustRing, TrustVerdict, verify_kjkm, verify_offer_signature};
use vfs::kjkm::KjkmArchive;

use crate::NetTime;
use crate::wire::{
    Credentials, Reader, Refusal, WireError, put_text, put_u16, put_u32, put_u64, put_varint,
};

/// Locked transfer chunk size: 32 KiB (`32_768` B).
pub const SYNC_CHUNK_SIZE: usize = 32_768;

/// Maximum concurrent pre-seat sync peers on a host.
pub const MAX_SYNC_PEERS: usize = 4;

/// Maximum concurrent sync peers allowed from any single IPv4 or IPv6 `/64` prefix.
pub const MAX_SYNC_PEERS_PER_IP: usize = 1;

/// Idle eviction timeout for a sync peer (`15 s` in microseconds).
pub const SYNC_IDLE_TIMEOUT_US: u64 = 15_000_000;

/// Rolling measurement window for the minimum throughput floor (`10 s`).
pub const SYNC_SPEED_WINDOW_US: u64 = 10_000_000;

/// Minimum throughput floor (`16 KiB/s`) enforced over the rolling `10 s` window.
pub const SYNC_MIN_SPEED_BYTES_PER_SEC: u64 = 16_384;

/// Slow-start initial chunk window per peer (`2` chunks = 64 KiB in flight).
pub const SYNC_INITIAL_WINDOW_CHUNKS: usize = 2;

/// Maximum in-flight chunk window per peer (`8` chunks = 256 KiB in flight).
pub const SYNC_MAX_WINDOW_CHUNKS: usize = 8;

/// Maximum number of `.kjkmod` archives offered in one `SyncOffer`.
pub const MAX_SYNC_MODS: usize = 32;

/// Maximum size of a single synced `.kjkmod` archive (`64 MiB`).
pub const MAX_SYNC_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum aggregate archive bytes offered in a single sync session (`256 MiB`).
pub const MAX_SYNC_SESSION_BYTES: u64 = 256 * 1024 * 1024;

/// Maximum chunk count per archive (`MAX_SYNC_ARCHIVE_BYTES / SYNC_CHUNK_SIZE`).
pub const MAX_SYNC_CHUNKS_PER_MOD: usize = (MAX_SYNC_ARCHIVE_BYTES as usize) / SYNC_CHUNK_SIZE;

/// Monotonic counter for collision-free `create_new` temporary staging files.
static NEXT_SYNC_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Canonical per-host rate-limit key matching `handshake::hash_host`:
/// IPv4 (including IPv4-mapped IPv6 `::ffff:a.b.c.d`) or IPv6 `/64` prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SyncHostKey {
    V4(Ipv4Addr),
    V6Prefix([u8; 8]),
}

impl SyncHostKey {
    pub fn of(ip: IpAddr) -> Self {
        match ip {
            IpAddr::V4(v4) => Self::V4(v4),
            IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
                Some(v4) => Self::V4(v4),
                None => {
                    let octets = v6.octets();
                    let mut prefix = [0u8; 8];
                    prefix.copy_from_slice(&octets[..8]);
                    Self::V6Prefix(prefix)
                }
            },
        }
    }
}

/// Derives an unpredictable non-zero 64-bit sync token using keyed BLAKE3 over
/// the server's secret, canonical peer host key, monotonic nonce, and timestamp.
pub fn derive_sync_token(secret: &[u8; 32], ip: IpAddr, nonce: u64, now: NetTime) -> u64 {
    let mut hasher = blake3::Hasher::new_keyed(secret);
    hasher.update(b"kjk-mod-sync-token-v1");
    match SyncHostKey::of(ip) {
        SyncHostKey::V4(v4) => {
            hasher.update(&[4]);
            hasher.update(&v4.octets());
        }
        SyncHostKey::V6Prefix(prefix) => {
            hasher.update(&[6]);
            hasher.update(&prefix);
        }
    }
    hasher.update(&nonce.to_le_bytes());
    hasher.update(&now.0.to_le_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest.as_bytes()[..8]);
    u64::from_le_bytes(bytes).max(1)
}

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

/// Non-panicking computation of the offset-bound 32-byte BLAKE3 chunk hash using
/// `blake3::hazmat` (`HasherExt::set_input_offset`).
///
/// Returns `None` if `chunk_bytes` is empty or exceeds `SYNC_CHUNK_SIZE` (`32 KiB`),
/// preventing `blake3::hazmat` subtree assertions from panicking on hostile inputs.
pub fn try_chunk_hash(chunk_index: u32, chunk_bytes: &[u8]) -> Option<[u8; 32]> {
    if chunk_bytes.is_empty() || chunk_bytes.len() > SYNC_CHUNK_SIZE {
        return None;
    }
    let offset = u64::from(chunk_index).checked_mul(SYNC_CHUNK_SIZE as u64)?;
    let mut hasher = blake3::Hasher::new();
    hasher.set_input_offset(offset);
    hasher.update(chunk_bytes);
    Some(hasher.finalize_non_root())
}

/// Computes the offset-bound 32-byte BLAKE3 chunk hash using `blake3::hazmat`
/// (`HasherExt::set_input_offset`).
///
/// Panics if `chunk_bytes` is empty or exceeds `SYNC_CHUNK_SIZE`; untrusted callers
/// must use [`try_chunk_hash`] or [`verify_chunk_hash`].
pub fn chunk_hash(chunk_index: u32, chunk_bytes: &[u8]) -> [u8; 32] {
    try_chunk_hash(chunk_index, chunk_bytes).expect("chunk_hash requires 1..=SYNC_CHUNK_SIZE bytes")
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
/// `blake3::hazmat` chunk hash from `SyncOffer`. Never panics on empty or
/// oversized inputs.
pub fn verify_chunk_hash(chunk_index: u32, chunk_bytes: &[u8], expected: &[u8; 32]) -> bool {
    let Some(raw) = try_chunk_hash(chunk_index, chunk_bytes) else {
        return false;
    };
    blake3::Hash::from(raw) == blake3::Hash::from(*expected)
}

/// Returns `true` if `path` matches a commercial base-game file, executable/library,
/// or hostile path form (NUL, non-ASCII, `:`, trailing dot/space, trailing slash,
/// traversal) that must NEVER be redistributed or accepted via co-op mod sync.
pub fn is_denied_sync_filename(path: &str) -> bool {
    if path.is_empty()
        || !path.is_ascii()
        || path.contains('\0')
        || path.contains(':')
        || path.ends_with('/')
        || path.ends_with('\\')
    {
        return true;
    }
    for seg in path.split(['/', '\\']) {
        if seg.is_empty() || seg == "." || seg == ".." {
            return true;
        }
        if seg.ends_with('.') || seg.ends_with(' ') {
            return true;
        }
        let lower = seg.to_ascii_lowercase();
        let trimmed = lower.trim_end_matches(['.', ' ']);
        if matches!(
            trimmed,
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
        if matches!(
            trimmed.rsplit_once('.').map(|(_, ext)| ext),
            Some(
                "bif"
                    | "rim"
                    | "erf"
                    | "mod"
                    | "pk3"
                    | "key"
                    | "tlk"
                    | "sav"
                    | "exe"
                    | "dll"
                    | "so"
                    | "dylib"
            )
        ) {
            return true;
        }
    }
    false
}

/// Expected exact byte length of chunk `chunk_index` in an archive of `archive_len` bytes.
fn expected_chunk_len(archive_len: u64, chunk_index: u32) -> Option<usize> {
    if archive_len == 0 {
        return None;
    }
    let start = u64::from(chunk_index).checked_mul(SYNC_CHUNK_SIZE as u64)?;
    if start >= archive_len {
        return None;
    }
    let rem = archive_len - start;
    Some(rem.min(SYNC_CHUNK_SIZE as u64) as usize)
}

fn is_valid_version_str(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 64
        && version.bytes().all(|b| (0x20..=0x7E).contains(&b))
}

/// Errors when registering a mod archive into [`SyncCatalog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncCatalogError {
    NotKjkModLayer { mod_id: String },
    NotRedistributable { mod_id: String },
    DeniedEntry { mod_id: String, path: String },
    ArchiveTooLarge { mod_id: String, bytes: u64 },
    SessionTooLarge { total_bytes: u64, max: u64 },
    TooManyMods { max: usize },
    DuplicateMod { mod_id: String },
    InvalidArchive { mod_id: String, reason: String },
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
            Self::SessionTooLarge { total_bytes, max } => write!(
                f,
                "sync catalog total size {total_bytes} B exceeds session limit {max} B"
            ),
            Self::TooManyMods { max } => write!(f, "sync catalog exceeds limit of {max} mods"),
            Self::DuplicateMod { mod_id } => write!(f, "duplicate mod {mod_id:?} in sync catalog"),
            Self::InvalidArchive { mod_id, reason } => {
                write!(f, "mod {mod_id:?} archive invalid: {reason}")
            }
        }
    }
}

impl std::error::Error for SyncCatalogError {}

/// Metadata, optional `SIG1` signature, and chunk hashes for one redistributable
/// `.kjkmod` archive on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncModOffer {
    pub mod_id: String,
    pub version: String,
    pub mod_digest: [u8; 32],
    pub archive_len: u64,
    pub pubkey: Option<[u8; 32]>,
    pub signature: Option<[u8; 64]>,
    pub view_capabilities: ViewSyncCapabilities,
    pub chunk_hashes: Vec<[u8; 32]>,
}

impl SyncModOffer {
    /// Short 12-hex-character display digest for consent UIs and logs.
    pub fn short_digest(&self) -> String {
        let hex = blake3::Hash::from(self.mod_digest).to_hex();
        hex.as_str()[..12].to_string()
    }

    /// Pre-download Ed25519 + trust-ring + TOFU verification of this offer's
    /// `(pubkey, signature)` over `mod_digest`.
    pub fn verify_trust(&self, trust_ring: &TrustRing, tofu: &TofuStore) -> TrustVerdict {
        verify_offer_signature(
            &self.mod_id,
            &self.mod_digest,
            self.pubkey.as_ref(),
            self.signature.as_ref(),
            trust_ring,
            tofu,
        )
    }

    pub fn encode(&self, out: &mut Vec<u8>) -> Result<(), WireError> {
        put_text(out, &self.mod_id);
        put_text(out, &self.version);
        out.extend_from_slice(&self.mod_digest);
        put_u64(out, self.archive_len);
        match (self.pubkey, self.signature) {
            (Some(pk), Some(sig)) => {
                out.push(1);
                out.extend_from_slice(&pk);
                out.extend_from_slice(&sig);
            }
            (None, None) => out.push(0),
            _ => {
                return Err(WireError::Invalid {
                    what: "sync pubkey/signature pair",
                });
            }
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
        if record::validate_mod_id(&mod_id).is_err() {
            return Err(WireError::Invalid {
                what: "sync mod_id",
            });
        }
        let version = input.text("sync version")?;
        if !is_valid_version_str(&version) {
            return Err(WireError::Invalid {
                what: "sync version",
            });
        }
        let mod_digest = input.array("sync mod_digest")?;
        let archive_len = input.u64("sync archive_len")?;
        if archive_len == 0 {
            return Err(WireError::Invalid {
                what: "sync archive_len",
            });
        }
        if archive_len > MAX_SYNC_ARCHIVE_BYTES {
            return Err(WireError::Limit {
                what: "sync archive_len",
                len: archive_len as usize,
                max: MAX_SYNC_ARCHIVE_BYTES as usize,
            });
        }
        let (pubkey, signature) = match input.u8("sync pubkey flag")? {
            0 => (None, None),
            1 => {
                let pk = input.array("sync pubkey")?;
                let sig = input.array("sync signature")?;
                (Some(pk), Some(sig))
            }
            _ => {
                return Err(WireError::Invalid {
                    what: "sync pubkey flag",
                });
            }
        };
        let view_capabilities = ViewSyncCapabilities::from_bits(input.u8("sync view_caps")?);
        let chunk_count = input.count("sync chunk_hashes", MAX_SYNC_CHUNKS_PER_MOD)?;
        let expected_chunks = (archive_len as usize).div_ceil(SYNC_CHUNK_SIZE);
        if chunk_count != expected_chunks {
            return Err(WireError::Invalid {
                what: "sync chunk_count",
            });
        }
        if input.remaining() < chunk_count.saturating_mul(32) {
            return Err(WireError::Truncated {
                what: "sync chunk_hash",
            });
        }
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
            signature,
            view_capabilities,
            chunk_hashes,
        })
    }
}

/// Host's catalog of redistributable `.kjkmod` archives eligible for lobby sync.
#[derive(Debug, Default, Clone)]
pub struct SyncCatalog {
    entries: Vec<SyncCatalogEntry>,
    total_bytes: u64,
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
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }

    /// Registers one archive after enforcing:
    /// 1. `layer_is_kjkm == true` (never sync loose directories)
    /// 2. `redistributable == true` (verified from the archive's `mod.toml` as well as caller)
    /// 3. Real `KjkmArchive::from_bytes` parse, `mod_digest` match, and `mod.toml` id/version match
    /// 4. CleanManifest/commercial filename denylist across all real archive entries & caller list
    /// 5. Per-archive (`<= MAX_SYNC_ARCHIVE_BYTES`) and per-session (`<= MAX_SYNC_SESSION_BYTES`) ceilings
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
        if archive_len == 0 {
            return Err(SyncCatalogError::InvalidArchive {
                mod_id,
                reason: "empty archive bytes".to_string(),
            });
        }
        if archive_len > MAX_SYNC_ARCHIVE_BYTES {
            return Err(SyncCatalogError::ArchiveTooLarge {
                mod_id,
                bytes: archive_len,
            });
        }
        let next_total = self.total_bytes.saturating_add(archive_len);
        if next_total > MAX_SYNC_SESSION_BYTES {
            return Err(SyncCatalogError::SessionTooLarge {
                total_bytes: next_total,
                max: MAX_SYNC_SESSION_BYTES,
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
        let parsed =
            KjkmArchive::from_bytes(Arc::from(cand.archive_bytes.as_slice())).map_err(|err| {
                SyncCatalogError::InvalidArchive {
                    mod_id: mod_id.clone(),
                    reason: err.to_string(),
                }
            })?;
        if parsed.mod_digest() != cand.mod_digest {
            return Err(SyncCatalogError::InvalidArchive {
                mod_id,
                reason: "archive mod_digest does not match candidate digest".to_string(),
            });
        }
        for entry in parsed.entries() {
            if is_denied_sync_filename(&entry.path) {
                return Err(SyncCatalogError::DeniedEntry {
                    mod_id,
                    path: entry.path.clone(),
                });
            }
        }
        let manifest_bytes = parsed
            .read_entry_bounded("mod.toml", 1024 * 1024)
            .map_err(|err| SyncCatalogError::InvalidArchive {
                mod_id: mod_id.clone(),
                reason: format!("reading mod.toml: {err}"),
            })?;
        let manifest_src = std::str::from_utf8(&manifest_bytes).map_err(|err| {
            SyncCatalogError::InvalidArchive {
                mod_id: mod_id.clone(),
                reason: format!("mod.toml is not UTF-8: {err}"),
            }
        })?;
        let manifest = ModManifest::from_toml(manifest_src).map_err(|err| {
            SyncCatalogError::InvalidArchive {
                mod_id: mod_id.clone(),
                reason: format!("invalid mod.toml: {err}"),
            }
        })?;
        if !manifest.redistributable {
            return Err(SyncCatalogError::NotRedistributable { mod_id });
        }
        if !manifest.id.eq_ignore_ascii_case(&mod_id) {
            return Err(SyncCatalogError::InvalidArchive {
                mod_id,
                reason: format!("manifest id {:?} does not match candidate id", manifest.id),
            });
        }
        if manifest.version != cand.version {
            return Err(SyncCatalogError::InvalidArchive {
                mod_id,
                reason: format!(
                    "manifest version {:?} does not match candidate version {:?}",
                    manifest.version, cand.version
                ),
            });
        }
        let (pubkey, signature) = match parsed.signature() {
            Some(sig) => {
                if let Some(expected_pk) = cand.pubkey
                    && expected_pk != sig.pubkey
                {
                    return Err(SyncCatalogError::InvalidArchive {
                        mod_id,
                        reason: "candidate pubkey does not match archive SIG1 pubkey".to_string(),
                    });
                }
                (Some(sig.pubkey), Some(sig.signature))
            }
            None => {
                if cand.pubkey.is_some() {
                    return Err(SyncCatalogError::InvalidArchive {
                        mod_id,
                        reason: "candidate pubkey supplied for unsigned archive".to_string(),
                    });
                }
                (None, None)
            }
        };
        let chunk_hashes = compute_chunk_hashes(&cand.archive_bytes);
        self.total_bytes = next_total;
        self.entries.push(SyncCatalogEntry {
            offer: SyncModOffer {
                mod_id,
                version: cand.version.to_string(),
                mod_digest: cand.mod_digest,
                archive_len,
                pubkey,
                signature,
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

    /// Reads one `<= 32 KiB` chunk slice for `(mod_index, chunk_index)`.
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
        let mut total_bytes = 0u64;
        for _ in 0..count {
            let m = SyncModOffer::decode(&mut input)?;
            total_bytes = total_bytes.saturating_add(m.archive_len);
            if total_bytes > MAX_SYNC_SESSION_BYTES {
                return Err(WireError::Limit {
                    what: "sync session bytes",
                    len: total_bytes as usize,
                    max: MAX_SYNC_SESSION_BYTES as usize,
                });
            }
            mods.push(m);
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
        if chunk_count == 0 {
            return Err(WireError::Invalid {
                what: "sync chunk_count",
            });
        }
        if usize::from(chunk_count) > SYNC_MAX_WINDOW_CHUNKS {
            return Err(WireError::Limit {
                what: "sync chunk_count",
                len: usize::from(chunk_count),
                max: SYNC_MAX_WINDOW_CHUNKS,
            });
        }
        input.finish()?;
        Ok(Self {
            token,
            mod_index,
            start_chunk,
            chunk_count,
        })
    }
}

/// Wire message: one `1..=32 KiB` archive chunk sent by the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncChunk {
    pub token: u64,
    pub mod_index: u16,
    pub chunk_index: u32,
    pub data: Vec<u8>,
}

impl SyncChunk {
    pub fn encode(&self, out: &mut Vec<u8>) -> Result<(), WireError> {
        if self.data.is_empty() {
            return Err(WireError::Invalid {
                what: "empty sync chunk",
            });
        }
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
        if len == 0 {
            return Err(WireError::Invalid {
                what: "empty sync chunk",
            });
        }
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
/// 2. Duel `allow_client_mods` policy
/// 3. Base commercial groups (non-`profile`/`wasm`/`additive_txi` groups must already match!)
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
    if host_creds.combat_modes != peer_creds.combat_modes {
        return Err(Refusal::CombatModes {
            host: host_creds.combat_modes.clone(),
            here: peer_creds.combat_modes.clone(),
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
        // An unexplained digest mismatch with zero differing groups is a forged or
        // inconsistent commercial digest — never treat it as a mod-overlay diff.
        if differing.is_empty() {
            return Err(Refusal::GameData {
                game: game.game.clone(),
                groups: Vec::new(),
            });
        }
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
    DuplicateToken,
    IdleTimeout,
    BelowSpeedFloor,
    InvalidToken,
    IpMismatch,
    UnsolicitedAck,
    WindowFull,
    GameplayActive,
}

/// Active pre-seat sync peer tracked by [`SyncConnectionPool`].
#[derive(Debug, Clone)]
pub struct SyncPeerState {
    pub ip: IpAddr,
    pub host_key: SyncHostKey,
    pub token: u64,
    pub started_at: NetTime,
    pub last_activity: NetTime,
    pub bytes_acked: u64,
    pub window_chunks: usize,
    in_flight: BTreeMap<(u16, u32), usize>,
    recent_acks: VecDeque<(NetTime, u64)>,
}

impl SyncPeerState {
    fn prune_window(&mut self, now: NetTime) {
        while let Some(&(ts, _)) = self.recent_acks.front() {
            if now.since(ts) > SYNC_SPEED_WINDOW_US {
                self.recent_acks.pop_front();
            } else {
                break;
            }
        }
    }

    fn rolling_window_bytes(&self, now: NetTime) -> u64 {
        self.recent_acks
            .iter()
            .filter(|&&(ts, _)| now.since(ts) <= SYNC_SPEED_WINDOW_US)
            .map(|&(_, bytes)| bytes)
            .fold(0u64, u64::saturating_add)
    }

    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }
}

/// Hardened pre-seat sync peer pool enforcing `MAX_SYNC_PEERS = 4`,
/// `MAX_SYNC_PEERS_PER_IP = 1` (by canonical IPv4 or IPv6 `/64`), `15 s` idle
/// timeout, rolling `10 s` `16 KiB/s` speed floor, in-flight chunk tracking,
/// sender-IP + token verification, gameplay-start abort, and `2 -> 8` slow-start.
#[derive(Debug)]
pub struct SyncConnectionPool {
    phase: HostPhase,
    peers: BTreeMap<u64, SyncPeerState>,
    active_hosts: BTreeSet<SyncHostKey>,
}

impl Default for SyncConnectionPool {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncConnectionPool {
    pub fn new() -> Self {
        Self {
            phase: HostPhase::LobbyOrIdle,
            peers: BTreeMap::new(),
            active_hosts: BTreeSet::new(),
        }
    }

    pub fn phase(&self) -> HostPhase {
        self.phase
    }

    /// Updates the host's phase. Entering `HostPhase::RunningGameplay` immediately
    /// evicts and returns all active sync peer tokens so downloads abort when play begins.
    pub fn set_phase(&mut self, phase: HostPhase) -> Vec<u64> {
        self.phase = phase;
        if phase == HostPhase::RunningGameplay {
            let evicted: Vec<u64> = self.peers.keys().copied().collect();
            self.peers.clear();
            self.active_hosts.clear();
            evicted
        } else {
            Vec::new()
        }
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

    /// Admits a new pre-seat sync peer if lobby phase, pool, token, and per-host limits allow.
    pub fn admit(&mut self, ip: IpAddr, token: u64, now: NetTime) -> Result<(), SyncPoolReject> {
        if self.phase == HostPhase::RunningGameplay {
            return Err(SyncPoolReject::GameplayActive);
        }
        let host_key = SyncHostKey::of(ip);
        if self.active_hosts.contains(&host_key) {
            return Err(SyncPoolReject::DuplicateIp);
        }
        if self.peers.contains_key(&token) {
            return Err(SyncPoolReject::DuplicateToken);
        }
        if self.peers.len() >= MAX_SYNC_PEERS {
            return Err(SyncPoolReject::PoolFull);
        }
        self.active_hosts.insert(host_key);
        self.peers.insert(
            token,
            SyncPeerState {
                ip,
                host_key,
                token,
                started_at: now,
                last_activity: now,
                bytes_acked: 0,
                window_chunks: SYNC_INITIAL_WINDOW_CHUNKS,
                in_flight: BTreeMap::new(),
                recent_acks: VecDeque::new(),
            },
        );
        Ok(())
    }

    /// Records a chunk dispatched to `token`, enforcing the peer's active slow-start window.
    pub fn record_sent(
        &mut self,
        token: u64,
        mod_index: u16,
        chunk_index: u32,
        byte_len: usize,
    ) -> Result<(), SyncPoolReject> {
        if self.phase == HostPhase::RunningGameplay {
            return Err(SyncPoolReject::GameplayActive);
        }
        let Some(peer) = self.peers.get_mut(&token) else {
            return Err(SyncPoolReject::InvalidToken);
        };
        let key = (mod_index, chunk_index);
        if !peer.in_flight.contains_key(&key) && peer.in_flight.len() >= peer.window_chunks {
            return Err(SyncPoolReject::WindowFull);
        }
        peer.in_flight
            .insert(key, byte_len.clamp(1, SYNC_CHUNK_SIZE));
        Ok(())
    }

    /// Validates a [`SyncAck`]'s echoed server token, sender IP, and in-flight
    /// chunk membership, updates rolling throughput stats, and advances slow-start
    /// (`2 -> 8`). Forged, duplicate, or wrong-IP ACKs are rejected.
    pub fn record_ack(
        &mut self,
        ip: IpAddr,
        ack: SyncAck,
        now: NetTime,
    ) -> Result<usize, SyncPoolReject> {
        if self.phase == HostPhase::RunningGameplay {
            return Err(SyncPoolReject::GameplayActive);
        }
        let Some(peer) = self.peers.get_mut(&ack.token) else {
            return Err(SyncPoolReject::InvalidToken);
        };
        if SyncHostKey::of(ip) != peer.host_key {
            return Err(SyncPoolReject::IpMismatch);
        }
        let Some(chunk_bytes) = peer.in_flight.remove(&(ack.mod_index, ack.chunk_index)) else {
            return Err(SyncPoolReject::UnsolicitedAck);
        };
        peer.last_activity = now;
        peer.prune_window(now);
        let bytes = chunk_bytes as u64;
        peer.bytes_acked = peer.bytes_acked.saturating_add(bytes);
        peer.recent_acks.push_back((now, bytes));
        if peer.window_chunks < SYNC_MAX_WINDOW_CHUNKS {
            peer.window_chunks += 1;
        }
        Ok(peer.window_chunks)
    }

    /// Halves a peer's slow-start window on chunk timeout/loss (min 1) and clears
    /// stale in-flight entries so the peer can re-request them.
    pub fn record_loss(&mut self, token: u64) -> Result<usize, SyncPoolReject> {
        let Some(peer) = self.peers.get_mut(&token) else {
            return Err(SyncPoolReject::InvalidToken);
        };
        peer.in_flight.clear();
        peer.window_chunks = (peer.window_chunks / 2).max(1);
        Ok(peer.window_chunks)
    }

    /// Evicts peers that exceeded `SYNC_IDLE_TIMEOUT_US` (15 s) or fell below
    /// `SYNC_MIN_SPEED_BYTES_PER_SEC` (16 KiB/s) over the rolling `SYNC_SPEED_WINDOW_US`
    /// (10 s) window.
    pub fn evict_stale(&mut self, now: NetTime) -> Vec<(u64, SyncPoolReject)> {
        let mut evicted = Vec::new();
        let min_window_bytes =
            (SYNC_SPEED_WINDOW_US / 1_000_000).saturating_mul(SYNC_MIN_SPEED_BYTES_PER_SEC);
        for (&token, peer) in &self.peers {
            if now.since(peer.last_activity) >= SYNC_IDLE_TIMEOUT_US {
                evicted.push((token, SyncPoolReject::IdleTimeout));
                continue;
            }
            if now.since(peer.started_at) >= SYNC_SPEED_WINDOW_US
                && peer.rolling_window_bytes(now) < min_window_bytes
            {
                evicted.push((token, SyncPoolReject::BelowSpeedFloor));
            }
        }
        for &(token, _) in &evicted {
            if let Some(removed) = self.peers.remove(&token) {
                self.active_hosts.remove(&removed.host_key);
            }
        }
        evicted
    }

    pub fn remove(&mut self, token: u64) {
        if let Some(removed) = self.peers.remove(&token) {
            self.active_hosts.remove(&removed.host_key);
        }
    }
}

/// Client-side trust policy governing co-op mod sync downloads and cache hits.
#[derive(Debug, Clone, Copy)]
pub struct SyncPolicy<'a> {
    pub trust_ring: &'a TrustRing,
    pub tofu: &'a TofuStore,
    /// Direct UDP is unencrypted and unauthenticated; unsigned mods are refused
    /// unless the user explicitly enables this opt-in.
    pub allow_unsigned: bool,
}

/// Errors while receiving, validating, and staging `.kjkmod` chunks on the joining client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncTransferError {
    Aborted,
    TokenMismatch,
    UnknownMod(u16),
    AlreadyCached {
        mod_id: String,
    },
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
    SessionTooLarge {
        total_bytes: u64,
        max: u64,
    },
    ArchiveInvalid {
        mod_id: String,
        reason: String,
    },
    DigestMismatch {
        mod_id: String,
    },
    TrustRejected {
        mod_id: String,
        reason: String,
    },
    DeniedEntry {
        mod_id: String,
        path: String,
    },
    CapabilityEscalation {
        mod_id: String,
        capability: String,
    },
    Io(String),
}

impl fmt::Display for SyncTransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Aborted => write!(f, "sync download session was aborted"),
            Self::TokenMismatch => write!(f, "sync chunk token does not match active offer"),
            Self::UnknownMod(idx) => write!(f, "sync chunk names unknown mod index {idx}"),
            Self::AlreadyCached { mod_id } => {
                write!(f, "unexpected chunk for already-cached mod {mod_id:?}")
            }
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
            Self::SessionTooLarge { total_bytes, max } => write!(
                f,
                "sync offer total size {total_bytes} B exceeds session limit {max} B"
            ),
            Self::ArchiveInvalid { mod_id, reason } => {
                write!(f, "mod {mod_id:?} archive failed validation: {reason}")
            }
            Self::DigestMismatch { mod_id } => {
                write!(
                    f,
                    "mod {mod_id:?} assembled archive digest does not match offered mod_digest"
                )
            }
            Self::TrustRejected { mod_id, reason } => {
                write!(f, "mod {mod_id:?} rejected by trust policy: {reason}")
            }
            Self::DeniedEntry { mod_id, path } => {
                write!(f, "mod {mod_id:?} contains denied entry {path:?}")
            }
            Self::CapabilityEscalation { mod_id, capability } => write!(
                f,
                "mod {mod_id:?} requires undeclared capability {capability:?}"
            ),
            Self::Io(why) => write!(f, "sync disk error: {why}"),
        }
    }
}

impl std::error::Error for SyncTransferError {}

/// Canonical filename for a synced `.kjkmod` inside `KJK_STORE/synced-mods/`.
pub fn synced_archive_path(synced_mods_dir: &Path, mod_digest: &[u8; 32]) -> PathBuf {
    let hex = blake3::Hash::from(*mod_digest).to_hex();
    synced_mods_dir.join(format!("{hex}.kjkmod"))
}

/// Validates complete `.kjkmod` archive bytes against the offered metadata,
/// per-entry BLAKE3 hashes, commercial denylist, manifest identity/capabilities,
/// and strict Ed25519 trust policy.
fn verify_archive_against_offer(
    offer_mod: &SyncModOffer,
    bytes: &[u8],
    policy: &SyncPolicy<'_>,
) -> Result<(), SyncTransferError> {
    let archive = KjkmArchive::from_bytes(Arc::from(bytes)).map_err(|err| {
        SyncTransferError::ArchiveInvalid {
            mod_id: offer_mod.mod_id.clone(),
            reason: err.to_string(),
        }
    })?;
    if archive.mod_digest() != offer_mod.mod_digest {
        return Err(SyncTransferError::DigestMismatch {
            mod_id: offer_mod.mod_id.clone(),
        });
    }
    // Check denylist and verify EVERY entry's BLAKE3 hash before accepting into cache.
    for entry in archive.entries() {
        if is_denied_sync_filename(&entry.path) {
            return Err(SyncTransferError::DeniedEntry {
                mod_id: offer_mod.mod_id.clone(),
                path: entry.path.clone(),
            });
        }
        archive
            .read_entry(&entry.path)
            .map_err(|err| SyncTransferError::ArchiveInvalid {
                mod_id: offer_mod.mod_id.clone(),
                reason: format!("entry {:?} failed integrity check: {err}", entry.path),
            })?;
    }
    let manifest_bytes = archive
        .read_entry_bounded("mod.toml", 1024 * 1024)
        .map_err(|err| SyncTransferError::ArchiveInvalid {
            mod_id: offer_mod.mod_id.clone(),
            reason: format!("reading mod.toml: {err}"),
        })?;
    let manifest_src =
        std::str::from_utf8(&manifest_bytes).map_err(|err| SyncTransferError::ArchiveInvalid {
            mod_id: offer_mod.mod_id.clone(),
            reason: format!("mod.toml not UTF-8: {err}"),
        })?;
    let manifest =
        ModManifest::from_toml(manifest_src).map_err(|err| SyncTransferError::ArchiveInvalid {
            mod_id: offer_mod.mod_id.clone(),
            reason: format!("invalid mod.toml: {err}"),
        })?;
    if !manifest.id.eq_ignore_ascii_case(&offer_mod.mod_id) {
        return Err(SyncTransferError::ArchiveInvalid {
            mod_id: offer_mod.mod_id.clone(),
            reason: format!(
                "archive mod.toml id {:?} != offered {:?}",
                manifest.id, offer_mod.mod_id
            ),
        });
    }
    if manifest.version != offer_mod.version {
        return Err(SyncTransferError::ArchiveInvalid {
            mod_id: offer_mod.mod_id.clone(),
            reason: format!(
                "archive mod.toml version {:?} != offered {:?}",
                manifest.version, offer_mod.version
            ),
        });
    }
    if manifest.view_wasm.is_some() && !offer_mod.view_capabilities.has_view_wasm {
        return Err(SyncTransferError::CapabilityEscalation {
            mod_id: offer_mod.mod_id.clone(),
            capability: "view_wasm".to_string(),
        });
    }
    if manifest.capabilities.view_look_steer && !offer_mod.view_capabilities.look_steer {
        return Err(SyncTransferError::CapabilityEscalation {
            mod_id: offer_mod.mod_id.clone(),
            capability: "view_look_steer".to_string(),
        });
    }
    let archive_pk = archive.signature().map(|s| s.pubkey);
    if archive_pk != offer_mod.pubkey {
        return Err(SyncTransferError::TrustRejected {
            mod_id: offer_mod.mod_id.clone(),
            reason: "archive SIG1 signer does not match offered pubkey".to_string(),
        });
    }
    let verdict = verify_kjkm(&archive, &offer_mod.mod_id, policy.trust_ring, policy.tofu);
    if verdict.is_hard_error() {
        return Err(SyncTransferError::TrustRejected {
            mod_id: offer_mod.mod_id.clone(),
            reason: verdict.to_string(),
        });
    }
    if matches!(verdict, TrustVerdict::Unsigned) && !policy.allow_unsigned {
        return Err(SyncTransferError::TrustRejected {
            mod_id: offer_mod.mod_id.clone(),
            reason: "unsigned archive refused under default signed-only policy".to_string(),
        });
    }
    Ok(())
}

/// Removes orphaned `*.kjkmod.tmp.*` files and applies LRU eviction to
/// `synced_mods_dir` so total `.kjkmod` disk usage stays at or below `max_bytes`
/// (always keeping at least the newest file). Returns total bytes removed.
pub fn enforce_synced_mods_cap(synced_mods_dir: &Path, max_bytes: u64) -> std::io::Result<u64> {
    let entries = match std::fs::read_dir(synced_mods_dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut removed_bytes = 0u64;
    let mut archives = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.contains(".kjkmod.tmp.") {
            if std::fs::remove_file(&path).is_ok() {
                removed_bytes = removed_bytes.saturating_add(meta.len());
            }
            continue;
        }
        if name.ends_with(".kjkmod") {
            archives.push((path, meta));
        }
    }
    archives.sort_by_key(|(path, meta)| (meta.modified().ok(), path.clone()));
    let mut total: u64 = archives
        .iter()
        .map(|(_, m)| m.len())
        .fold(0u64, u64::saturating_add);
    for (path, meta) in archives.iter().take(archives.len().saturating_sub(1)) {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total = total.saturating_sub(meta.len());
            removed_bytes = removed_bytes.saturating_add(meta.len());
        }
    }
    Ok(removed_bytes)
}

/// Client-side receiver for one `SyncOffer` that pre-verifies offered signatures,
/// re-verifies cached archives on disk, validates every chunk via `blake3::hazmat`,
/// and verifies whole-archive integrity & trust before durably committing into
/// `synced_mods_dir/<mod_digest>.kjkmod`.
pub struct SyncDownloadSession {
    offer: SyncOffer,
    synced_mods_dir: PathBuf,
    cached_mods: Vec<bool>,
    received_chunks: Vec<BTreeMap<u32, Vec<u8>>>,
    aborted: bool,
}

impl SyncDownloadSession {
    /// Creates a verified download session enforcing `policy` pre-download and
    /// re-verifying any existing cached `.kjkmod` files on disk (quarantining and
    /// deleting any corrupted or revoked cache entry).
    pub fn new_with_policy(
        offer: SyncOffer,
        synced_mods_dir: impl Into<PathBuf>,
        policy: &SyncPolicy<'_>,
    ) -> Result<Self, SyncTransferError> {
        let synced_mods_dir = synced_mods_dir.into();
        let mut total_bytes = 0u64;
        for m in &offer.mods {
            if m.archive_len == 0
                || m.archive_len > MAX_SYNC_ARCHIVE_BYTES
                || m.chunk_hashes.len() != (m.archive_len as usize).div_ceil(SYNC_CHUNK_SIZE)
            {
                return Err(SyncTransferError::ArchiveInvalid {
                    mod_id: m.mod_id.clone(),
                    reason: "offered archive_len / chunk_hashes inconsistent".to_string(),
                });
            }
            total_bytes = total_bytes.saturating_add(m.archive_len);
            if total_bytes > MAX_SYNC_SESSION_BYTES {
                return Err(SyncTransferError::SessionTooLarge {
                    total_bytes,
                    max: MAX_SYNC_SESSION_BYTES,
                });
            }
            let verdict = m.verify_trust(policy.trust_ring, policy.tofu);
            if verdict.is_hard_error() {
                return Err(SyncTransferError::TrustRejected {
                    mod_id: m.mod_id.clone(),
                    reason: verdict.to_string(),
                });
            }
            if matches!(verdict, TrustVerdict::Unsigned) && !policy.allow_unsigned {
                return Err(SyncTransferError::TrustRejected {
                    mod_id: m.mod_id.clone(),
                    reason: "unsigned offer refused under default signed-only policy".to_string(),
                });
            }
        }
        let mut cached_mods = Vec::with_capacity(offer.mods.len());
        for m in &offer.mods {
            let path = synced_archive_path(&synced_mods_dir, &m.mod_digest);
            if path.is_file() {
                let valid = std::fs::read(&path)
                    .ok()
                    .is_some_and(|raw| verify_archive_against_offer(m, &raw, policy).is_ok());
                if valid {
                    cached_mods.push(true);
                } else {
                    let _ = std::fs::remove_file(&path);
                    cached_mods.push(false);
                }
            } else {
                cached_mods.push(false);
            }
        }
        let received_chunks = vec![BTreeMap::new(); offer.mods.len()];
        Ok(Self {
            offer,
            synced_mods_dir,
            cached_mods,
            received_chunks,
            aborted: false,
        })
    }

    /// Convenience constructor using the bundled trust ring, empty TOFU store,
    /// and strict signed-only policy (`allow_unsigned = false`).
    pub fn new(
        offer: SyncOffer,
        synced_mods_dir: impl Into<PathBuf>,
    ) -> Result<Self, SyncTransferError> {
        let trust_ring = TrustRing::bundled();
        let tofu = TofuStore::default();
        let policy = SyncPolicy {
            trust_ring: &trust_ring,
            tofu: &tofu,
            allow_unsigned: false,
        };
        Self::new_with_policy(offer, synced_mods_dir, &policy)
    }

    /// Aborts this download session (for example when the host starts gameplay),
    /// releasing buffered chunks and rejecting all subsequent chunk/commit calls.
    pub fn abort(&mut self) {
        self.aborted = true;
        for chunks in &mut self.received_chunks {
            chunks.clear();
        }
    }

    pub fn is_aborted(&self) -> bool {
        self.aborted
    }

    pub fn is_cached(&self, mod_index: usize) -> bool {
        self.cached_mods.get(mod_index).copied().unwrap_or(false)
    }

    /// Returns the list of `(mod_index, chunk_index)` still needed for download.
    pub fn missing_chunks(&self) -> Vec<(u16, u32)> {
        if self.aborted {
            return Vec::new();
        }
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

    /// Verifies an incoming [`SyncChunk`]'s exact byte length and offset-bound
    /// `blake3::hazmat` digest immediately and produces the [`SyncAck`] echoing
    /// the host's token.
    pub fn receive_chunk(&mut self, chunk: SyncChunk) -> Result<SyncAck, SyncTransferError> {
        if self.aborted {
            return Err(SyncTransferError::Aborted);
        }
        if chunk.token != self.offer.token {
            return Err(SyncTransferError::TokenMismatch);
        }
        let mi = usize::from(chunk.mod_index);
        let Some(offer_mod) = self.offer.mods.get(mi) else {
            return Err(SyncTransferError::UnknownMod(chunk.mod_index));
        };
        if self.cached_mods[mi] {
            return Err(SyncTransferError::AlreadyCached {
                mod_id: offer_mod.mod_id.clone(),
            });
        }
        let Some(expected_hash) = offer_mod.chunk_hashes.get(chunk.chunk_index as usize) else {
            return Err(SyncTransferError::ChunkOutOfRange {
                mod_id: offer_mod.mod_id.clone(),
                chunk_index: chunk.chunk_index,
            });
        };
        let Some(expected_len) = expected_chunk_len(offer_mod.archive_len, chunk.chunk_index)
        else {
            return Err(SyncTransferError::ChunkOutOfRange {
                mod_id: offer_mod.mod_id.clone(),
                chunk_index: chunk.chunk_index,
            });
        };
        if chunk.data.len() != expected_len
            || !verify_chunk_hash(chunk.chunk_index, &chunk.data, expected_hash)
        {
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

    /// Assembles, cryptographically verifies (whole-archive `mod_digest`, every
    /// entry's BLAKE3 hash, denylist, `mod.toml` identity & capabilities, and
    /// `verify_kjkm`), and durably commits all newly downloaded archives into
    /// `synced_mods_dir/<mod_digest>.kjkmod`.
    ///
    /// All mods in the offer are validated before any file is written or renamed.
    pub fn commit_atomic_with_policy(
        &self,
        policy: &SyncPolicy<'_>,
    ) -> Result<Vec<PathBuf>, SyncTransferError> {
        if self.aborted {
            return Err(SyncTransferError::Aborted);
        }
        // Phase 1: Assemble & fully verify every mod BEFORE touching disk.
        let mut staged: Vec<(usize, PathBuf, Option<Vec<u8>>)> =
            Vec::with_capacity(self.offer.mods.len());
        for (mi, m) in self.offer.mods.iter().enumerate() {
            let final_path = synced_archive_path(&self.synced_mods_dir, &m.mod_digest);
            if self.cached_mods[mi] {
                let raw =
                    std::fs::read(&final_path).map_err(|e| SyncTransferError::Io(e.to_string()))?;
                verify_archive_against_offer(m, &raw, policy)?;
                staged.push((mi, final_path, None));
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
            verify_archive_against_offer(m, &full, policy)?;
            staged.push((mi, final_path, Some(full)));
        }

        // Phase 2: Durably write unique `create_new` temp files (`sync_all`) and rename.
        std::fs::create_dir_all(&self.synced_mods_dir)
            .map_err(|e| SyncTransferError::Io(e.to_string()))?;
        let mut paths = Vec::with_capacity(staged.len());
        let pid = std::process::id();
        for (mi, final_path, maybe_full) in staged {
            if let Some(full) = maybe_full {
                let seq = NEXT_SYNC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
                let tmp_path = self.synced_mods_dir.join(format!(
                    "{}.kjkmod.tmp.{pid:x}.{seq:x}",
                    blake3::Hash::from(self.offer.mods[mi].mod_digest).to_hex(),
                ));
                let write_res = (|| -> std::io::Result<()> {
                    let mut file = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&tmp_path)?;
                    file.write_all(&full)?;
                    file.sync_all()?;
                    Ok(())
                })();
                if let Err(err) = write_res {
                    let _ = std::fs::remove_file(&tmp_path);
                    return Err(SyncTransferError::Io(err.to_string()));
                }
                std::fs::rename(&tmp_path, &final_path).map_err(|e| {
                    let _ = std::fs::remove_file(&tmp_path);
                    SyncTransferError::Io(e.to_string())
                })?;
            }
            paths.push(final_path);
        }
        Ok(paths)
    }

    /// Convenience commit using the bundled trust ring, empty TOFU store, and
    /// strict signed-only policy (`allow_unsigned = false`).
    pub fn commit_atomic(&self) -> Result<Vec<PathBuf>, SyncTransferError> {
        let trust_ring = TrustRing::bundled();
        let tofu = TofuStore::default();
        let policy = SyncPolicy {
            trust_ring: &trust_ring,
            tofu: &tofu,
            allow_unsigned: false,
        };
        self.commit_atomic_with_policy(&policy)
    }
}
