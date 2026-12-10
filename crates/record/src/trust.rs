//! Strict Ed25519 mod signing, verification, revocation ring, and TOFU pinning (PR 4.4).
//!
//! - Uses `ed25519-dalek` `VerifyingKey::verify_strict` to reject malleable and
//!   small-order Ed25519 signatures.
//! - Built-in trust ring (`data/trust_ring.toml`) supports both trusted keys
//!   and key revocation tombstones (`[[revoked]]`) that override TOFU pins.
//! - Local TOFU store (`KJK_HOME/trusted_keys.toml`) pins `(mod_id, pubkey)`
//!   and flags [`TrustVerdict::KeyMismatch`] if a previously pinned mod ID is
//!   signed by a different public key.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::Path;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use toml_edit::{DocumentMut, Item};
use vfs::kjkm::{KjkmArchive, sig1_signing_message};

/// Encodes bytes as lowercase hex.
pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Decodes a fixed-length lowercase/uppercase hex string into `[u8; N]`.
pub fn hex_decode<const N: usize>(hex: &str) -> Result<[u8; N], String> {
    let s = hex.trim();
    if s.len() != N * 2 {
        return Err(format!(
            "expected {} hex characters, got {}",
            N * 2,
            s.len()
        ));
    }
    let mut out = [0u8; N];
    for (i, slot) in out.iter_mut().enumerate() {
        let byte_str = &s[i * 2..i * 2 + 2];
        *slot = u8::from_str_radix(byte_str, 16)
            .map_err(|_| format!("invalid hex byte {byte_str:?}"))?;
    }
    Ok(out)
}

/// Generates a fresh Ed25519 signing key using OS cryptographic randomness (`getrandom`).
pub fn generate_signing_key() -> Result<SigningKey, String> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|err| format!("OS RNG failed: {err}"))?;
    Ok(SigningKey::from_bytes(&seed))
}

/// Writes an Ed25519 keypair file (TOML with hex `secret_key` and `public_key`).
pub fn write_key_file(path: &Path, key: &SigningKey) -> Result<(), String> {
    let secret_hex = hex_encode(&key.to_bytes());
    let pub_hex = hex_encode(key.verifying_key().as_bytes());
    let content = format!(
        "# KJK Ed25519 mod signing keypair (KEEP secret_key PRIVATE)\n\
         public_key = \"{pub_hex}\"\n\
         secret_key = \"{secret_hex}\"\n"
    );
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|err| format!("creating {}: {err}", parent.display()))?;
    }
    fs::write(path, content).map_err(|err| format!("writing {}: {err}", path.display()))
}

/// Reads an Ed25519 `SigningKey` from a key file written by [`write_key_file`]
/// (or a raw 64-character hex string file).
pub fn read_key_file(path: &Path) -> Result<SigningKey, String> {
    let src =
        fs::read_to_string(path).map_err(|err| format!("reading {}: {err}", path.display()))?;
    let trimmed = src.trim();
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        let seed: [u8; 32] = hex_decode(trimmed)?;
        return Ok(SigningKey::from_bytes(&seed));
    }
    let doc: DocumentMut = trimmed
        .parse()
        .map_err(|err| format!("invalid key file {}: {err}", path.display()))?;
    let secret_hex = doc
        .get("secret_key")
        .and_then(Item::as_str)
        .ok_or_else(|| format!("key file {} missing string `secret_key`", path.display()))?;
    let seed: [u8; 32] = hex_decode(secret_hex)?;
    Ok(SigningKey::from_bytes(&seed))
}

/// Signs valid `KJKM` v1 archive bytes with `signing_key`, returning archive
/// bytes with a verified 104-byte `SIG1` trailer attached.
pub fn sign_kjkm(archive_bytes: &[u8], signing_key: &SigningKey) -> Result<Vec<u8>, String> {
    let parsed = KjkmArchive::from_bytes(std::sync::Arc::from(archive_bytes))
        .map_err(|err| err.to_string())?;
    let msg = sig1_signing_message(&parsed.mod_digest());
    let sig: Signature = signing_key.sign(&msg);
    let pubkey = signing_key.verifying_key().to_bytes();
    KjkmArchive::attach_sig1(archive_bytes, pubkey, sig.to_bytes()).map_err(|err| err.to_string())
}

