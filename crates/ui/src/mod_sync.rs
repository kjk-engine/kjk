//! Opt-in co-op `.kjkmod` sync consent view model (`ui::mod_sync`, PR 4.7).
//!
//! Displays every mod the host offers to sync before any archive is downloaded
//! or mounted:
//! - Mod ID, version, size in bytes (or `Cached` when already in `KJK_STORE/synced-mods/`)
//! - Full 32-byte `mod_digest` (with short 12-hex display prefix)
//! - Ed25519 trust badge (`TrustedRing`, `TofuPinned`, `NewSigner`, `Unsigned`,
//!   `PinnedButUnsigned`, `KeyMismatch`, `InvalidSignature`, `RevokedKey`)
//! - `[view_wasm]` presentation capabilities (`camera`, `audio`, `look_steer`)
//!   and sim-side capabilities (`wasm`, `scripts`, `replaces`)
//!
//! Hard security rule: any row with `InvalidSignature`, `RevokedKey`,
//! `KeyMismatch`, or `PinnedButUnsigned` hard-aborts consent
//! (`ModSyncConsentModal::hard_abort_reason()` is `Some(...)`). Unsigned mods
//! over unencrypted direct UDP are refused by default unless explicitly opted in.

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
    /// Archive has no `SIG1` trailer (unsigned; refused over direct UDP unless
    /// explicitly opted in via `allow_unsigned`).
    Unsigned,
    /// **HARD ABORT**: mod ID was previously TOFU-pinned, but the offered archive
    /// had its `SIG1` signature stripped (downgrade attack).
    PinnedButUnsigned,
    /// **HARD ABORT**: signing key does not match the previously TOFU-pinned key.
    KeyMismatch,
    /// **HARD ABORT**: `SIG1` signature failed `ed25519-dalek` `verify_strict`.
    InvalidSignature,
    /// **HARD ABORT**: signing key is revoked in `data/trust_ring.toml`.
    RevokedKey { reason: String },
}

impl ModSyncTrustBadge {
    /// Returns `true` if this badge forbids accepting the sync offer under all policies.
    pub fn is_hard_abort(&self) -> bool {
        matches!(
            self,
            Self::PinnedButUnsigned
                | Self::KeyMismatch
                | Self::InvalidSignature
                | Self::RevokedKey { .. }
        )
    }

    pub fn label(&self) -> String {
        match self {
            Self::TrustedRing { key_label } => {
                format!("Verified ({})", sanitize_display(key_label))
            }
            Self::TofuPinned => "Verified (Previously Trusted)".to_string(),
            Self::NewSigner => "New Signer (TOFU)".to_string(),
            Self::Unsigned => "Unsigned (unauthenticated over direct UDP)".to_string(),
            Self::PinnedButUnsigned => {
                "BLOCKED: Signature Stripped (Previously Pinned)".to_string()
            }
            Self::KeyMismatch => "BLOCKED: Signer Key Mismatch".to_string(),
            Self::InvalidSignature => "BLOCKED: Invalid Signature".to_string(),
            Self::RevokedKey { reason } => {
                format!("BLOCKED: Revoked Key ({})", sanitize_display(reason))
            }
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

/// Strips ANSI CSI/OSC escape sequences, ASCII/Unicode control characters, and
/// Unicode bidirectional override characters from untrusted display strings.
pub fn sanitize_display(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            // Skip ANSI CSI (`ESC [ ... final`) or single-char escape.
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            continue;
        }
        if ch.is_control()
            || matches!(
                ch,
                '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
            )
        {
            continue;
        }
        out.push(ch);
    }
    out
}

/// One row presented in the opt-in co-op mod-sync consent prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModSyncRow {
    pub mod_id: String,
    pub version: String,
    pub archive_bytes: u64,
    pub cached: bool,
    /// Full 32-byte `mod_digest` bound to user consent.
    pub mod_digest: [u8; 32],
    /// First 12 lowercase hex characters of `mod_digest`.
    pub short_digest: String,
    pub trust: ModSyncTrustBadge,
    pub view_caps: ModSyncViewCaps,
    /// Sim-side / UI surface capabilities disclosed alongside view capabilities
    /// (e.g. `sim_wasm`, `scripts`, `ui.hud`, `ui.dialog`).
    pub sim_caps: Vec<String>,
}

