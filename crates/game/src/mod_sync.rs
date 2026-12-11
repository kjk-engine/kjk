//! Host-side Phase 4.7 lobby mod-sync catalog builder and guest mounting
//! helpers for `.kjkmod` archives, including kjk Studio (`engine_api = "0.4"`)
//! mods (plan section 5.10 and milestone M6).
//!
//! Every redistributable `.kjkmod` archive is checked with
//! [`map_build::copied::check_archive_copied_stock_rooms`] *before* it can be
//! registered in [`net::mod_sync::SyncCatalog`], ensuring copied stock KOTOR
//! room models, walkmeshes, and lightmap textures are never offered or sent to
//! joining players.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use map_build::copied::{CopiedRoomError, check_archive_copied_stock_rooms};
use net::handshake::{Credentials, Refusal};
use net::mod_sync::{
    HostPhase, SyncCatalog, SyncCatalogCandidate, SyncCatalogError, SyncGateDecision,
    ViewSyncCapabilities, evaluate_sync_gate,
};
use record::ModSource;
use vfs::kjkm::KjkmArchive;
use vfs::profile::{LayerKind, Profile, ProfileLayer};
use vfs::{Discovery, Game};

use crate::profile::LoadedProfile;

/// Why a sim-affecting mod in the host's profile was not registered in the
/// lobby [`SyncCatalog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostSyncSkipReason {
    /// Mounted from a loose folder rather than a `.kjkmod` archive.
    LooseFolder,
    /// `mod.toml` does not set `redistributable = true`.
    NotRedistributable,
    /// Refused by the section 5.10 copied stock room file check (or missing
    /// stock install under decision D26).
    CopiedStockRoom(CopiedRoomError),
    /// Refused by `record::check_level_files` (undeclared Studio capabilities
    /// or malformed level files).
    LevelFiles(String),
    /// Refused by [`SyncCatalog::register`] (for example > 64 MiB, denied
    /// filename, manifest mismatch, or session size cap).
    Catalog(SyncCatalogError),
    /// The `.kjkmod` file on disk changed after the profile mounted it.
    DigestChanged,
    /// I/O error reading the `.kjkmod` archive bytes from disk.
    Io(String),
}

impl fmt::Display for HostSyncSkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LooseFolder => write!(f, "mounted from a loose folder, not a `.kjkmod` archive"),
            Self::NotRedistributable => {
                write!(f, "does not set `[mod].redistributable = true`")
            }
            Self::CopiedStockRoom(err) => write!(f, "{err}"),
            Self::LevelFiles(err) => write!(f, "level file check failed: {err}"),
            Self::Catalog(err) => write!(f, "{err}"),
            Self::DigestChanged => {
                write!(f, "`.kjkmod` archive on disk changed after it was mounted")
            }
            Self::Io(err) => write!(f, "reading archive bytes: {err}"),
        }
    }
}

impl std::error::Error for HostSyncSkipReason {}

/// One sim-affecting mod from the host's profile that could not be registered
/// for co-op lobby sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedSyncMod {
    pub mod_id: String,
    pub reason: HostSyncSkipReason,
}

/// Host's prepared co-op lobby sync catalog and required simulation mod IDs.
#[derive(Debug, Default, Clone)]
pub struct HostSyncPlan {
    pub catalog: SyncCatalog,
    pub required_sim_mods: Vec<String>,
    pub skipped: Vec<SkippedSyncMod>,
}

impl HostSyncPlan {
    /// Returns `true` when every required simulation mod in the host's profile
    /// is covered by `self.catalog` (and ready to offer in the lobby).
    pub fn covers_all_required(&self) -> bool {
        self.catalog
            .covers_all_sim_overlays(&self.required_sim_mods)
    }

    /// Runs the Phase 4.7 lobby-only sync gate against `peer_creds` using this
    /// host's catalog and required sim-mod list.
    pub fn evaluate_gate(
        &self,
        host_phase: HostPhase,
        host_creds: &Credentials,
        peer_creds: &Credentials,
        allow_client_mods: bool,
        session_token: u64,
    ) -> Result<SyncGateDecision, Refusal> {
        evaluate_sync_gate(
            host_phase,
            &self.catalog,
            &self.required_sim_mods,
            host_creds,
            peer_creds,
            allow_client_mods,
            session_token,
        )
    }
}

