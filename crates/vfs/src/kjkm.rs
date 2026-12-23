//! Canonical `KJKM` v1 direct-mount mod archive format (PR 4.4).
//!
//! Designed for zero-extraction VFS mounting (`ModSource::Archive`) and
//! deterministic, compressor- and signature-independent `mod_digest` identity:
//! - Header (48 bytes): `KJKM` magic, version (`1`), flags (`bit 0 = SIG1`),
//!   `entry_count`, `toc_len`, `mod_digest` (32 B).
//! - TOC (`toc_len` bytes): entries sorted strictly by lowercase ASCII path,
//!   rejecting all Windows hostile paths (`CON`/`PRN`/`AUX`/`NUL`/`COM1..9`/
//!   `LPT1..9`, UNC, `:`, `\`, `../`, uppercase, trailing `.` or space, NUL).
//! - Payload: strictly contiguous entry spans (`0..payload_len`), decompressed
//!   on demand with strict `uncompressed_len` limits (no brittle ratio cap) and
//!   BLAKE3 content verification on every read.
//! - Optional 104-byte `SIG1` trailer (`"SIG1" || pubkey(32) || sig(64) ||
//!   flags(4)`) verified with `ed25519-dalek` `verify_strict` in `record::trust`.
//! - Exact EOF check rejects any trailing or truncated bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const KJKM_MAGIC: &[u8; 4] = b"KJKM";
pub const KJKM_VERSION: u16 = 1;
pub const KJKM_HEADER_LEN: usize = 48;
pub const FLAG_SIGNED: u16 = 1 << 0;

pub const SIG1_MAGIC: &[u8; 4] = b"SIG1";
pub const SIG1_TRAILER_LEN: usize = 104;

pub const MAX_ARCHIVE_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 8_192;
pub const MAX_ENTRY_UNCOMPRESSED: usize = 32 * 1024 * 1024;
pub const MAX_TOTAL_UNCOMPRESSED: u64 = 256 * 1024 * 1024;
pub const MAX_PATH_BYTES: usize = 240;

const DIGEST_DOMAIN: &[u8] = b"kjk-mod-v1\0";
pub const SIG1_DOMAIN: &[u8] = b"kjk-sig-v1\0";

/// Payload compression method for one entry inside a `KJKM` v1 archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Compression {
    Store = 0,
    Deflate = 1,
    Lz4 = 2,
}

impl Compression {
    pub fn from_byte(b: u8) -> Result<Self, KjkmError> {
        match b {
            0 => Ok(Self::Store),
            1 => Ok(Self::Deflate),
            2 => Ok(Self::Lz4),
            other => Err(KjkmError::InvalidFormat(format!(
                "unknown compression code {other}"
            ))),
        }
    }
}

/// Optional 104-byte `SIG1` trailer attached to a `KJKM` v1 archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sig1Trailer {
    pub pubkey: [u8; 32],
    pub signature: [u8; 64],
    pub flags: u32,
}

/// One TOC entry inside a parsed [`KjkmArchive`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KjkmEntry {
    pub path: String,
    pub compression: Compression,
    pub uncompressed_len: u32,
    pub compressed_len: u32,
    /// Offset relative to the start of the payload section.
    pub payload_offset: u64,
    pub file_blake3: [u8; 32],
}

/// Errors produced when packing, opening, or reading a `KJKM` v1 archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KjkmError {
    Io(String),
    InvalidPath {
        path: String,
        reason: String,
    },
    InvalidFormat(String),
    LimitExceeded(String),
    DigestMismatch {
        expected: [u8; 32],
        actual: [u8; 32],
    },
    EntryCorrupt {
        path: String,
        reason: String,
    },
    NotFound(String),
}

impl fmt::Display for KjkmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KjkmError::Io(msg) => write!(f, "kjkmod I/O error: {msg}"),
            KjkmError::InvalidPath { path, reason } => {
                write!(f, "invalid kjkmod entry path {path:?}: {reason}")
            }
            KjkmError::InvalidFormat(msg) => write!(f, "invalid kjkmod format: {msg}"),
            KjkmError::LimitExceeded(msg) => write!(f, "kjkmod size/count limit exceeded: {msg}"),
            KjkmError::DigestMismatch { .. } => {
                f.write_str("kjkmod header mod_digest does not match manifest and TOC")
            }
            KjkmError::EntryCorrupt { path, reason } => {
                write!(f, "kjkmod entry {path:?} corrupt: {reason}")
            }
            KjkmError::NotFound(path) => write!(f, "kjkmod entry {path:?} not found"),
        }
    }
}

