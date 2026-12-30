//! Host-side Phase 4.7 lobby mod-sync catalog builder and guest mounting
//! helpers for `.kjkmod` archives, including kjk Studio (`engine_api = "0.4"`)
//! mods (plan section 5.10 and milestone M6).
//!
//! Every redistributable `.kjkmod` archive is checked with
//! [`map_build::copied::StockRoomIndex`] /
//! [`map_build::copied::check_archive_copied_stock_rooms`] *before* it can be
//! registered in [`net::mod_sync::SyncCatalog`], ensuring copied stock KOTOR
//! room models, walkmeshes, and lightmap textures are never offered or sent to
//! joining players.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use map_build::copied::{CopiedRoomError, StockRoomIndex, check_archive_copied_stock_rooms};
use net::handshake::{Credentials, Refusal};
use net::mod_sync::{
    HostPhase, SyncCatalog, SyncCatalogCandidate, SyncCatalogError, SyncGateDecision,
    ViewSyncCapabilities, evaluate_sync_gate,
};
use record::ModSource;
use vfs::kjkm::KjkmArchive;
use vfs::profile::{LayerKind, Profile, ProfileLayer};
use vfs::resolver::StockTxiLookup;
use vfs::{Discovery, Game};

use crate::profile::LoadedProfile;

/// Why a sim-affecting mod or layer in the host's profile was not registered in
/// the lobby [`SyncCatalog`].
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
    /// Active simulation-affecting profile layer that cannot be distributed as
    /// a `.kjkmod` archive (`tsl_patch`, plain `mod_folder` without `mod.toml`,
    /// or profile-level `rules_override`).
    UnsyncableLayer { kind: &'static str },
    /// I/O or source lookup error accessing the mod.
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
            Self::UnsyncableLayer { kind } => write!(
                f,
                "active {kind} layer changes the simulation and cannot be sent via `.kjkmod` sync"
            ),
            Self::Io(err) => write!(f, "reading mod source: {err}"),
        }
    }
}

impl std::error::Error for HostSyncSkipReason {}

/// One sim-affecting mod or profile layer from the host's profile that could
/// not be registered for co-op lobby sync.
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
    /// Returns `true` when every required simulation mod and layer in the
    /// host's profile is covered by `self.catalog` (and ready to offer in the
    /// lobby).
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

/// Validates one `.kjkmod` archive (manifest, per-entry BLAKE3 integrity,
/// Studio level-file capabilities, and the section 5.10 copied stock room file
/// check) and registers it into `catalog`.
///
/// Any archive containing a copied stock room file (either inside a
/// `*.mod`/`*.erf`/`*.rim` container or as a loose
/// `.mdl`/`.mdx`/`.wok`/`.tpc`/`.tga` entry) or missing a required stock
/// install for verification (decision D26) is refused before
/// [`SyncCatalog::register`] is called and is never added to `catalog`.
pub fn register_archive_in_catalog(
    catalog: &mut SyncCatalog,
    archive_bytes: Vec<u8>,
    discovery: &Discovery,
) -> Result<String, HostSyncSkipReason> {
    register_archive_with_stock(catalog, archive_bytes, discovery, None)
}