/// Extracts [`ViewSyncCapabilities`] from a parsed [`record::ModManifest`] so
/// the consent modal surfaces view-WASM permissions before download.
pub fn view_capabilities_of(manifest: &record::ModManifest) -> ViewSyncCapabilities {
    let has_view_wasm = manifest.view_wasm.is_some();
    ViewSyncCapabilities {
        has_view_wasm,
        camera: has_view_wasm,
        audio: has_view_wasm,
        look_steer: manifest.capabilities.view_look_steer,
    }
}

/// Validates one `.kjkmod` archive (manifest, Studio level-file capabilities,
/// and the section 5.10 copied stock room file check) and registers it into
/// `catalog`.
///
/// Any archive containing a copied stock room file (either inside
/// `modules/*.mod` or as a loose `.mdl`/`.mdx`/`.wok`/`.tpc`/`.tga` entry) or
/// missing a required stock install for verification (decision D26) is refused
/// before [`SyncCatalog::register`] is called and is never added to `catalog`.
pub fn register_archive_in_catalog(
    catalog: &mut SyncCatalog,
    archive_bytes: Vec<u8>,
    discovery: &Discovery,
) -> Result<String, HostSyncSkipReason> {
    let parsed = Arc::new(
        KjkmArchive::from_bytes(Arc::from(archive_bytes.as_slice())).map_err(|err| {
            HostSyncSkipReason::Catalog(SyncCatalogError::InvalidArchive {
                mod_id: String::new(),
                reason: err.to_string(),
            })
        })?,
    );
    let manifest_bytes = parsed
        .read_entry_bounded("mod.toml", 1024 * 1024)
        .map_err(|err| {
            HostSyncSkipReason::Catalog(SyncCatalogError::InvalidArchive {
                mod_id: String::new(),
                reason: format!("reading mod.toml: {err}"),
            })
        })?;
    let manifest_src = std::str::from_utf8(&manifest_bytes).map_err(|err| {
        HostSyncSkipReason::Catalog(SyncCatalogError::InvalidArchive {
            mod_id: String::new(),
            reason: format!("mod.toml is not UTF-8: {err}"),
        })
    })?;
    let manifest = record::ModManifest::from_toml(manifest_src).map_err(|err| {
        HostSyncSkipReason::Catalog(SyncCatalogError::InvalidArchive {
            mod_id: String::new(),
            reason: format!("invalid mod.toml: {err}"),
        })
    })?;
    if !manifest.redistributable {
        return Err(HostSyncSkipReason::NotRedistributable);
    }

    // Verify Studio level files and declared capabilities (`areas`, `lighting`,
    // `maps`, `ja_assets`) before offering the archive to peers.
    record::check_level_files(&manifest, &ModSource::Archive(Arc::clone(&parsed)))
        .map_err(HostSyncSkipReason::LevelFiles)?;

    // Section 5.10 / M6: refuse any copied stock room file before registering.
    check_archive_copied_stock_rooms(
        &manifest.id,
        manifest.game,
        manifest.redistributable,
        &parsed,
        discovery,
    )
    .map_err(HostSyncSkipReason::CopiedStockRoom)?;

    let entry_paths: Vec<String> = parsed.entries().iter().map(|e| e.path.clone()).collect();
    let pubkey = parsed.signature().map(|s| s.pubkey);
    let mod_digest = parsed.mod_digest();
    let view_capabilities = view_capabilities_of(&manifest);
    let mod_id = manifest.id.clone();

    catalog
        .register(SyncCatalogCandidate {
            mod_id: &manifest.id,
            version: &manifest.version,
            mod_digest,
            layer_is_kjkm: true,
            redistributable: manifest.redistributable,
            entry_paths: &entry_paths,
            pubkey,
            view_capabilities,
            archive_bytes,
        })
        .map_err(HostSyncSkipReason::Catalog)?;

    Ok(mod_id)
}

