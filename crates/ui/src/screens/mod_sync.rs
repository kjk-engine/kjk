//! Opt-in co-op `.kjkmod` sync consent screen model (`ui::screens::mod_sync`, PR 4.7).
//!
//! Displays every mod the host offers to sync before any archive is downloaded
//! or mounted:
//! - Mod ID, version, size in bytes (or `Cached` when already in `KJK_HOME/synced-mods/`)
//! - Short 12-hex `mod_digest`
//! - Ed25519 trust badge (`TrustedRing`, `TofuPinned`, `Unsigned`, `KeyMismatch`,
//!   `InvalidSignature`, `RevokedKey`)
//! - `[view_wasm]` presentation capabilities (`camera`, `audio`, `look_steer`)
//!
//! Hard security rule: any row with `InvalidSignature`, `RevokedKey`, or
//! `KeyMismatch` hard-aborts consent (`ModSyncConsentModal::hard_abort_reason()`
//! is `Some(...)` and `accept()` returns `Err(...)`).

use std::fmt;

/// Trust badge shown next to each offered `.kjkmod` in the consent screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModSyncTrustBadge {
    /// Signed by a key in `data/trust_ring.toml`.
    TrustedRing { key_label: String },
    /// Signed by a key already pinned in `KJK_HOME/trusted_keys.toml` (TOFU).
    TofuPinned,
    /// Signed by a previously unseen valid Ed25519 key (first-use prompt).
    NewSigner,
    /// Archive has no `SIG1` trailer (unsigned; allowed only with explicit consent).
    Unsigned,
    /// **HARD ABORT**: signing key does not match the previously TOFU-pinned key.
    KeyMismatch,
    /// **HARD ABORT**: `SIG1` signature failed `ed25519-dalek` `verify_strict`.
    InvalidSignature,
    /// **HARD ABORT**: signing key is revoked in `data/trust_ring.toml`.
    RevokedKey { reason: String },
}

impl ModSyncTrustBadge {
    /// Returns `true` if this badge forbids accepting the sync offer.
    pub fn is_hard_abort(&self) -> bool {
        matches!(
            self,
            Self::KeyMismatch | Self::InvalidSignature | Self::RevokedKey { .. }
        )
    }

    pub fn label(&self) -> String {
        match self {
            Self::TrustedRing { key_label } => format!("Verified ({key_label})"),
            Self::TofuPinned => "Verified (Previously Trusted)".to_string(),
            Self::NewSigner => "New Signer (TOFU)".to_string(),
            Self::Unsigned => "Unsigned".to_string(),
            Self::KeyMismatch => "BLOCKED: Signer Key Mismatch".to_string(),
            Self::InvalidSignature => "BLOCKED: Invalid Signature".to_string(),
            Self::RevokedKey { reason } => format!("BLOCKED: Revoked Key ({reason})"),
        }
    }
}

/// `[view_wasm]` capabilities displayed on the consent screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModSyncViewCaps {
    pub has_view_wasm: bool,
    pub camera: bool,
    pub audio: bool,
    pub look_steer: bool,
}

impl ModSyncViewCaps {
    pub fn summary(&self) -> String {
        if !self.has_view_wasm {
            return "None".to_string();
        }
        let mut caps = Vec::new();
        if self.camera {
            caps.push("camera");
        }
        if self.audio {
            caps.push("audio");
        }
        if self.look_steer {
            caps.push("look_steer");
        }
        if caps.is_empty() {
            "view_wasm (HUD only)".to_string()
        } else {
            format!("view_wasm ({})", caps.join(", "))
        }
    }
}

/// One row presented in the opt-in co-op mod-sync consent prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSyncRow {
    pub mod_id: String,
    pub version: String,
    pub archive_bytes: u64,
    pub cached: bool,
    /// First 12 lowercase hex characters of `mod_digest`.
    pub short_digest: String,
    pub trust: ModSyncTrustBadge,
    pub view_caps: ModSyncViewCaps,
}

impl ModSyncRow {
    /// Human-readable single-line summary for both GUI rows and CLI logs.
    pub fn format_line(&self) -> String {
        let transfer = if self.cached {
            "cached".to_string()
        } else {
            format!("{} B", self.archive_bytes)
        };
        format!(
            "{} v{} [{}] ({transfer}) | {} | view: {}",
            self.mod_id,
            self.version,
            self.short_digest,
            self.trust.label(),
            self.view_caps.summary()
        )
    }
}

/// Explicit user decision on a co-op mod-sync offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModSyncDecision {
    Accept,
    Decline,
    BlockedHardAbort(String),
}

/// Opt-in consent screen state for lobby `.kjkmod` co-op sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSyncConsentModal {
    pub host_name: String,
    pub rows: Vec<ModSyncRow>,
}

impl ModSyncConsentModal {
    pub fn new(host_name: impl Into<String>, rows: Vec<ModSyncRow>) -> Self {
        Self {
            host_name: host_name.into(),
            rows,
        }
    }

    /// Total download size in bytes across uncached mods only.
    pub fn download_bytes(&self) -> u64 {
        self.rows
            .iter()
            .filter(|r| !r.cached)
            .map(|r| r.archive_bytes)
            .sum()
    }

    /// Returns a hard-abort reason if ANY offered mod has an invalid signature,
    /// revoked key, or TOFU key mismatch.
    pub fn hard_abort_reason(&self) -> Option<String> {
        for row in &self.rows {
            if row.trust.is_hard_abort() {
                return Some(format!(
                    "mod {:?} [{}]: {}",
                    row.mod_id,
                    row.short_digest,
                    row.trust.label()
                ));
            }
        }
        None
    }

    /// Resolves an opt-in acceptance (either via UI button or CLI `--accept-mod-sync`).
    /// Never permits accepting when [`Self::hard_abort_reason`] is `Some`.
    pub fn resolve(&self, user_accepted: bool) -> ModSyncDecision {
        if let Some(reason) = self.hard_abort_reason() {
            return ModSyncDecision::BlockedHardAbort(reason);
        }
        if user_accepted {
            ModSyncDecision::Accept
        } else {
            ModSyncDecision::Decline
        }
    }
}

impl fmt::Display for ModSyncConsentModal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "Host {:?} offers {} mod(s) ({} B to download):",
            self.host_name,
            self.rows.len(),
            self.download_bytes()
        )?;
        for row in &self.rows {
            writeln!(f, "  - {}", row.format_line())?;
        }
        if let Some(reason) = self.hard_abort_reason() {
            writeln!(f, "ABORTED: {reason}")?;
        }
        Ok(())
    }
}