impl std::error::Error for KjkmError {}

impl From<io::Error> for KjkmError {
    fn from(err: io::Error) -> Self {
        KjkmError::Io(err.to_string())
    }
}

/// Validates a canonical `KJKM` v1 relative entry path against all Windows
/// and POSIX hostile path vectors.
pub fn validate_kjkm_path(path: &str) -> Result<(), KjkmError> {
    let bad = |reason: &str| KjkmError::InvalidPath {
        path: path.to_string(),
        reason: reason.to_string(),
    };
    if path.is_empty() {
        return Err(bad("path must be non-empty"));
    }
    if path.len() > MAX_PATH_BYTES {
        return Err(bad("path exceeds 240 bytes"));
    }
    if path.starts_with('/') || path.ends_with('/') {
        return Err(bad("path must be relative without leading or trailing `/`"));
    }
    if path.contains("//") {
        return Err(bad("empty segment / UNC double slash forbidden"));
    }
    if path.contains('\\') {
        return Err(bad("backslash forbidden"));
    }
    if path.contains(':') {
        return Err(bad("colon / drive letter / ADS forbidden"));
    }
    for b in path.bytes() {
        if b == 0 || b < 0x20 || b == 0x7F || !b.is_ascii() {
            return Err(bad("control, NUL, or non-ASCII byte forbidden"));
        }
        if b.is_ascii_uppercase() {
            return Err(bad("uppercase ASCII forbidden; paths must be lowercase"));
        }
    }
    for seg in path.split('/') {
        if seg.is_empty() {
            return Err(bad("empty path segment"));
        }
        if seg == "." || seg == ".." {
            return Err(bad("dot traversal segment forbidden"));
        }
        if seg.ends_with('.') || seg.ends_with(' ') {
            return Err(bad("trailing dot or space on path segment forbidden"));
        }
        let stem = seg.split('.').next().unwrap_or(seg).trim_end_matches(' ');
        if is_windows_reserved_device(stem) {
            return Err(bad("Windows reserved device name forbidden"));
        }
    }
    Ok(())
}

fn is_windows_reserved_device(stem: &str) -> bool {
    matches!(
        stem,
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "conin$"
            | "conout$"
            | "com0"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt0"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

/// Computes the canonical compressor- and signature-independent `mod_digest`:
/// `blake3("kjk-mod-v1\0" || version_u16_le || manifest_len_u32_le || manifest_bytes || sorted[(path_len_u16_le || path || uncompressed_len_u32_le || file_blake3)])`.
pub fn compute_mod_digest(manifest_bytes: &[u8], entries: &[(&str, u32, [u8; 32])]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(DIGEST_DOMAIN);
    hasher.update(&KJKM_VERSION.to_le_bytes());
    hasher.update(&(manifest_bytes.len() as u32).to_le_bytes());
    hasher.update(manifest_bytes);
    hasher.update(&(entries.len() as u32).to_le_bytes());
    for &(path, uncompressed_len, file_blake3) in entries {
        hasher.update(&(path.len() as u16).to_le_bytes());
        hasher.update(path.as_bytes());
        hasher.update(&uncompressed_len.to_le_bytes());
        hasher.update(&file_blake3);
    }
    *hasher.finalize().as_bytes()
}

/// Message bytes signed by Ed25519 in the `SIG1` trailer (`"kjk-sig-v1\0" || mod_digest`).
pub fn sig1_signing_message(mod_digest: &[u8; 32]) -> [u8; 43] {
    let mut out = [0u8; 43];
    out[..11].copy_from_slice(SIG1_DOMAIN);
    out[11..43].copy_from_slice(mod_digest);
    out
}

/// A parsed, validated `KJKM` v1 archive ready for direct zero-extraction VFS reads.
#[derive(Clone)]
pub struct KjkmArchive {
    source_path: Option<PathBuf>,
    bytes: Arc<[u8]>,
    payload_start: usize,
    mod_digest: [u8; 32],
    entries: Vec<KjkmEntry>,
    index: BTreeMap<String, usize>,
    signature: Option<Sig1Trailer>,
}

impl fmt::Debug for KjkmArchive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KjkmArchive")
            .field("source_path", &self.source_path)
            .field("byte_len", &self.bytes.len())
            .field("entries", &self.entries.len())
            .field("signed", &self.signature.is_some())
            .finish()
    }
}