/// Built-in trust ring (`data/trust_ring.toml`): trusted public keys and
/// revocation tombstones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrustRing {
    pub trusted: BTreeMap<[u8; 32], String>,
    pub revoked: BTreeMap<[u8; 32], String>,
}

impl TrustRing {
    pub fn from_toml(src: &str) -> Result<Self, String> {
        let doc: DocumentMut = src
            .parse()
            .map_err(|err| format!("invalid trust_ring.toml: {err}"))?;
        let mut ring = Self::default();
        if let Some(arr) = doc.get("trusted").and_then(Item::as_array_of_tables) {
            for tbl in arr.iter() {
                let label = tbl
                    .get("label")
                    .and_then(Item::as_str)
                    .ok_or_else(|| "trust_ring `[[trusted]]` missing `label`".to_string())?
                    .to_string();
                let pk_hex = tbl
                    .get("pubkey")
                    .and_then(Item::as_str)
                    .ok_or_else(|| "trust_ring `[[trusted]]` missing `pubkey`".to_string())?;
                let pk: [u8; 32] = hex_decode(pk_hex)?;
                ring.trusted.insert(pk, label);
            }
        }
        if let Some(arr) = doc.get("revoked").and_then(Item::as_array_of_tables) {
            for tbl in arr.iter() {
                let pk_hex = tbl
                    .get("pubkey")
                    .and_then(Item::as_str)
                    .ok_or_else(|| "trust_ring `[[revoked]]` missing `pubkey`".to_string())?;
                let reason = tbl
                    .get("reason")
                    .and_then(Item::as_str)
                    .unwrap_or("revoked")
                    .to_string();
                let pk: [u8; 32] = hex_decode(pk_hex)?;
                ring.revoked.insert(pk, reason);
            }
        }
        Ok(ring)
    }

    pub fn from_file(path: &Path) -> Result<Self, String> {
        let src =
            fs::read_to_string(path).map_err(|err| format!("reading {}: {err}", path.display()))?;
        Self::from_toml(&src)
    }

    /// Loads the engine's compiled-in `data/trust_ring.toml` (trusted official keys
    /// and revocation tombstones).
    pub fn bundled() -> Self {
        Self::from_toml(include_str!("../../../data/trust_ring.toml"))
            .expect("bundled data/trust_ring.toml must be valid")
    }
}

/// Local Trust-On-First-Use (TOFU) pin store (`KJK_HOME/trusted_keys.toml`),
/// mapping `mod_id -> pubkey`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TofuStore {
    pub pins: BTreeMap<String, [u8; 32]>,
}

impl TofuStore {
    pub fn from_toml(src: &str) -> Result<Self, String> {
        let doc: DocumentMut = src
            .parse()
            .map_err(|err| format!("invalid trusted_keys.toml: {err}"))?;
        let mut store = Self::default();
        if let Some(tbl) = doc.get("pins").and_then(Item::as_table_like) {
            for (mod_id, val) in tbl.iter() {
                let pk_hex = val.as_str().ok_or_else(|| {
                    format!("trusted_keys.toml `[pins].{mod_id}` must be a hex string")
                })?;
                let pk: [u8; 32] = hex_decode(pk_hex)?;
                store.pins.insert(mod_id.to_ascii_lowercase(), pk);
            }
        }
        Ok(store)
    }

    pub fn from_file(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let src =
            fs::read_to_string(path).map_err(|err| format!("reading {}: {err}", path.display()))?;
        Self::from_toml(&src)
    }