/// Builds a [`HostSyncPlan`] from the host's active [`LoadedProfile`].
///
/// Only simulation-affecting mods (`profile.sim_mod_indices`) are considered
/// required for joining players; client-only mods (such as a separate
/// client-only lightmap `bakes/` mod) stay local and are never forced over
/// co-op sync.
pub fn build_host_sync_plan(profile: &LoadedProfile, discovery: &Discovery) -> HostSyncPlan {
    let mut catalog = SyncCatalog::new();
    let mut required_sim_mods = Vec::with_capacity(profile.sim_mod_indices.len());
    let mut skipped = Vec::new();

    for &(_sim_idx, pos) in &profile.sim_mod_indices {
        let solved = &profile.solved_mods[pos];
        let mod_id = solved.manifest.id.clone();
        required_sim_mods.push(mod_id.clone());

        let source = match profile.sources.get(&solved.root) {
            Ok(source) => source,
            Err(err) => {
                skipped.push(SkippedSyncMod {
                    mod_id,
                    reason: HostSyncSkipReason::Io(err),
                });
                continue;
            }
        };
        let ModSource::Archive(mounted_archive) = source else {
            skipped.push(SkippedSyncMod {
                mod_id,
                reason: HostSyncSkipReason::LooseFolder,
            });
            continue;
        };
        if !solved.manifest.redistributable {
            skipped.push(SkippedSyncMod {
                mod_id,
                reason: HostSyncSkipReason::NotRedistributable,
            });
            continue;
        }
        let bytes = match std::fs::read(&solved.root) {
            Ok(bytes) => bytes,
            Err(err) => {
                skipped.push(SkippedSyncMod {
                    mod_id,
                    reason: HostSyncSkipReason::Io(format!("{}: {err}", solved.root.display())),
                });
                continue;
            }
        };
        // Guard against TOCTOU modification between profile load and catalog build.
        let disk_digest = match KjkmArchive::from_bytes(Arc::from(bytes.as_slice())) {
            Ok(parsed) => parsed.mod_digest(),
            Err(err) => {
                skipped.push(SkippedSyncMod {
                    mod_id,
                    reason: HostSyncSkipReason::Catalog(SyncCatalogError::InvalidArchive {
                        mod_id: solved.manifest.id.clone(),
                        reason: err.to_string(),
                    }),
                });
                continue;
            }
        };
        if disk_digest != mounted_archive.mod_digest() {
            skipped.push(SkippedSyncMod {
                mod_id,
                reason: HostSyncSkipReason::DigestChanged,
            });
            continue;
        }
        if let Err(reason) = register_archive_in_catalog(&mut catalog, bytes, discovery) {
            skipped.push(SkippedSyncMod { mod_id, reason });
        }
    }

    HostSyncPlan {
        catalog,
        required_sim_mods,
        skipped,
    }
}

/// Builds a guest [`Profile`] mounting `synced_archives` directly as
/// [`LayerKind::KjkMod`] layers (without unpacking them to disk), optionally
/// preserving the guest's existing `base` profile layers.
pub fn profile_with_synced_archives(
    base: Option<&Profile>,
    game: Game,
    synced_archives: &[PathBuf],
) -> Profile {
    let mut profile = match base {
        Some(existing) => existing.clone(),
        None => Profile {
            schema_version: Profile::SCHEMA_VERSION,
            name: "synced-coop".to_string(),
            game,
            layers: vec![ProfileLayer {
                name: "base".to_string(),
                kind: LayerKind::Install,
                path: None,
                namespace: None,
                enabled: true,
            }],
            rules_override: None,
        },
    };
    for path in synced_archives {
        let already_present = profile
            .layers
            .iter()
            .any(|layer| layer.kind == LayerKind::KjkMod && layer.path.as_deref() == Some(path));
        if already_present {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("synced-mod")
            .to_string();
        profile.layers.push(ProfileLayer {
            kind: LayerKind::KjkMod,
            name,
            path: Some(Path::to_path_buf(path)),
            namespace: None,
            enabled: true,
        });
    }
    profile
}