impl PartialEq for KjkmArchive {
    fn eq(&self, other: &Self) -> bool {
        self.mod_digest == other.mod_digest && self.signature == other.signature
    }
}

impl Eq for KjkmArchive {}

/// How many times [`KjkmArchive::open`] has read each archive file in this
/// process, by the path it was given. It is a debug counter, which tests
/// read with [`opens_of`] to check how often a packed mod is read from disk.
static OPENS: std::sync::Mutex<BTreeMap<PathBuf, u64>> = std::sync::Mutex::new(BTreeMap::new());

fn count_open(path: &Path) {
    if let Ok(mut opens) = OPENS.lock() {
        *opens.entry(path.to_path_buf()).or_default() += 1;
    }
}

/// How many times this process has read the archive at `path` from disk
/// with [`KjkmArchive::open`]. A debug counter for tests.
pub fn opens_of(path: &Path) -> u64 {
    OPENS
        .lock()
        .map_or(0, |opens| opens.get(path).copied().unwrap_or(0))
}

impl KjkmArchive {
    /// Opens and validates a `.kjkmod` archive from disk without extracting any files.
    pub fn open(path: &Path) -> Result<Self, KjkmError> {
        let meta = fs::metadata(path)?;
        if !meta.is_file() {
            return Err(KjkmError::InvalidFormat(format!(
                "{} is not a regular file",
                path.display()
            )));
        }
        if meta.len() > MAX_ARCHIVE_BYTES as u64 {
            return Err(KjkmError::LimitExceeded(format!(
                "archive {} is {} bytes (limit {MAX_ARCHIVE_BYTES})",
                path.display(),
                meta.len()
            )));
        }
        count_open(path);
        let raw = fs::read(path)?;
        let mut archive = Self::from_bytes(Arc::from(raw))?;
        archive.source_path = Some(path.to_path_buf());
        Ok(archive)
    }