    pub fn to_toml(&self) -> String {
        let mut out = String::from("# KJK local TOFU mod signing key pins\n[pins]\n");
        for (mod_id, pk) in &self.pins {
            out.push_str(&format!("{mod_id:?} = \"{}\"\n", hex_encode(pk)));
        }
        out
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|err| format!("creating {}: {err}", parent.display()))?;
        }
        fs::write(path, self.to_toml()).map_err(|err| format!("writing {}: {err}", path.display()))
    }

    /// Pins `pubkey` for `mod_id` if unpinned or identical; refuses silent key swap.
    pub fn pin(&mut self, mod_id: &str, pubkey: [u8; 32]) -> Result<(), String> {
        let id = mod_id.to_ascii_lowercase();
        if let Some(&existing) = self.pins.get(&id)
            && existing != pubkey
        {
            return Err(format!(
                "TOFU key mismatch for mod {id:?}: pinned {}, got {}",
                hex_encode(&existing),
                hex_encode(&pubkey)
            ));
        }
        self.pins.insert(id, pubkey);
        Ok(())
    }
}

/// Result of verifying a `KJKM` v1 archive's `SIG1` signature against the
/// built-in [`TrustRing`] and local [`TofuStore`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustVerdict {
    TrustedBuiltIn {
        label: String,
        pubkey: [u8; 32],
    },
    TrustedTofu {
        pubkey: [u8; 32],
    },
    UntrustedNewKey {
        pubkey: [u8; 32],
    },
    Unsigned,
    RevokedKey {
        pubkey: [u8; 32],
        reason: String,
    },
    KeyMismatch {
        mod_id: String,
        expected_pubkey: [u8; 32],
        actual_pubkey: [u8; 32],
    },
    /// A previously TOFU-pinned mod was delivered without a `SIG1` signature
    /// (signature-stripping downgrade attack).
    PinnedButUnsigned {
        mod_id: String,
        expected_pubkey: [u8; 32],
    },
    InvalidSignature {
        reason: String,
    },
}

impl TrustVerdict {
    /// True if this verdict MUST hard-abort loading or syncing the archive.
    pub fn is_hard_error(&self) -> bool {
        matches!(
            self,
            TrustVerdict::InvalidSignature { .. }
                | TrustVerdict::RevokedKey { .. }
                | TrustVerdict::KeyMismatch { .. }
                | TrustVerdict::PinnedButUnsigned { .. }
        )
    }

    /// Short machine-readable badge name for CLI/UI output.
    pub fn badge(&self) -> &'static str {
        match self {
            TrustVerdict::TrustedBuiltIn { .. } => "trusted_builtin",
            TrustVerdict::TrustedTofu { .. } => "trusted_tofu",
            TrustVerdict::UntrustedNewKey { .. } => "untrusted_new_key",
            TrustVerdict::Unsigned => "unsigned",
            TrustVerdict::RevokedKey { .. } => "revoked_key",
            TrustVerdict::KeyMismatch { .. } => "key_mismatch",
            TrustVerdict::PinnedButUnsigned { .. } => "pinned_but_unsigned",
            TrustVerdict::InvalidSignature { .. } => "invalid_signature",
        }
    }
}

impl fmt::Display for TrustVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TrustVerdict::TrustedBuiltIn { label, pubkey } => {
                write!(
                    f,
                    "trusted built-in key {label:?} ({})",
                    &hex_encode(pubkey)[..16]
                )
            }
            TrustVerdict::TrustedTofu { pubkey } => {
                write!(f, "trusted TOFU key ({})", &hex_encode(pubkey)[..16])
            }
            TrustVerdict::UntrustedNewKey { pubkey } => {
                write!(
                    f,
                    "valid signature from new unpinned key ({})",
                    &hex_encode(pubkey)[..16]
                )
            }
            TrustVerdict::Unsigned => f.write_str("unsigned archive"),
            TrustVerdict::RevokedKey { pubkey, reason } => {
                write!(
                    f,
                    "REVOKED signing key ({}): {reason}",
                    &hex_encode(pubkey)[..16]
                )
            }
            TrustVerdict::KeyMismatch {
                mod_id,
                expected_pubkey,
                actual_pubkey,
            } => write!(
                f,
                "TOFU KEY MISMATCH for mod {mod_id:?}: pinned {}, archive signed by {}",
                &hex_encode(expected_pubkey)[..16],
                &hex_encode(actual_pubkey)[..16]
            ),
            TrustVerdict::PinnedButUnsigned {
                mod_id,
                expected_pubkey,
            } => write!(
                f,
                "TOFU SIGNATURE STRIPPED for mod {mod_id:?}: pinned {}, archive is unsigned",
                &hex_encode(expected_pubkey)[..16]
            ),
            TrustVerdict::InvalidSignature { reason } => {
                write!(f, "INVALID Ed25519 signature: {reason}")
            }
        }
    }
}