impl ModSyncRow {
    /// Human-readable single-line summary for both GUI rows and CLI logs.
    /// Untrusted fields are sanitized against terminal/UI escape injection.
    pub fn format_line(&self) -> String {
        let transfer = if self.cached {
            "cached".to_string()
        } else {
            format!("{} B", self.archive_bytes)
        };
        let mod_id = sanitize_display(&self.mod_id);
        let version = sanitize_display(&self.version);
        let short_digest = sanitize_display(&self.short_digest);
        let sim_part = if self.sim_caps.is_empty() {
            String::new()
        } else {
            let clean: Vec<String> = self.sim_caps.iter().map(|s| sanitize_display(s)).collect();
            format!(" | sim: {}", clean.join(", "))
        };
        format!(
            "{mod_id} v{version} [{short_digest}] ({transfer}) | {} | view: {}{sim_part}",
            self.trust.label(),
            self.view_caps.summary()
        )
    }
}

/// Cryptographic proof of user consent bound to a specific offer token and
/// ordered list of full 32-byte mod digests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentedOffer {
    pub token: u64,
    pub approved_digests: Vec<[u8; 32]>,
    pub allow_unsigned: bool,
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
            .fold(0u64, u64::saturating_add)
    }

    /// Returns a hard-abort reason if ANY offered mod has an invalid signature,
    /// revoked key, TOFU key mismatch, or stripped signature on a pinned mod.
    pub fn hard_abort_reason(&self) -> Option<String> {
        for row in &self.rows {
            if row.trust.is_hard_abort() {
                return Some(format!(
                    "mod {:?} [{}]: {}",
                    sanitize_display(&row.mod_id),
                    sanitize_display(&row.short_digest),
                    row.trust.label()
                ));
            }
        }
        None
    }

    /// Resolves an opt-in acceptance under default signed-only policy
    /// (`allow_unsigned = false`). Use [`Self::resolve_with_policy`] when the
    /// user explicitly opts in to unsigned mods over unencrypted direct UDP.
    pub fn resolve(&self, user_accepted: bool) -> ModSyncDecision {
        self.resolve_with_policy(user_accepted, false)
    }

    /// Resolves an opt-in acceptance with explicit `allow_unsigned` control.
    /// Never permits accepting when [`Self::hard_abort_reason`] is `Some`.
    pub fn resolve_with_policy(
        &self,
        user_accepted: bool,
        allow_unsigned: bool,
    ) -> ModSyncDecision {
        if let Some(reason) = self.hard_abort_reason() {
            return ModSyncDecision::BlockedHardAbort(reason);
        }
        if !allow_unsigned {
            for row in &self.rows {
                if row.trust == ModSyncTrustBadge::Unsigned {
                    return ModSyncDecision::BlockedHardAbort(format!(
                        "mod {:?} [{}] is unsigned (direct UDP is unencrypted; explicit unsigned opt-in required)",
                        sanitize_display(&row.mod_id),
                        sanitize_display(&row.short_digest)
                    ));
                }
            }
        }
        if user_accepted {
            ModSyncDecision::Accept
        } else {
            ModSyncDecision::Decline
        }
    }

    /// Produces a [`ConsentedOffer`] bound to `token` and the full 32-byte
    /// digests shown in this modal, if and only if [`Self::resolve_with_policy`]
    /// returns [`ModSyncDecision::Accept`].
    pub fn consent_for_offer(
        &self,
        token: u64,
        user_accepted: bool,
        allow_unsigned: bool,
    ) -> Result<ConsentedOffer, ModSyncDecision> {
        match self.resolve_with_policy(user_accepted, allow_unsigned) {
            ModSyncDecision::Accept => Ok(ConsentedOffer {
                token,
                approved_digests: self.rows.iter().map(|r| r.mod_digest).collect(),
                allow_unsigned,
            }),
            other => Err(other),
        }
    }
}

impl fmt::Display for ModSyncConsentModal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "Host {:?} offers {} mod(s) ({} B to download):",
            sanitize_display(&self.host_name),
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