    /// Parses and validates a `KJKM` v1 container already in memory.
    pub fn from_bytes(bytes: Arc<[u8]>) -> Result<Self, KjkmError> {
        if bytes.len() > MAX_ARCHIVE_BYTES {
            return Err(KjkmError::LimitExceeded(format!(
                "archive is {} bytes (limit {MAX_ARCHIVE_BYTES})",
                bytes.len()
            )));
        }
        if bytes.len() < KJKM_HEADER_LEN {
            return Err(KjkmError::InvalidFormat(
                "truncated KJKM header (< 48 bytes)".to_string(),
            ));
        }
        if &bytes[0..4] != KJKM_MAGIC {
            return Err(KjkmError::InvalidFormat("bad KJKM magic".to_string()));
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != KJKM_VERSION {
            return Err(KjkmError::InvalidFormat(format!(
                "unsupported KJKM version {version} (expected {KJKM_VERSION})"
            )));
        }
        let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
        if flags & !FLAG_SIGNED != 0 {
            return Err(KjkmError::InvalidFormat(format!(
                "unknown KJKM header flags 0x{flags:04x}"
            )));
        }
        let has_sig = (flags & FLAG_SIGNED) != 0;
        let entry_count = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
        if entry_count == 0 || entry_count > MAX_ENTRIES {
            return Err(KjkmError::LimitExceeded(format!(
                "entry count {entry_count} outside 1..={MAX_ENTRIES}"
            )));
        }
        let toc_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
        let mut mod_digest = [0u8; 32];
        mod_digest.copy_from_slice(&bytes[16..48]);

        let toc_end = KJKM_HEADER_LEN
            .checked_add(toc_len)
            .ok_or_else(|| KjkmError::InvalidFormat("toc_len overflow".to_string()))?;
        let trailer_len = if has_sig { SIG1_TRAILER_LEN } else { 0 };
        if toc_end.saturating_add(trailer_len) > bytes.len() {
            return Err(KjkmError::InvalidFormat(
                "TOC or SIG1 trailer runs past EOF".to_string(),
            ));
        }

        let mut cursor = KJKM_HEADER_LEN;
        let mut entries = Vec::with_capacity(entry_count.min(256));
        let mut index = BTreeMap::new();
        let mut expected_offset = 0u64;
        let mut total_uncompressed = 0u64;
        let mut prev_path: Option<String> = None;

        for _ in 0..entry_count {
            if cursor + 2 > toc_end {
                return Err(KjkmError::InvalidFormat(
                    "truncated TOC path_len".to_string(),
                ));
            }
            let path_len = u16::from_le_bytes([bytes[cursor], bytes[cursor + 1]]) as usize;
            cursor += 2;
            let fixed_tail = 1 + 4 + 4 + 8 + 32;
            if cursor + path_len + fixed_tail > toc_end {
                return Err(KjkmError::InvalidFormat("truncated TOC entry".to_string()));
            }
            let path = std::str::from_utf8(&bytes[cursor..cursor + path_len])
                .map_err(|_| KjkmError::InvalidFormat("non-UTF8 TOC entry path".to_string()))?
                .to_string();
            cursor += path_len;
            validate_kjkm_path(&path)?;
            if prev_path.as_deref().is_some_and(|p| p >= path.as_str()) {
                return Err(KjkmError::InvalidFormat(format!(
                    "TOC paths not strictly sorted/unique at {path:?}"
                )));
            }
            prev_path = Some(path.clone());

            let compression = Compression::from_byte(bytes[cursor])?;
            cursor += 1;
            let uncompressed_len = u32::from_le_bytes([
                bytes[cursor],
                bytes[cursor + 1],
                bytes[cursor + 2],
                bytes[cursor + 3],
            ]);
            cursor += 4;
            let compressed_len = u32::from_le_bytes([
                bytes[cursor],
                bytes[cursor + 1],
                bytes[cursor + 2],
                bytes[cursor + 3],
            ]);
            cursor += 4;
            let payload_offset = u64::from_le_bytes([
                bytes[cursor],
                bytes[cursor + 1],
                bytes[cursor + 2],
                bytes[cursor + 3],
                bytes[cursor + 4],
                bytes[cursor + 5],
                bytes[cursor + 6],
                bytes[cursor + 7],
            ]);
            cursor += 8;
            let mut file_blake3 = [0u8; 32];
            file_blake3.copy_from_slice(&bytes[cursor..cursor + 32]);
            cursor += 32;

            if uncompressed_len as usize > MAX_ENTRY_UNCOMPRESSED {
                return Err(KjkmError::LimitExceeded(format!(
                    "entry {path:?} uncompressed_len {uncompressed_len} exceeds {MAX_ENTRY_UNCOMPRESSED}"
                )));
            }
            total_uncompressed = total_uncompressed.saturating_add(u64::from(uncompressed_len));
            if total_uncompressed > MAX_TOTAL_UNCOMPRESSED {
                return Err(KjkmError::LimitExceeded(format!(
                    "total uncompressed size {total_uncompressed} exceeds {MAX_TOTAL_UNCOMPRESSED}"
                )));
            }
            if compression == Compression::Store && compressed_len != uncompressed_len {
                return Err(KjkmError::InvalidFormat(format!(
                    "stored entry {path:?} has compressed_len != uncompressed_len"
                )));
            }
            if payload_offset != expected_offset {
                return Err(KjkmError::InvalidFormat(format!(
                    "non-contiguous payload offset for {path:?}: got {payload_offset}, expected {expected_offset}"
                )));
            }
            expected_offset = expected_offset
                .checked_add(u64::from(compressed_len))
                .ok_or_else(|| KjkmError::InvalidFormat("payload offset overflow".to_string()))?;

            let idx = entries.len();
            index.insert(path.clone(), idx);
            entries.push(KjkmEntry {
                path,
                compression,
                uncompressed_len,
                compressed_len,
                payload_offset,
                file_blake3,
            });
        }

        if cursor != toc_end {
            return Err(KjkmError::InvalidFormat(format!(
                "TOC trailing bytes: cursor {cursor} != toc_end {toc_end}"
            )));
        }

        let payload_len = usize::try_from(expected_offset)
            .map_err(|_| KjkmError::LimitExceeded("payload_len overflows usize".to_string()))?;
        let payload_end = toc_end
            .checked_add(payload_len)
            .ok_or_else(|| KjkmError::InvalidFormat("payload_end overflow".to_string()))?;
        let expected_eof = payload_end
            .checked_add(trailer_len)
            .ok_or_else(|| KjkmError::InvalidFormat("EOF overflow".to_string()))?;
        if expected_eof != bytes.len() {
            return Err(KjkmError::InvalidFormat(format!(
                "exact EOF check failed: expected {expected_eof} bytes, got {}",
                bytes.len()
            )));
        }

        let signature = if has_sig {
            let t = &bytes[payload_end..expected_eof];
            if &t[0..4] != SIG1_MAGIC {
                return Err(KjkmError::InvalidFormat(
                    "bad SIG1 trailer magic".to_string(),
                ));
            }
            let mut pubkey = [0u8; 32];
            pubkey.copy_from_slice(&t[4..36]);
            let mut sig = [0u8; 64];
            sig.copy_from_slice(&t[36..100]);
            let sig_flags = u32::from_le_bytes([t[100], t[101], t[102], t[103]]);
            if sig_flags != 0 {
                return Err(KjkmError::InvalidFormat(format!(
                    "unsupported SIG1 flags 0x{sig_flags:08x}"
                )));
            }
            Some(Sig1Trailer {
                pubkey,
                signature: sig,
                flags: sig_flags,
            })
        } else {
            None
        };

        let archive = Self {
            source_path: None,
            bytes,
            payload_start: toc_end,
            mod_digest,
            entries,
            index,
            signature,
        };

        // Every valid KJKM archive MUST contain `mod.toml` (bounded to 1 MiB),
        // and header `mod_digest` MUST match `compute_mod_digest(manifest_bytes, entries)`.
        let manifest_bytes = archive.read_entry_bounded("mod.toml", 1024 * 1024)?;
        let digest_rows: Vec<(&str, u32, [u8; 32])> = archive
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.uncompressed_len, e.file_blake3))
            .collect();
        let actual_digest = compute_mod_digest(&manifest_bytes, &digest_rows);
        if actual_digest != archive.mod_digest {
            return Err(KjkmError::DigestMismatch {
                expected: archive.mod_digest,
                actual: actual_digest,
            });
        }