/// Verifies an offered or archived `SIG1` Ed25519 signature over `mod_digest`
/// using **`VerifyingKey::verify_strict`**, then checks revocation tombstones,
/// built-in trust ring, and local TOFU pins for `mod_id`.
///
/// If `mod_id` is already pinned in `tofu` and no signature is present, returns
/// [`TrustVerdict::PinnedButUnsigned`] (a hard error) to prevent signature-stripping
/// downgrade attacks.
pub fn verify_offer_signature(
    mod_id: &str,
    mod_digest: &[u8; 32],
    pubkey: Option<&[u8; 32]>,
    signature: Option<&[u8; 64]>,
    trust_ring: &TrustRing,
    tofu: &TofuStore,
) -> TrustVerdict {
    let id = mod_id.to_ascii_lowercase();
    let (pk_bytes, sig_bytes) = match (pubkey, signature) {
        (None, None) => {
            if let Some(&pinned) = tofu.pins.get(&id) {
                return TrustVerdict::PinnedButUnsigned {
                    mod_id: id,
                    expected_pubkey: pinned,
                };
            }
            return TrustVerdict::Unsigned;
        }
        (Some(pk), Some(sig)) => (pk, sig),
        _ => {
            return TrustVerdict::InvalidSignature {
                reason: "incomplete Ed25519 signature metadata".to_string(),
            };
        }
    };
    let Ok(vk) = VerifyingKey::from_bytes(pk_bytes) else {
        return TrustVerdict::InvalidSignature {
            reason: "malformed Ed25519 public key".to_string(),
        };
    };
    let sig = Signature::from_bytes(sig_bytes);
    let msg = sig1_signing_message(mod_digest);
    if let Err(err) = vk.verify_strict(&msg, &sig) {
        return TrustVerdict::InvalidSignature {
            reason: err.to_string(),
        };
    }
    if let Some(reason) = trust_ring.revoked.get(pk_bytes) {
        return TrustVerdict::RevokedKey {
            pubkey: *pk_bytes,
            reason: reason.clone(),
        };
    }
    if let Some(label) = trust_ring.trusted.get(pk_bytes) {
        return TrustVerdict::TrustedBuiltIn {
            label: label.clone(),
            pubkey: *pk_bytes,
        };
    }
    if let Some(&pinned) = tofu.pins.get(&id) {
        if pinned == *pk_bytes {
            return TrustVerdict::TrustedTofu { pubkey: *pk_bytes };
        }
        return TrustVerdict::KeyMismatch {
            mod_id: id,
            expected_pubkey: pinned,
            actual_pubkey: *pk_bytes,
        };
    }
    TrustVerdict::UntrustedNewKey { pubkey: *pk_bytes }
}

/// Verifies `archive`'s optional `SIG1` Ed25519 trailer using
/// **`VerifyingKey::verify_strict`**, then checks revocation tombstones,
/// built-in trust ring, and local TOFU pins for `mod_id`.
pub fn verify_kjkm(
    archive: &KjkmArchive,
    mod_id: &str,
    trust_ring: &TrustRing,
    tofu: &TofuStore,
) -> TrustVerdict {
    let sig = archive.signature();
    verify_offer_signature(
        mod_id,
        &archive.mod_digest(),
        sig.as_ref().map(|t| &t.pubkey),
        sig.as_ref().map(|t| &t.signature),
        trust_ring,
        tofu,
    )
}