fn register_archive_with_stock(
    catalog: &mut SyncCatalog,
    archive_bytes: Vec<u8>,
    discovery: &Discovery,
    stock_index: Option<&StockRoomIndex>,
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

    // Verify every entry's payload integrity on the host before offering it.
    for entry in parsed.entries() {
        parsed.read_entry(&entry.path).map_err(|err| {
            HostSyncSkipReason::Catalog(SyncCatalogError::InvalidArchive {
                mod_id: manifest.id.clone(),
                reason: format!("entry {:?} failed integrity check: {err}", entry.path),
            })
        })?;
    }

    // Verify Studio level files and declared capabilities (`areas`, `lighting`,
    // `maps`, `ja_assets`) before offering the archive to peers.
    record::check_level_files(&manifest, &ModSource::Archive(Arc::clone(&parsed)))
        .map_err(HostSyncSkipReason::LevelFiles)?;

    // Section 5.10 / M6: refuse any copied stock room file before registering.
    match stock_index {
        Some(index) if index.game() == manifest.game => {
            index
                .check_archive(
                    &manifest.id,
                    manifest.game,
                    manifest.redistributable,
                    &parsed,
                )
                .map_err(HostSyncSkipReason::CopiedStockRoom)?;
        }
        _ => {
            check_archive_copied_stock_rooms(
                &manifest.id,
                manifest.game,
                manifest.redistributable,
                &parsed,
                discovery,
            )
            .map_err(HostSyncSkipReason::CopiedStockRoom)?;
        }
    }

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
/// Opens the stock install index at most once per call to:
/// 1. Refine `sim_mod_indices` with [`StockTxiLookup`] so client-only visual
///    packs overriding stock additive textures are not treated as required sim
///    mods.
/// 2. Check every redistributable `.kjkmod` archive for copied stock room
///    files using the already-mounted in-memory archive bytes (zero disk
///    re-read / TOCTOU window).
/// 3. Record any enabled unsyncable simulation layers (`tsl_patch`, plain
///    `mod_folder` without `mod.toml`, or `rules_override`) in
///    `required_sim_mods` and `skipped` so `covers_all_required()` never
///    falsely succeeds when unsyncable simulation overlays are active.
pub fn build_host_sync_plan(profile: &LoadedProfile, discovery: &Discovery) -> HostSyncPlan {
    let stock_index = StockRoomIndex::open(profile.profile.game, discovery)
        .ok()
        .flatten();
    let refined_owned;
    let effective = if let Some(ref stock) = stock_index {
        match profile.with_install_classification(&BTreeMap::new(), stock.stock_txi()) {
            Ok(refined) => {
                refined_owned = refined;
                &refined_owned
            }
            Err(_) => profile,
        }
    } else {
        profile
    };
    let stock_txi = stock_index.as_ref().map(StockRoomIndex::stock_txi);

    let mut catalog = SyncCatalog::new();
    let mut required_sim_mods = Vec::with_capacity(effective.sim_mod_indices.len());
    let mut skipped = Vec::new();

    for &(_sim_idx, pos) in &effective.sim_mod_indices {
        let solved = &effective.solved_mods[pos];
        let mod_id = solved.manifest.id.clone();
        required_sim_mods.push(mod_id.clone());

        let source = match effective.sources.get(&solved.root) {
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
        // Serve the exact in-memory bytes mounted when `LoadedProfile` opened
        // and verified this archive (prevents TOCTOU and SIG1 strip/swap).
        let bytes = mounted_archive.raw_bytes().to_vec();
        if let Err(reason) =
            register_archive_with_stock(&mut catalog, bytes, discovery, stock_index.as_ref())
        {
            skipped.push(SkippedSyncMod { mod_id, reason });
        }
    }

    // Account for active unsyncable simulation layers so `covers_all_required()`
    // never offers a partial mod set when the host also relies on `tsl_patch`,
    // plain `mod_folder` (no `mod.toml`), or profile-level `rules_override`.
    for layer in &effective.profile.layers {
        if !layer.enabled {
            continue;
        }
        match layer.kind {
            LayerKind::TslPatch => {
                let marker = format!("tsl_patch:{}", layer.name);
                required_sim_mods.push(marker.clone());
                skipped.push(SkippedSyncMod {
                    mod_id: marker,
                    reason: HostSyncSkipReason::UnsyncableLayer { kind: "tsl_patch" },
                });
            }
            LayerKind::ModFolder => {
                let Some(rel) = &layer.path else {
                    continue;
                };
                let folder = if rel.is_relative() {
                    effective.base_dir.join(rel)
                } else {
                    rel.clone()
                };
                if folder.join("mod.toml").is_file() {
                    continue;
                }
                if plain_folder_affects_sim(effective.profile.game, &folder, stock_txi) {
                    let marker = format!("plain_mod_folder:{}", layer.name);
                    required_sim_mods.push(marker.clone());
                    skipped.push(SkippedSyncMod {
                        mod_id: marker,
                        reason: HostSyncSkipReason::UnsyncableLayer {
                            kind: "plain_mod_folder",
                        },
                    });
                }
            }
            _ => {}
        }
    }
    if effective.profile.rules_override.is_some() {
        let marker = "rules_override".to_string();
        required_sim_mods.push(marker.clone());
        skipped.push(SkippedSyncMod {
            mod_id: marker,
            reason: HostSyncSkipReason::UnsyncableLayer {
                kind: "rules_override",
            },
        });
    }

    HostSyncPlan {
        catalog,
        required_sim_mods,
        skipped,
    }
}

fn plain_folder_affects_sim(game: Game, folder: &Path, stock_txi: Option<&StockTxiLookup>) -> bool {
    let rules_dir = folder.join("rules");
    if rules_dir.is_dir()
        && std::fs::read_dir(&rules_dir).ok().is_some_and(|rd| {
            rd.flatten().any(|entry| {
                entry.path().is_file()
                    && entry
                        .path()
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
            })
        })
    {
        return true;
    }
    let Ok(index) = vfs::DirIndex::of_mod_folder(folder) else {
        return true;
    };
    if index
        .iter()
        .any(|(rel, _)| vfs::sim_entry(game, rel) == Some(vfs::SimEntry::ModData))
    {
        return true;
    }
    vfs::profile::dir_sim_file_impact_with_stock(game, folder, Some(&index), stock_txi)
        .map_or(true, |(has_sim, _)| has_sim)
}

fn read_layer_mod_id(layer: &ProfileLayer, base_dir: Option<&Path>) -> Option<String> {
    let raw = layer.path.as_ref()?;
    let path = match base_dir {
        Some(base) if raw.is_relative() => base.join(raw),
        _ => raw.clone(),
    };
    match layer.kind {
        LayerKind::KjkMod => {
            let archive = KjkmArchive::open(&path).ok()?;
            let bytes = archive.read_entry_bounded("mod.toml", 1024 * 1024).ok()?;
            let text = std::str::from_utf8(&bytes).ok()?;
            let manifest = record::ModManifest::from_toml(text).ok()?;
            Some(manifest.id.to_ascii_lowercase())
        }
        LayerKind::ModFolder => {
            let manifest = record::ModManifest::from_file(&path.join("mod.toml")).ok()?;
            Some(manifest.id.to_ascii_lowercase())
        }
        _ => None,
    }
}

fn read_archive_mod_id(path: &Path) -> Option<String> {
    let archive = KjkmArchive::open(path).ok()?;
    let bytes = archive.read_entry_bounded("mod.toml", 1024 * 1024).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    let manifest = record::ModManifest::from_toml(text).ok()?;
    Some(manifest.id.to_ascii_lowercase())
}

/// Builds a guest [`Profile`] mounting `synced_archives` directly as enabled
/// [`LayerKind::KjkMod`] layers (without unpacking them to disk).
///
/// If `base` is `Some(existing)` and matches `game`, its non-conflicting
/// layers are preserved; any existing layer with the same path (even if
/// previously disabled) or the same `mod_id` (such as an older version or loose
/// folder of a synced mod) is superseded so `record::solve_order` never fails
/// with duplicate mod IDs. If `existing.game != game`, starts from a clean
/// `game` profile with a base `LayerKind::Install` layer.
pub fn profile_with_synced_archives(
    base: Option<&Profile>,
    game: Game,
    synced_archives: &[PathBuf],
) -> Profile {
    let mut profile = match base {
        Some(existing) if existing.game == game => existing.clone(),
        _ => Profile {
            schema_version: Profile::SCHEMA_VERSION,
            name: "synced-coop".to_string(),
            game,
            layers: vec![ProfileLayer {
                name: "base".to_string(),
                kind: LayerKind::Install,
                path: None,
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            }],
            rules_override: None,
            foundation: Default::default(),
            manager: Default::default(),
        },
    };
    for path in synced_archives {
        let synced_mod_id = read_archive_mod_id(path);
        profile.layers.retain(|layer| {
            if layer.path.as_deref() == Some(path.as_path()) {
                return false;
            }
            if let Some(ref target_id) = synced_mod_id
                && matches!(layer.kind, LayerKind::KjkMod | LayerKind::ModFolder)
                && read_layer_mod_id(layer, None).as_deref() == Some(target_id.as_str())
            {
                return false;
            }
            true
        });
        let name = synced_mod_id.unwrap_or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("synced-mod")
                .to_string()
        });
        profile.layers.push(ProfileLayer {
            kind: LayerKind::KjkMod,
            name,
            path: Some(Path::to_path_buf(path)),
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        });
    }
    profile
}