        Ok(archive)
    }

    pub fn source_path(&self) -> Option<&Path> {
        self.source_path.as_deref()
    }

    pub fn raw_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn mod_digest(&self) -> [u8; 32] {
        self.mod_digest
    }

    pub fn entries(&self) -> &[KjkmEntry] {
        &self.entries
    }

    pub fn signature(&self) -> Option<Sig1Trailer> {
        self.signature
    }

    pub fn contains(&self, path: &str) -> bool {
        self.index.contains_key(&path.to_ascii_lowercase())
    }

    /// The entry at `path`, compared without case.
    pub fn entry(&self, path: &str) -> Option<&KjkmEntry> {
        let &idx = self.index.get(&path.to_ascii_lowercase())?;
        self.entries.get(idx)
    }

    /// Reads, decompresses (with strict `uncompressed_len` cap), and
    /// BLAKE3-verifies the requested entry on demand.
    pub fn read_entry(&self, path: &str) -> Result<Vec<u8>, KjkmError> {
        let key = path.to_ascii_lowercase();
        let &idx = self
            .index
            .get(&key)
            .ok_or_else(|| KjkmError::NotFound(path.to_string()))?;
        self.read_entry_by_index(idx)
    }

    /// Reads an entry enforcing an additional caller-provided `max_bytes` ceiling.
    pub fn read_entry_bounded(&self, path: &str, max_bytes: u64) -> Result<Vec<u8>, KjkmError> {
        let key = path.to_ascii_lowercase();
        let &idx = self
            .index
            .get(&key)
            .ok_or_else(|| KjkmError::NotFound(path.to_string()))?;
        let entry = &self.entries[idx];
        if u64::from(entry.uncompressed_len) > max_bytes {
            return Err(KjkmError::LimitExceeded(format!(
                "entry {:?} is {} bytes (limit {max_bytes})",
                entry.path, entry.uncompressed_len
            )));
        }
        self.read_entry_by_index(idx)
    }

    fn read_entry_by_index(&self, idx: usize) -> Result<Vec<u8>, KjkmError> {
        let entry = &self.entries[idx];
        let start = self.payload_start + entry.payload_offset as usize;
        let end = start + entry.compressed_len as usize;
        let raw = &self.bytes[start..end];
        let expected_len = entry.uncompressed_len as usize;

        let out = match entry.compression {
            Compression::Store => raw.to_vec(),
            Compression::Deflate => {
                miniz_oxide::inflate::decompress_to_vec_with_limit(raw, expected_len).map_err(
                    |err| KjkmError::EntryCorrupt {
                        path: entry.path.clone(),
                        reason: format!("deflate error: {err:?}"),
                    },
                )?
            }
            Compression::Lz4 => lz4_flex::block::decompress(raw, expected_len).map_err(|err| {
                KjkmError::EntryCorrupt {
                    path: entry.path.clone(),
                    reason: format!("lz4 error: {err}"),
                }
            })?,
        };
        if out.len() != expected_len {
            return Err(KjkmError::EntryCorrupt {
                path: entry.path.clone(),
                reason: format!(
                    "decompressed length {} != declared {}",
                    out.len(),
                    expected_len
                ),
            });
        }
        let hash = *blake3::hash(&out).as_bytes();
        if hash != entry.file_blake3 {
            return Err(KjkmError::EntryCorrupt {
                path: entry.path.clone(),
                reason: "BLAKE3 content digest mismatch".to_string(),
            });
        }
        Ok(out)
    }

    /// Lists all entry paths starting with `prefix` (case-insensitive) and
    /// ending with `.ext` (when `ext` is non-empty), in deterministic sorted order.
    pub fn list_prefix(&self, prefix: &str, ext: &str) -> Vec<&str> {
        let prefix_low = prefix.to_ascii_lowercase();
        let ext_low = ext.to_ascii_lowercase();
        self.entries
            .iter()
            .filter(|e| e.path.starts_with(&prefix_low))
            .filter(|e| {
                ext_low.is_empty()
                    || e.path
                        .rsplit_once('.')
                        .is_some_and(|(_, e_ext)| e_ext == ext_low)
            })
            .map(|e| e.path.as_str())
            .collect()
    }

    /// Packs an in-memory map of `(relative_path, raw_bytes)` into canonical
    /// unsigned `KJKM` v1 archive bytes.
    pub fn pack_entries(
        files: &[(String, Vec<u8>)],
        compression: Compression,
    ) -> Result<Vec<u8>, KjkmError> {
        if files.is_empty() || files.len() > MAX_ENTRIES {
            return Err(KjkmError::LimitExceeded(format!(
                "entry count {} outside 1..={MAX_ENTRIES}",
                files.len()
            )));
        }
        let mut sorted: Vec<(&str, &[u8])> = Vec::with_capacity(files.len());
        let mut total_uncompressed = 0u64;
        for (path, data) in files {
            validate_kjkm_path(path)?;
            if data.len() > MAX_ENTRY_UNCOMPRESSED {
                return Err(KjkmError::LimitExceeded(format!(
                    "entry {path:?} is {} bytes (limit {MAX_ENTRY_UNCOMPRESSED})",
                    data.len()
                )));
            }
            total_uncompressed = total_uncompressed.saturating_add(data.len() as u64);
            if total_uncompressed > MAX_TOTAL_UNCOMPRESSED {
                return Err(KjkmError::LimitExceeded(format!(
                    "total uncompressed size {total_uncompressed} exceeds {MAX_TOTAL_UNCOMPRESSED}"
                )));
            }
            sorted.push((path.as_str(), data.as_slice()));
        }
        sorted.sort_by(|a, b| a.0.cmp(b.0));
        for pair in sorted.windows(2) {
            if pair[0].0 == pair[1].0 {
                return Err(KjkmError::InvalidFormat(format!(
                    "duplicate entry path {:?}",
                    pair[0].0
                )));
            }
        }
        let manifest_bytes = sorted
            .iter()
            .find(|(p, _)| *p == "mod.toml")
            .map(|(_, b)| *b)
            .ok_or_else(|| KjkmError::NotFound("mod.toml".to_string()))?;

        let mut toc = Vec::new();
        let mut payload = Vec::new();
        let mut digest_rows = Vec::with_capacity(sorted.len());

        for (path, data) in &sorted {
            let file_blake3 = *blake3::hash(data).as_bytes();
            let uncompressed_len = data.len() as u32;
            digest_rows.push((*path, uncompressed_len, file_blake3));

            let (chosen_comp, encoded): (Compression, Vec<u8>) = match compression {
                Compression::Store => (Compression::Store, data.to_vec()),
                Compression::Deflate => {
                    let c = miniz_oxide::deflate::compress_to_vec(data, 6);
                    if c.len() < data.len() {
                        (Compression::Deflate, c)
                    } else {
                        (Compression::Store, data.to_vec())
                    }
                }
                Compression::Lz4 => {
                    let c = lz4_flex::block::compress(data);
                    if c.len() < data.len() {
                        (Compression::Lz4, c)
                    } else {
                        (Compression::Store, data.to_vec())
                    }
                }
            };
            let payload_offset = payload.len() as u64;
            let compressed_len = encoded.len() as u32;
            payload.extend_from_slice(&encoded);

            toc.extend_from_slice(&(path.len() as u16).to_le_bytes());
            toc.extend_from_slice(path.as_bytes());
            toc.push(chosen_comp as u8);
            toc.extend_from_slice(&uncompressed_len.to_le_bytes());
            toc.extend_from_slice(&compressed_len.to_le_bytes());
            toc.extend_from_slice(&payload_offset.to_le_bytes());
            toc.extend_from_slice(&file_blake3);
        }

        let mod_digest = compute_mod_digest(manifest_bytes, &digest_rows);
        let total_len = KJKM_HEADER_LEN + toc.len() + payload.len();
        if total_len > MAX_ARCHIVE_BYTES {
            return Err(KjkmError::LimitExceeded(format!(
                "packed archive is {total_len} bytes (limit {MAX_ARCHIVE_BYTES})"
            )));
        }

        let mut out = Vec::with_capacity(total_len);
        out.extend_from_slice(KJKM_MAGIC);
        out.extend_from_slice(&KJKM_VERSION.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // unsigned flags
        out.extend_from_slice(&(sorted.len() as u32).to_le_bytes());
        out.extend_from_slice(&(toc.len() as u32).to_le_bytes());
        out.extend_from_slice(&mod_digest);
        out.extend_from_slice(&toc);
        out.extend_from_slice(&payload);
        Ok(out)
    }

    /// Walks a mod directory on disk, validates every file path (rejecting
    /// symlinks escaping `dir` and build directories like `wasm/target`), and
    /// packs it into canonical unsigned `KJKM` v1 archive bytes.
    pub fn pack_dir(dir: &Path, compression: Compression) -> Result<Vec<u8>, KjkmError> {
        Self::pack_entries(&Self::dir_files(dir)?, compression)
    }

    /// The files of the mod folder `dir` that [`KjkmArchive::pack_dir`]
    /// packs, each with its path in the mod.
    pub fn dir_files(dir: &Path) -> Result<Vec<(String, Vec<u8>)>, KjkmError> {
        let read = |(name, path): (String, PathBuf)| {
            validate_kjkm_path(&name)?;
            let data = fs::read(path)?;
            Ok((name, data))
        };
        Self::dir_paths(dir)?.into_iter().map(read).collect()
    }

    /// The files of the mod folder `dir` that belong to the mod. Each has its
    /// path in the mod, in lowercase letters, and its place on the disk. A
    /// link to a place outside the mod, and links that form a loop, are errors.
    pub fn dir_paths(dir: &Path) -> Result<Vec<(String, PathBuf)>, KjkmError> {
        let root = dir.canonicalize()?;
        if !root.is_dir() {
            return Err(KjkmError::InvalidFormat(format!(
                "{} is not a directory",
                dir.display()
            )));
        }
        let mut files = Vec::new();
        collect_dir_files(
            &root,
            &root,
            &mut Vec::new(),
            &mut BTreeSet::new(),
            &mut files,
        )?;
        Ok(files)
    }

    /// Attaches (or replaces) the 104-byte `SIG1` trailer on valid `KJKM` v1
    /// archive bytes without changing `mod_digest`.
    pub fn attach_sig1(
        archive_bytes: &[u8],
        pubkey: [u8; 32],
        signature: [u8; 64],
    ) -> Result<Vec<u8>, KjkmError> {
        let parsed = Self::from_bytes(Arc::from(archive_bytes))?;
        let base_len = if parsed.signature.is_some() {
            archive_bytes.len() - SIG1_TRAILER_LEN
        } else {
            archive_bytes.len()
        };
        let mut out = Vec::with_capacity(base_len + SIG1_TRAILER_LEN);
        out.extend_from_slice(&archive_bytes[..base_len]);
        out[6..8].copy_from_slice(&FLAG_SIGNED.to_le_bytes());
        out.extend_from_slice(SIG1_MAGIC);
        out.extend_from_slice(&pubkey);
        out.extend_from_slice(&signature);
        out.extend_from_slice(&0u32.to_le_bytes());
        Ok(out)
    }
}

/// The deepest folder `pack_dir` enters below the mod's folder.
pub const MAX_PACK_DEPTH: usize = 64;

/// Collects the files of `dir`, a resolved folder below `root`. `through`
/// holds the resolved folders from `root` to `dir`'s parent, and `packed`
/// every folder the walk has packed. A link to a folder on `through`, such as
/// a link back to a parent folder, is a loop and ends the walk with an
/// error. A folder already packed through another link is skipped, so its
/// files are packed once. A folder deeper than [`MAX_PACK_DEPTH`] also ends
/// the walk with an error.
fn collect_dir_files(
    root: &Path,
    dir: &Path,
    through: &mut Vec<PathBuf>,
    packed: &mut BTreeSet<PathBuf>,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), KjkmError> {
    if through.len() > MAX_PACK_DEPTH {
        return Err(KjkmError::InvalidPath {
            path: dir.display().to_string(),
            reason: format!("the folder is more than {MAX_PACK_DEPTH} folders deep"),
        });
    }
    if !packed.insert(dir.to_path_buf()) {
        return Ok(());
    }
    through.push(dir.to_path_buf());
    let collected = collect_entries(root, dir, through, packed, out);
    through.pop();
    collected
}

/// Collects the files and folders directly inside `dir` for
/// [`collect_dir_files`].
fn collect_entries(
    root: &Path,
    dir: &Path,
    through: &mut Vec<PathBuf>,
    packed: &mut BTreeSet<PathBuf>,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), KjkmError> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for path in entries {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
        let is_dir = path.is_dir();
        let rel = match is_dir {
            true => format!("{rel}/"),
            false => rel.into_owned(),
        };
        // A Rust crate kept in a folder of the mod, such as `wasm/`, builds
        // into a `target/` folder beside its `Cargo.toml`. That is build
        // output and never part of the mod.
        let build_output = is_dir && name == "target" && dir.join("Cargo.toml").is_file();
        if crate::not_part_of_mod(&rel) || build_output {
            continue;
        }
        let resolved = path
            .canonicalize()
            .map_err(|error| KjkmError::InvalidPath {
                path: path.display().to_string(),
                reason: format!(
                    "kjk cannot open it, and a link that leads nowhere is one cause: {error}"
                ),
            })?;
        if !resolved.starts_with(root) {
            return Err(KjkmError::InvalidPath {
                path: path.display().to_string(),
                reason: "it is a link to a place outside the mod's folder".to_string(),
            });
        }
        if resolved.is_dir() {
            if through.contains(&resolved) {
                return Err(KjkmError::InvalidPath {
                    path: path.display().to_string(),
                    reason: "it is a link to a folder that it is in, so the links form a loop"
                        .to_string(),
                });
            }
            collect_dir_files(root, &resolved, through, packed, out)?;
        } else if resolved.is_file() {
            let rel = resolved
                .strip_prefix(root)
                .map_err(|_| KjkmError::InvalidPath {
                    path: resolved.display().to_string(),
                    reason: "failed stripping mod root prefix".to_string(),
                })?;
            let rel_str = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
                .collect::<Vec<_>>()
                .join("/");
            // A link may lead to a file that is not part of the mod, such
            // as `.kjk-studio/project.toml`. The file is packed under its
            // resolved path, so the filter is asked again for that path, and
            // `kjk mod verify` never meets such a file in a packed mod.
            if crate::not_part_of_mod(&rel_str) {
                continue;
            }
            out.push((rel_str, resolved));
        }
    }
    Ok(())
}
