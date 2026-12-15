//! Scoped virtual mod-profile staging and read-only install purity checks.
//!
//! Profiles live in TOML (`profiles/<name>.toml`), order virtual layers
//! (`Install`, `Override`, `Workshop`, `MovieDuels`, `ModFolder`) lowest-to-highest
//! precedence, and never mutate game installs. All state lives on [`Profile`] and
//! [`ProfileMount`] instances with zero process-wide singletons.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use toml_edit::{DocumentMut, Table};

use crate::{DirIndex, Game};

/// Kind of layer in a [`Profile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayerKind {
    /// Base game install archives (`chitin.key`, RIMs, ERFs).
    Install,
    /// Stock/direct install `override/` directory.
    Override,
    /// Steam Workshop mod directories.
    Workshop,
    /// Movie Duels mod archive / directory.
    MovieDuels,
    /// Virtual staged mod folder layered over base install & Workshop.
    ModFolder,
    /// Declarative TSLPatcher mod folder materialized virtually into `store::Store`.
    TslPatch,
    /// Canonical `KJKM` v1 `.kjkmod` archive mounted directly with zero extraction (PR 4.4).
    KjkMod,
}

impl LayerKind {
    /// Canonical TOML string key for this layer kind.
    pub fn as_str(self) -> &'static str {
        match self {
            LayerKind::Install => "install",
            LayerKind::Override => "override",
            LayerKind::Workshop => "workshop",
            LayerKind::MovieDuels => "movie_duels",
            LayerKind::ModFolder => "mod_folder",
            LayerKind::TslPatch => "tsl_patch",
            LayerKind::KjkMod => "kjkmod",
        }
    }

    /// Parses a layer kind from a profile TOML string.
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "install" => Ok(LayerKind::Install),
            "override" => Ok(LayerKind::Override),
            "workshop" => Ok(LayerKind::Workshop),
            "movie_duels" | "movie-duels" | "movieduels" => Ok(LayerKind::MovieDuels),
            "mod_folder" | "mod-folder" | "modfolder" => Ok(LayerKind::ModFolder),
            "tsl_patch" | "tsl-patch" | "tslpatch" | "tslpatcher" => Ok(LayerKind::TslPatch),
            "kjkmod" | "kjk_mod" | "kjk-mod" => Ok(LayerKind::KjkMod),
            other => Err(format!("unknown layer kind: {other:?}")),
        }
    }
}

/// One ordered entry in a [`Profile`]. Earlier entries are lower precedence;
/// later enabled entries win resource lookups on collision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileLayer {
    pub name: String,
    pub kind: LayerKind,
    /// Path to a virtual mod folder / archive (required for `ModFolder` and `TslPatch`).
    pub path: Option<PathBuf>,
    /// Optional `namespaces.ini` selection name for `TslPatch` layers.
    pub namespace: Option<String>,
    pub enabled: bool,
}

/// One `[[power]]` entry of a Tier-1 mod's `powers/*.toml` file: the
/// `spells.2da` row labelled `row` casts as the engine's power shape named
/// `shape`, at `level` (1 to 3). The `record` crate reads these files, and
/// the level's script library turns the labels into row numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PowerShape {
    pub row: String,
    pub shape: String,
    pub level: u8,
    /// The id of the mod that declares it.
    pub by: String,
}

/// One `[[style]]` entry of a Tier-1 mod's `styles/*.toml` file: a
/// lightsaber style `id` that varies the base style `base` (`fast`,
/// `medium`, `strong`, `dual` or `staff`). Its characters stand in a copy of
/// the stance set `skeleton`. Each multiplier is in thousandths of the base
/// style's number. `player`, `templates` and `tags` name the characters who
/// take it, as a row of `data/duel_stances.toml` does. The `record` crate
/// reads these files.
/// A lightsaber style declared by a mod (`styles/*.toml`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaberStyle {
    pub id: String,
    pub base: String,
    pub skeleton: String,
    pub damage_permille: u32,
    pub swing_time_permille: u32,
    pub block_cost_permille: u32,
    pub player: bool,
    pub templates: Vec<String>,
    pub tags: Vec<String>,
    /// Optional `feat.2da` labels (rank 1..=3) that unlock this style directly
    /// as a selectable melee feat line (works with or without Movie Duels).
    pub unlock_feats: Vec<String>,
    /// Optional HUD display name override.
    pub display_name: Option<String>,
    /// Optional HUD badge RGB color override (0..=255 per channel).
    pub hud_color: Option<[u8; 3]>,
    /// The id of the mod that declares it.
    pub by: String,
    /// The position of that mod in the profile's load order. It orders the
    /// style among the mods' hooks (`sim::hooks::HookKey::mod_index`).
    pub load_index: u32,
}

/// Serializable mod-staging profile (`profiles/<name>.toml`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub schema_version: u32,
    pub name: String,
    pub game: Game,
    pub layers: Vec<ProfileLayer>,
    /// Optional path to a runtime `RuleBook` TOML overlay.
    pub rules_override: Option<PathBuf>,
}

impl Profile {
    /// Supported `profile.toml` schema version for Phase 0+.
    pub const SCHEMA_VERSION: u32 = 1;

    /// Parses a [`Profile`] from TOML text.
    pub fn from_toml(toml_src: &str) -> Result<Self, String> {
        let doc: DocumentMut = toml_src
            .parse()
            .map_err(|err| format!("invalid profile TOML: {err}"))?;

        let schema_version = match doc.get("schema_version") {
            None => Self::SCHEMA_VERSION,
            Some(item) => {
                let raw = item.as_integer().ok_or_else(|| {
                    "profile field `schema_version` must be an integer".to_string()
                })?;
                let parsed = u32::try_from(raw)
                    .map_err(|_| format!("profile `schema_version` out of range: {raw}"))?;
                if parsed != Self::SCHEMA_VERSION {
                    return Err(format!(
                        "unsupported profile `schema_version` {parsed} (expected {})",
                        Self::SCHEMA_VERSION
                    ));
                }
                parsed
            }
        };

        let name = doc
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "profile missing non-empty string field `name`".to_string())?
            .to_string();

        let game_raw = doc
            .get("game")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "profile missing string field `game`".to_string())?;
        let game = Game::from_key(game_raw)
            .ok_or_else(|| format!("profile has unknown game key: {game_raw:?}"))?;

        let rules_override = match doc.get("rules_override") {
            None => None,
            Some(item) => {
                let s = item
                    .as_str()
                    .ok_or_else(|| "profile `rules_override` must be a string".to_string())?;
                Some(PathBuf::from(s))
            }
        };

        let mut layers = Vec::new();
        if let Some(item) = doc.get("layers") {
            let table_array = item.as_array_of_tables().ok_or_else(|| {
                "profile `layers` must be an array of tables (`[[layers]]`)".to_string()
            })?;
            for (idx, tbl) in table_array.iter().enumerate() {
                layers.push(parse_layer(idx, tbl)?);
            }
        }

        Ok(Profile {
            schema_version,
            name,
            game,
            layers,
            rules_override,
        })
    }

    /// Reads and parses a [`Profile`] from disk without mutating anything.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|err| format!("failed reading profile {}: {err}", path.display()))?;
        Self::from_toml(&text)
    }

    /// Serializes this [`Profile`] to TOML text.
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("schema_version = {}\n", self.schema_version));
        out.push_str("name = ");
        push_toml_string(&mut out, &self.name);
        out.push('\n');
        out.push_str("game = ");
        push_toml_string(&mut out, self.game.key());
        out.push('\n');
        if let Some(ref rules_path) = self.rules_override {
            out.push_str("rules_override = ");
            push_toml_string(&mut out, rules_path.to_string_lossy().as_ref());
            out.push('\n');
        }
        for layer in &self.layers {
            out.push_str("\n[[layers]]\n");
            out.push_str("name = ");
            push_toml_string(&mut out, &layer.name);
            out.push('\n');
            out.push_str("kind = ");
            push_toml_string(&mut out, layer.kind.as_str());
            out.push('\n');
            if let Some(ref path) = layer.path {
                out.push_str("path = ");
                push_toml_string(&mut out, path.to_string_lossy().as_ref());
                out.push('\n');
            }
            if let Some(ref namespace) = layer.namespace {
                out.push_str("namespace = ");
                push_toml_string(&mut out, namespace);
                out.push('\n');
            }
            out.push_str("enabled = ");
            out.push_str(if layer.enabled { "true\n" } else { "false\n" });
        }
        out
    }

    /// Deterministic BLAKE3 digest of this profile's canonical TOML representation.
    pub fn digest(&self) -> [u8; 32] {
        *blake3::hash(self.to_toml().as_bytes()).as_bytes()
    }

    /// Whether this profile enables the last layer matching `kind` (defaulting to `true` when absent).
    fn uses_layer(&self, kind: LayerKind) -> bool {
        self.layers
            .iter()
            .rfind(|layer| layer.kind == kind)
            .is_none_or(|layer| layer.enabled)
    }

    /// Whether this profile allows mounting the game install's `override/`.
    /// Defaults to `true` unless an explicit `override` layer is disabled.
    pub fn uses_override(&self) -> bool {
        self.uses_layer(LayerKind::Override)
    }

    /// Whether this profile allows mounting Steam Workshop items.
    /// Defaults to `true` unless an explicit `workshop` layer is disabled.
    pub fn uses_workshop(&self) -> bool {
        self.uses_layer(LayerKind::Workshop)
    }
}

fn parse_layer(index: usize, tbl: &Table) -> Result<ProfileLayer, String> {
    let name = tbl
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("profile layer #{index} missing non-empty string `name`"))?
        .to_string();

    let kind_raw = tbl
        .get("kind")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("profile layer {name:?} missing string `kind`"))?;
    let kind = LayerKind::parse(kind_raw)?;

    let enabled = match tbl.get("enabled") {
        None => true,
        Some(item) => item
            .as_bool()
            .ok_or_else(|| format!("profile layer {name:?} `enabled` must be a boolean"))?,
    };

    let path = match tbl.get("path") {
        None => None,
        Some(item) => {
            let s = item
                .as_str()
                .ok_or_else(|| format!("profile layer {name:?} `path` must be a string"))?;
            Some(PathBuf::from(s))
        }
    };

    let namespace = match tbl.get("namespace") {
        None => None,
        Some(item) => {
            let s = item
                .as_str()
                .ok_or_else(|| format!("profile layer {name:?} `namespace` must be a string"))?;
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
    };

    if matches!(
        kind,
        LayerKind::ModFolder | LayerKind::TslPatch | LayerKind::KjkMod
    ) && path.is_none()
    {
        return Err(format!(
            "profile layer {name:?} with kind `{}` requires a `path`",
            kind.as_str()
        ));
    }

    Ok(ProfileLayer {
        name,
        kind,
        path,
        namespace,
        enabled,
    })
}

/// Expected clean-install file digest manifest used by [`check_install_purity`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanManifest {
    pub game: Game,
    /// Lowercased `/`-separated relative paths mapped to expected 32-byte BLAKE3 digests.
    pub files: BTreeMap<String, [u8; 32]>,
    /// Lowercased `/`-separated relative prefixes where extra files flag an install
    /// as dirty (empty checks all extra non-manifest files under the install root).
    pub watched_prefixes: Vec<String>,
}

impl CleanManifest {
    /// Captures a [`CleanManifest`] directly from a clean install directory on disk.
    pub fn from_dir(
        game: Game,
        install_root: &Path,
        watched_prefixes: Vec<String>,
    ) -> io::Result<Self> {
        let index = DirIndex::build(install_root)?;
        let mut files = BTreeMap::new();
        for (rel, path) in index.iter() {
            if let Some(name) = rel.rsplit('/').next()
                && crate::system_file(name)
            {
                continue;
            }
            files.insert(rel.to_string(), blake3_file(path)?);
        }
        let watched_prefixes = watched_prefixes
            .into_iter()
            .map(|p| normalize_rel(&p))
            .collect();
        Ok(CleanManifest {
            game,
            files,
            watched_prefixes,
        })
    }

    /// Parses a [`CleanManifest`] from TOML text.
    pub fn from_toml(toml_src: &str) -> Result<Self, String> {
        let doc: DocumentMut = toml_src
            .parse()
            .map_err(|err| format!("invalid clean manifest TOML: {err}"))?;
        let game_raw = doc
            .get("game")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "clean manifest missing string `game`".to_string())?;
        let game = Game::from_key(game_raw)
            .ok_or_else(|| format!("clean manifest has unknown game key: {game_raw:?}"))?;

        let mut watched_prefixes = Vec::new();
        if let Some(item) = doc.get("watched_prefixes") {
            let arr = item
                .as_array()
                .ok_or_else(|| "clean manifest `watched_prefixes` must be an array".to_string())?;
            for elem in arr {
                let s = elem
                    .as_str()
                    .ok_or_else(|| "clean manifest prefix must be a string".to_string())?;
                watched_prefixes.push(normalize_rel(s));
            }
        }

        let mut files = BTreeMap::new();
        if let Some(item) = doc.get("files") {
            let tbl = item
                .as_table()
                .ok_or_else(|| "clean manifest `files` must be a table".to_string())?;
            for (rel, hex_item) in tbl {
                let hex = hex_item
                    .as_str()
                    .ok_or_else(|| format!("manifest digest for {rel:?} must be a hex string"))?;
                let hash = blake3::Hash::from_hex(hex)
                    .map_err(|err| format!("invalid BLAKE3 digest for {rel:?}: {err}"))?;
                files.insert(normalize_rel(rel), *hash.as_bytes());
            }
        }

        Ok(CleanManifest {
            game,
            files,
            watched_prefixes,
        })
    }

    /// Serializes this [`CleanManifest`] to TOML text.
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        out.push_str("game = ");
        push_toml_string(&mut out, self.game.key());
        out.push('\n');
        if !self.watched_prefixes.is_empty() {
            out.push_str("watched_prefixes = [");
            for (idx, prefix) in self.watched_prefixes.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                push_toml_string(&mut out, prefix);
            }
            out.push_str("]\n");
        }
        out.push_str("\n[files]\n");
        for (rel, bytes) in &self.files {
            let hex = blake3::Hash::from_bytes(*bytes).to_hex();
            push_toml_string(&mut out, rel);
            out.push_str(" = ");
            push_toml_string(&mut out, hex.as_str());
            out.push('\n');
        }
        out
    }
}

/// Purity classification of a game install on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallPurity {
    /// Every manifest file matches its BLAKE3 digest and no unexpected files are present.
    Clean,
    /// Existing files were modified/removed (`modified`) or unexpected files exist (`extra`).
    Dirty {
        modified: Vec<String>,
        extra: Vec<String>,
    },
    /// No manifest was available to verify the install against.
    Unknown,
}

impl InstallPurity {
    /// Whether the install matched cleanly without modifications or extra files.
    pub fn is_clean(&self) -> bool {
        matches!(self, InstallPurity::Clean)
    }

    /// Whether the install has detected modifications or extra files.
    pub fn is_dirty(&self) -> bool {
        matches!(self, InstallPurity::Dirty { .. })
    }
}

/// Computes the BLAKE3 digest of a single file using streaming reads.
pub fn blake3_file(path: &Path) -> io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(*hasher.finalize().as_bytes())
}

/// Checks an install directory read-only against an optional [`CleanManifest`].
pub fn check_install_purity(
    install_root: &Path,
    manifest: Option<&CleanManifest>,
) -> io::Result<InstallPurity> {
    let Some(manifest) = manifest else {
        return Ok(InstallPurity::Unknown);
    };
    let index = DirIndex::build(install_root)?;
    let mut modified = Vec::new();
    let mut extra = Vec::new();

    for (rel, expected_hash) in &manifest.files {
        match index.get(rel) {
            None => modified.push(rel.clone()),
            Some(disk_path) => {
                if blake3_file(disk_path)? != *expected_hash {
                    modified.push(rel.clone());
                }
            }
        }
    }

    for (rel, _) in index.iter() {
        if let Some(name) = rel.rsplit('/').next()
            && crate::system_file(name)
        {
            continue;
        }
        if !manifest.files.contains_key(rel) {
            let watched = manifest.watched_prefixes.is_empty()
                || manifest
                    .watched_prefixes
                    .iter()
                    .any(|prefix| rel.starts_with(prefix));
            if watched {
                extra.push(rel.to_string());
            }
        }
    }

    modified.sort();
    extra.sort();
    if modified.is_empty() && extra.is_empty() {
        Ok(InstallPurity::Clean)
    } else {
        Ok(InstallPurity::Dirty { modified, extra })
    }
}

/// One resolved, enabled layer held by [`ProfileMount`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountedLayer {
    pub name: String,
    pub kind: LayerKind,
    pub path: PathBuf,
    pub namespace: Option<String>,
    pub materialized_path: Option<PathBuf>,
    /// Directly mounted `KJKM` v1 archive for [`LayerKind::KjkMod`] (zero disk extraction).
    pub archive: Option<Arc<crate::kjkm::KjkmArchive>>,
}

/// One mod layer of a [`ProfileMount`]: a folder of loose files, or a
/// packed mod.
#[derive(Clone, Copy, Debug)]
pub enum MountedMod<'a> {
    Folder(&'a Path),
    Archive(&'a Arc<crate::kjkm::KjkmArchive>),
}

/// Scoped virtual mount state for a [`Profile`].
///
/// Holds ordered read-only layers and the detected [`InstallPurity`] of the
/// underlying base install without ever writing to the install directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileMount {
    pub profile: Profile,
    pub base_dir: Option<PathBuf>,
    pub active_layers: Vec<MountedLayer>,
    /// Materialized cache/generated virtual overlay roots attached above `ModFolder`
    /// layers (for example `LayerKind::TslPatch` outputs stored in `store::Store`).
    pub materialized_overlays: Vec<(String, PathBuf)>,
    pub purity: InstallPurity,
}

impl ProfileMount {
    /// Stages a [`Profile`] against `install_root` read-only, verifying enabled
    /// `ModFolder` and `TslPatch` directories exist on disk and checking install purity.
    pub fn stage(
        profile: Profile,
        base_dir: Option<&Path>,
        install_root: &Path,
        clean_manifest: Option<&CleanManifest>,
    ) -> io::Result<Self> {
        Self::stage_opened(
            profile,
            base_dir,
            install_root,
            clean_manifest,
            &BTreeMap::new(),
        )
    }

    /// Like [`Self::stage`], mounting the packed mods in `opened`, by their
    /// file's path, as they are. A packed mod that is not in `opened` is
    /// opened here.
    pub fn stage_opened(
        profile: Profile,
        base_dir: Option<&Path>,
        install_root: &Path,
        clean_manifest: Option<&CleanManifest>,
        opened: &BTreeMap<PathBuf, Arc<crate::kjkm::KjkmArchive>>,
    ) -> io::Result<Self> {
        if !install_root.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("install root does not exist: {}", install_root.display()),
            ));
        }

        let purity = check_install_purity(install_root, clean_manifest)?;
        let mut active_layers = Vec::new();

        for layer in &profile.layers {
            if !layer.enabled {
                continue;
            }
            let mut archive = None;
            let resolved = match layer.kind {
                LayerKind::Install | LayerKind::Override | LayerKind::Workshop => {
                    install_root.to_path_buf()
                }
                LayerKind::ModFolder | LayerKind::TslPatch => {
                    let raw = layer.path.as_ref().ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!(
                                "{} layer {:?} missing path",
                                layer.kind.as_str(),
                                layer.name
                            ),
                        )
                    })?;
                    let path = resolve_layer_path(base_dir, raw);
                    if !path.is_dir() {
                        return Err(io::Error::new(
                            io::ErrorKind::NotFound,
                            format!(
                                "virtual {} folder {:?} not found: {}",
                                layer.kind.as_str(),
                                layer.name,
                                path.display()
                            ),
                        ));
                    }
                    path
                }
                LayerKind::KjkMod => {
                    let raw = layer.path.as_ref().ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!("kjkmod layer {:?} missing path", layer.name),
                        )
                    })?;
                    let path = resolve_layer_path(base_dir, raw);
                    archive = Some(match opened.get(&path) {
                        Some(kept) => Arc::clone(kept),
                        None => Arc::new(crate::kjkm::KjkmArchive::open(&path).map_err(|err| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                format!(
                                    "opening kjkmod layer {:?} ({}): {err}",
                                    layer.name,
                                    path.display()
                                ),
                            )
                        })?),
                    });
                    path
                }
                LayerKind::MovieDuels => match &layer.path {
                    Some(raw) => resolve_layer_path(base_dir, raw),
                    None => install_root.to_path_buf(),
                },
            };
            active_layers.push(MountedLayer {
                name: layer.name.clone(),
                kind: layer.kind,
                path: resolved,
                namespace: layer.namespace.clone(),
                materialized_path: None,
                archive,
            });
        }

        Ok(ProfileMount {
            profile,
            base_dir: base_dir.map(Path::to_path_buf),
            active_layers,
            materialized_overlays: Vec::new(),
            purity,
        })
    }

    /// Returns enabled direct-mounted `KJKM` v1 archive layers `(name, archive)` in ascending precedence.
    pub fn kjkm_archives(&self) -> impl Iterator<Item = (&str, &Arc<crate::kjkm::KjkmArchive>)> {
        self.active_layers.iter().filter_map(|layer| {
            (layer.kind == LayerKind::KjkMod)
                .then(|| layer.archive.as_ref().map(|a| (layer.name.as_str(), a)))
                .flatten()
        })
    }

    /// Returns enabled virtual mod folder layers `(name, path)` in ascending precedence.
    pub fn mod_folders(&self) -> impl Iterator<Item = (&str, &Path)> {
        self.active_layers
            .iter()
            .filter(|layer| layer.kind == LayerKind::ModFolder)
            .map(|layer| (layer.name.as_str(), layer.path.as_path()))
    }

    /// Returns enabled virtual `TslPatch` layers `(name, path, namespace)` in ascending precedence.
    pub fn tsl_patches(&self) -> impl Iterator<Item = (&str, &Path, Option<&str>)> {
        self.active_layers
            .iter()
            .filter(|layer| layer.kind == LayerKind::TslPatch)
            .map(|layer| {
                (
                    layer.name.as_str(),
                    layer.path.as_path(),
                    layer.namespace.as_deref(),
                )
            })
    }

    /// Returns a prefix mount containing only the first `end` active layers
    /// (used to evaluate a `TslPatch` layer against strictly preceding layers).
    pub fn prefix_mount(&self, end: usize) -> ProfileMount {
        let active_layers = self.active_layers[..end].to_vec();
        let materialized_overlays = active_layers
            .iter()
            .filter_map(|layer| {
                (layer.kind == LayerKind::TslPatch)
                    .then(|| {
                        layer
                            .materialized_path
                            .as_ref()
                            .map(|path| (layer.name.clone(), path.clone()))
                    })
                    .flatten()
            })
            .collect();
        ProfileMount {
            profile: self.profile.clone(),
            base_dir: self.base_dir.clone(),
            active_layers,
            materialized_overlays,
            purity: self.purity.clone(),
        }
    }

    /// Attaches a materialized virtual overlay directory to the `TslPatch` layer
    /// at `active_idx` in `active_layers`, preserving exact profile layer ordering.
    pub fn attach_tsl_patch_overlay(&mut self, active_idx: usize, path: PathBuf) {
        let layer = &mut self.active_layers[active_idx];
        layer.materialized_path = Some(path.clone());
        self.materialized_overlays.push((layer.name.clone(), path));
    }

    /// Attaches a materialized virtual overlay directory (such as cached `patcher` output)
    /// to the matching unmaterialized `TslPatch` layer without writing to the base game install.
    pub fn with_materialized_overlay(&mut self, name: impl Into<String>, path: PathBuf) {
        let name = name.into();
        let target_idx = self
            .active_layers
            .iter()
            .position(|l| {
                l.kind == LayerKind::TslPatch && l.materialized_path.is_none() && l.name == name
            })
            .or_else(|| {
                self.active_layers
                    .iter()
                    .position(|l| l.kind == LayerKind::TslPatch && l.materialized_path.is_none())
            });
        if let Some(idx) = target_idx {
            self.active_layers[idx].materialized_path = Some(path.clone());
        }
        self.materialized_overlays.push((name, path));
    }

    /// Every mod layer in ascending profile precedence: `ModFolder` layers,
    /// materialized `TslPatch` layers and packed mods (`KjkMod`).
    pub fn mod_layers(&self) -> impl Iterator<Item = (&str, MountedMod<'_>)> {
        self.active_layers.iter().filter_map(|layer| {
            let name = layer.name.as_str();
            match layer.kind {
                LayerKind::ModFolder => Some((name, MountedMod::Folder(layer.path.as_path()))),
                LayerKind::TslPatch => layer
                    .materialized_path
                    .as_deref()
                    .map(|path| (name, MountedMod::Folder(path))),
                LayerKind::KjkMod => layer
                    .archive
                    .as_ref()
                    .map(|archive| (name, MountedMod::Archive(archive))),
                _ => None,
            }
        })
    }

    /// Returns all active virtual overlay directories (`ModFolder` layers and
    /// materialized `TslPatch` layers) in ascending profile precedence.
    pub fn overlay_dirs(&self) -> impl Iterator<Item = (&str, &Path)> {
        self.active_layers
            .iter()
            .filter_map(|layer| match layer.kind {
                LayerKind::ModFolder => Some((layer.name.as_str(), layer.path.as_path())),
                LayerKind::TslPatch => layer
                    .materialized_path
                    .as_deref()
                    .map(|path| (layer.name.as_str(), path)),
                _ => None,
            })
    }

    /// Deterministic BLAKE3 digest of all active virtual world overlays (`override`
    /// / `workshop` toggles, enabled `ModFolder` files, materialized virtual overlays
    /// and packed mods, together in ascending precedence).
    ///
    /// Returns `Ok(None)` when the profile is equivalent to an unprofiled stock mount
    /// (`uses_override() && uses_workshop() && no overlay_dirs`), so stock-equivalent
    /// profiles remain wire-compatible with unprofiled sessions.
    pub fn content_digest(&self) -> io::Result<Option<[u8; 32]>> {
        self.content_digest_with(&BTreeMap::new())
    }

    /// Like [`Self::content_digest`], reusing any prebuilt [`DirIndex`] entries
    /// keyed by overlay directory path to avoid redundant directory scans.
    pub fn content_digest_with(
        &self,
        built: &BTreeMap<PathBuf, Arc<DirIndex>>,
    ) -> io::Result<Option<[u8; 32]>> {
        let uses_override = self.profile.uses_override();
        let uses_workshop = self.profile.uses_workshop();
        let mod_layers: Vec<(&str, MountedMod<'_>)> = self.mod_layers().collect();
        if uses_override && uses_workshop && mod_layers.is_empty() {
            return Ok(None);
        }

        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-profile-world-v1\0");
        hasher.update(&[u8::from(uses_override), u8::from(uses_workshop)]);
        // The layers in the profile's load order. Each kind counts its own
        // layers, so a profile of only folders or only packed mods hashes
        // the same bytes as when folders and packed mods were hashed in two
        // separate passes.
        let (mut folders, mut archives) = (0u32, 0u32);
        for (_, layer) in &mod_layers {
            match layer {
                MountedMod::Folder(dir) => {
                    hasher.update(b"layer\0");
                    hasher.update(&folders.to_le_bytes());
                    folders += 1;
                    let owned_index;
                    let index = if let Some(cached) = built.get(*dir) {
                        cached.as_ref()
                    } else {
                        owned_index = DirIndex::of_mod_folder(dir)?;
                        &owned_index
                    };
                    // A cached index may come from a plain walk, so the files
                    // that are not part of the mod are left out here too.
                    for (rel, disk_path) in index.iter() {
                        if crate::not_part_of_mod(rel) {
                            continue;
                        }
                        hasher.update(&(rel.len() as u64).to_le_bytes());
                        hasher.update(rel.as_bytes());
                        hasher.update(&blake3_file(disk_path)?);
                    }
                }
                MountedMod::Archive(archive) => {
                    hasher.update(b"kjkmod\0");
                    hasher.update(&archives.to_le_bytes());
                    archives += 1;
                    hasher.update(&archive.mod_digest());
                }
            }
        }
        Ok(Some(*hasher.finalize().as_bytes()))
    }

    /// Simulation-only BLAKE3 digest of all active virtual world overlays,
    /// using conservative additive TXI checks when no install stock lookup is
    /// provided. Prefer [`Self::sim_content_digest_with_stock`] when an install
    /// is open.
    pub fn sim_content_digest_with(
        &self,
        built: &BTreeMap<PathBuf, Arc<DirIndex>>,
    ) -> io::Result<(Option<[u8; 32]>, OverlayTxiImpact)> {
        self.sim_content_digest_with_stock(built, None)
    }

    /// Simulation-only BLAKE3 digest of all active virtual world overlays:
    /// - Loose sim-affecting files in `override/` and mod root are hashed
    ///   last-wins by `(resref, restype)`.
    /// - Single-copy module archives (`modules/*.rim`, `modules/*_s.rim`) are
    ///   hashed last-wins by relative path.
    /// - Stacked module archives (`modules/*.mod`, `modules/*_dlg.erf`, and
    ///   other non-`.rim` sim module files) plus `lips/*.mod` archives whose
    ///   ERF resource table contains any sim-affecting `ResType` are hashed in
    ///   load order across every overlay copy.
    /// - Texture `.txi`/`.tpc` stems are hashed as `(stem, effective_additive)`
    ///   only when their effective additive flag differs from `stock` (or
    ///   conservatively when `stock` is `None`).
    ///
    /// Returns `Ok((None, impact))` when the profile uses stock
    /// `override`/`workshop` toggles and contributes zero sim-affecting overlay
    /// resources and zero additive-TXI diffs against stock.
    pub fn sim_content_digest_with_stock(
        &self,
        built: &BTreeMap<PathBuf, Arc<DirIndex>>,
        stock: Option<&crate::resolver::StockTxiLookup>,
    ) -> io::Result<(Option<[u8; 32]>, OverlayTxiImpact)> {
        let uses_override = self.profile.uses_override();
        let uses_workshop = self.profile.uses_workshop();
        // Folders and packed mods in load order, each file by `sim_entry`.
        let mut collected = CollectedSimOverlays::default();
        for (_, layer) in self.mod_layers() {
            match layer {
                MountedMod::Folder(dir) => {
                    let owned_index;
                    let index = if let Some(cached) = built.get(dir) {
                        cached.as_ref()
                    } else {
                        owned_index = DirIndex::of_mod_folder(dir)?;
                        &owned_index
                    };
                    collect_sim_overlay_files(
                        self.profile.game,
                        folder_rows(index),
                        &mut collected,
                    )?;
                }
                MountedMod::Archive(archive) => {
                    collect_sim_overlay_files(
                        self.profile.game,
                        archive_rows(archive),
                        &mut collected,
                    )?;
                }
            }
        }

        let diffs =
            crate::resolver::diff_additive_txi(&collected.txi_flags, &collected.tpc_flags, stock);
        let impact = OverlayTxiImpact {
            txi_flags: collected.txi_flags,
            tpc_flags: collected.tpc_flags,
            diffs,
        };

        if uses_override
            && uses_workshop
            && collected.resolved_override.is_empty()
            && collected.resolved_rim_modules.is_empty()
            && collected.stacked_modules.is_empty()
            && impact.diffs.is_empty()
        {
            return Ok((None, impact));
        }

        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-profile-sim-world-v3\0");
        hasher.update(&[u8::from(uses_override), u8::from(uses_workshop)]);
        hasher.update(b"override\0");
        for ((resref, restype), file) in &collected.resolved_override {
            hasher.update(&(resref.len() as u64).to_le_bytes());
            hasher.update(resref.as_bytes());
            hasher.update(&restype.0.to_le_bytes());
            hasher.update(&file.digest()?);
        }
        hasher.update(b"rim_modules\0");
        for (rel, file) in &collected.resolved_rim_modules {
            hasher.update(&(rel.len() as u64).to_le_bytes());
            hasher.update(rel.as_bytes());
            hasher.update(&file.digest()?);
        }
        hasher.update(b"stacked_modules\0");
        for (rel, files) in &collected.stacked_modules {
            hasher.update(&(rel.len() as u64).to_le_bytes());
            hasher.update(rel.as_bytes());
            hasher.update(&(files.len() as u64).to_le_bytes());
            for file in files {
                hasher.update(&file.digest()?);
            }
        }
        hasher.update(b"additive_txi\0");
        for (stem, &effective) in &impact.diffs {
            hasher.update(&(stem.len() as u64).to_le_bytes());
            hasher.update(stem.as_bytes());
            hasher.update(&[u8::from(effective)]);
        }
        Ok((Some(*hasher.finalize().as_bytes()), impact))
    }
}

/// Winning loose `.txi` and embedded `.tpc` additive flags collected across
/// active virtual profile overlays, together with the `(stem, effective_additive)`
/// diffs against the stock layers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverlayTxiImpact {
    pub txi_flags: BTreeMap<String, bool>,
    pub tpc_flags: BTreeMap<String, bool>,
    pub diffs: BTreeMap<String, bool>,
}

#[derive(Default)]
struct CollectedSimOverlays {
    resolved_override: BTreeMap<(String, fmt_odyssey::ResType), SimFile>,
    resolved_rim_modules: BTreeMap<String, SimFile>,
    stacked_modules: BTreeMap<String, Vec<SimFile>>,
    txi_flags: BTreeMap<String, bool>,
    tpc_flags: BTreeMap<String, bool>,
}

impl CollectedSimOverlays {
    /// Whether any file was collected that changes the simulation, and the
    /// texture files whose additive blending differs from `stock`.
    fn impact(
        &self,
        stock: Option<&crate::resolver::StockTxiLookup>,
    ) -> (bool, BTreeMap<String, bool>) {
        let diffs = crate::resolver::diff_additive_txi(&self.txi_flags, &self.tpc_flags, stock);
        let has_sim = !self.resolved_override.is_empty()
            || !self.resolved_rim_modules.is_empty()
            || !self.stacked_modules.is_empty()
            || !diffs.is_empty();
        (has_sim, diffs)
    }
}

/// A file of a mod that can change the simulation, on disk in a mod folder
/// or as an entry of a packed mod.
#[derive(Clone, Debug)]
enum SimFile {
    Disk(PathBuf),
    Entry(Arc<crate::kjkm::KjkmArchive>, String),
}

impl SimFile {
    /// The BLAKE3 hash of the file's bytes. A packed entry's hash is the one
    /// its archive records, which is the hash of the same bytes, so a file
    /// hashes the same in a folder and in an archive.
    fn digest(&self) -> io::Result<[u8; 32]> {
        match self {
            SimFile::Disk(path) => blake3_file(path),
            SimFile::Entry(archive, path) => archive
                .entry(path)
                .map(|entry| entry.file_blake3)
                .ok_or_else(|| io::Error::other(format!("{path} is not in the archive"))),
        }
    }

    /// The bytes of a packed entry, at most the archive's limit for one
    /// entry.
    fn entry_bytes(archive: &crate::kjkm::KjkmArchive, path: &str) -> io::Result<Vec<u8>> {
        archive
            .read_entry_bounded(path, crate::kjkm::MAX_ENTRY_UNCOMPRESSED as u64)
            .map_err(|error| io::Error::other(format!("{path}: {error:?}")))
    }

    /// Whether the texture file sets `blending additive`.
    fn sets_additive_blending(
        &self,
        restype: fmt_odyssey::ResType,
        size: u64,
        modified: Option<u128>,
    ) -> io::Result<bool> {
        match self {
            SimFile::Disk(path) => {
                crate::resolver::cached_path_sets_additive_blending(restype, path, size, modified)
            }
            SimFile::Entry(archive, path) => Ok(fmt_odyssey::texture::file_sets_additive_blending(
                restype,
                &Self::entry_bytes(archive, path)?,
            )),
        }
    }

    /// Whether the lips archive holds a resource of a simulation type, or
    /// cannot be read cleanly.
    fn lips_have_sim_resources(&self) -> bool {
        match self {
            SimFile::Disk(path) => erf_has_sim_resources(path),
            SimFile::Entry(archive, path) => Self::entry_bytes(archive, path)
                .map_or(true, |bytes| erf_bytes_have_sim_resources(&bytes)),
        }
    }
}

/// One file of a mod layer for [`collect_sim_overlay_files`]: its path
/// inside the mod, the file, its size and its modification time when known.
type SimRow<'a> = (&'a str, SimFile, u64, Option<u128>);

fn folder_rows(index: &DirIndex) -> impl Iterator<Item = SimRow<'_>> {
    index
        .iter_with_meta()
        .map(|(rel, path, size, modified)| (rel, SimFile::Disk(path.to_path_buf()), size, modified))
}

fn archive_rows(archive: &Arc<crate::kjkm::KjkmArchive>) -> impl Iterator<Item = SimRow<'_>> {
    archive.entries().iter().map(|entry| {
        (
            entry.path.as_str(),
            SimFile::Entry(archive.clone(), entry.path.clone()),
            u64::from(entry.uncompressed_len),
            None,
        )
    })
}

/// Checks whether a single mod or materialized overlay directory contains any
/// simulation-affecting resource files (in mod root, `override/`, `modules/`,
/// or `lips/*.mod` with sim-affecting entries) or any `.txi`/`.tpc` texture
/// setting `blending additive` (conservatively, with no install stock lookup).
pub fn dir_sim_file_impact(game: Game, dir: &Path) -> io::Result<(bool, BTreeMap<String, bool>)> {
    dir_sim_file_impact_with_stock(game, dir, None, None)
}

/// Like [`dir_sim_file_impact`], reusing `cached_index` when already built and
/// comparing `.txi`/`.tpc` additive flags against `stock` when an install is open.
pub fn dir_sim_file_impact_with_stock(
    game: Game,
    dir: &Path,
    cached_index: Option<&DirIndex>,
    stock: Option<&crate::resolver::StockTxiLookup>,
) -> io::Result<(bool, BTreeMap<String, bool>)> {
    if !dir.is_dir() {
        return Ok((false, BTreeMap::new()));
    }
    let owned_index;
    let index = match cached_index {
        Some(idx) => idx,
        None => {
            owned_index = DirIndex::of_mod_folder(dir)?;
            &owned_index
        }
    };
    let mut collected = CollectedSimOverlays::default();
    collect_sim_overlay_files(game, folder_rows(index), &mut collected)?;
    Ok(collected.impact(stock))
}

/// Like [`dir_sim_file_impact_with_stock`] for a packed mod. It counts the
/// same files as for the mod's folder.
pub fn archive_sim_file_impact_with_stock(
    game: Game,
    archive: &Arc<crate::kjkm::KjkmArchive>,
    stock: Option<&crate::resolver::StockTxiLookup>,
) -> io::Result<(bool, BTreeMap<String, bool>)> {
    let mut collected = CollectedSimOverlays::default();
    collect_sim_overlay_files(game, archive_rows(archive), &mut collected)?;
    Ok(collected.impact(stock))
}

/// Returns whether `dir` contains any `.txi` or `.tpc` files in `override/` or
/// the mod root (checked by file name only, without reading any file contents).
pub fn dir_has_txi_or_tpc(game: Game, dir: &Path) -> io::Result<bool> {
    if !dir.is_dir() {
        return Ok(false);
    }
    let index = DirIndex::of_mod_folder(dir)?;
    for (rel, _) in index.iter() {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        let in_scope = if let Some(rest) = rel.strip_prefix("override/") {
            crate::resolver::read_from_override(game, rest)
        } else {
            !rel.contains('/') && rel != "dialog.tlk" && crate::resolver::resource_file(rel)
        };
        if !in_scope {
            continue;
        }
        if let Some((_, ext)) = name.rsplit_once('.')
            && let Some(rt) = fmt_odyssey::ResType::from_extension(ext)
            && matches!(rt, fmt_odyssey::ResType::TXI | fmt_odyssey::ResType::TPC)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Maximum ERF header + key/resource table size inspected before falling back
/// to treating an archive as sim-affecting (64 MiB).
const MAX_ERF_TABLE_BYTES: usize = 64 * 1024 * 1024;

/// Inspects only the ERF header and key/resource tables of a `lips/*.mod`
/// archive, returning `true` if any entry has a sim-affecting `ResType` or if
/// the archive cannot be parsed cleanly (default-strict).
pub fn erf_has_sim_resources(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return true;
    };
    let mut header = [0u8; fmt_odyssey::erf::HEADER_LEN];
    if file.read_exact(&mut header).is_err() {
        return true;
    }
    let Ok(table_end) = fmt_odyssey::erf::Erf::table_end(&header) else {
        return true;
    };
    if table_end > MAX_ERF_TABLE_BYTES {
        return true;
    }
    let mut buf = vec![0u8; table_end];
    buf[..fmt_odyssey::erf::HEADER_LEN].copy_from_slice(&header);
    if table_end > fmt_odyssey::erf::HEADER_LEN
        && file
            .read_exact(&mut buf[fmt_odyssey::erf::HEADER_LEN..])
            .is_err()
    {
        return true;
    }
    erf_bytes_have_sim_resources(&buf)
}

/// Like [`erf_has_sim_resources`] for the bytes of a `lips/*.mod` archive.
fn erf_bytes_have_sim_resources(bytes: &[u8]) -> bool {
    let Some(header) = bytes.get(..fmt_odyssey::erf::HEADER_LEN) else {
        return true;
    };
    let Ok(table_end) = fmt_odyssey::erf::Erf::table_end(header) else {
        return true;
    };
    let Some(table) = bytes.get(..table_end) else {
        return true;
    };
    let Ok(erf) = fmt_odyssey::erf::Erf::parse(table) else {
        return true;
    };
    erf.entries
        .iter()
        .any(|entry| fmt_odyssey::is_sim_restype(entry.restype))
}

/// Collects the files of one mod layer that change the simulation, by
/// [`crate::sim_entry`], into `out`. A mod folder and a packed mod give the
/// same rows for the same files.
fn collect_sim_overlay_files<'a>(
    game: Game,
    rows: impl Iterator<Item = SimRow<'a>>,
    out: &mut CollectedSimOverlays,
) -> io::Result<()> {
    use crate::SimEntry;
    // Within a single overlay's `override/`, top-level files beat subfolders
    // and alphabetical first wins, matching `Resolver::folder`. Mod-root files
    // sit above `override/` within the same overlay (`Resolver::base_with_options`).
    let mut override_entries: Vec<(&str, fmt_odyssey::ResType, SimFile, u64, Option<u128>)> =
        Vec::new();
    let mut root_entries: Vec<(&str, fmt_odyssey::ResType, SimFile, u64, Option<u128>)> =
        Vec::new();

    for (rel, file, size, modified) in rows {
        match crate::sim_entry(game, rel) {
            Some(SimEntry::Override(restype)) => {
                let rest = &rel["override/".len()..];
                override_entries.push((rest, restype, file, size, modified));
            }
            Some(SimEntry::Root(restype)) => {
                root_entries.push((rel, restype, file, size, modified))
            }
            // `Resolver::with_module` picks one `.rim` / `_s.rim` copy (last overlay wins).
            Some(SimEntry::SingleModule) => {
                out.resolved_rim_modules.insert(rel.to_string(), file);
            }
            // `modules/*.mod` and `modules/*_dlg.erf` stack across overlays in load order.
            Some(SimEntry::StackedModule) => {
                out.stacked_modules
                    .entry(rel.to_string())
                    .or_default()
                    .push(file);
            }
            Some(SimEntry::Lips) if file.lips_have_sim_resources() => {
                out.stacked_modules
                    .entry(rel.to_string())
                    .or_default()
                    .push(file);
            }
            // The record readers hash their own data.
            Some(SimEntry::Lips | SimEntry::ModData) | None => {}
        }
    }

    override_entries.sort_by_key(|(rest, ..)| (rest.contains('/'), *rest));
    for entries in [override_entries, root_entries] {
        let mut layer = LayerSimSlot::default();
        for (rel, restype, file, size, modified) in entries {
            let name = rel.rsplit('/').next().unwrap_or(rel);
            let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
            layer.record(stem, restype, file, size, modified)?;
        }
        layer.merge_into(out);
    }
    Ok(())
}

#[derive(Default)]
struct LayerSimSlot {
    resolved_override: BTreeMap<(String, fmt_odyssey::ResType), SimFile>,
    txi_flags: BTreeMap<String, bool>,
    tpc_flags: BTreeMap<String, bool>,
}

impl LayerSimSlot {
    fn record(
        &mut self,
        stem: &str,
        restype: fmt_odyssey::ResType,
        file: SimFile,
        size: u64,
        modified: Option<u128>,
    ) -> io::Result<()> {
        if matches!(
            restype,
            fmt_odyssey::ResType::TXI | fmt_odyssey::ResType::TPC
        ) {
            let stem_lower = stem.to_ascii_lowercase();
            let target = match restype {
                fmt_odyssey::ResType::TXI => &mut self.txi_flags,
                fmt_odyssey::ResType::TPC => &mut self.tpc_flags,
                _ => unreachable!(),
            };
            if target.contains_key(&stem_lower) {
                return Ok(());
            }
            let additive = file.sets_additive_blending(restype, size, modified)?;
            target.insert(stem_lower, additive);
            return Ok(());
        }
        if fmt_odyssey::is_sim_restype(restype) {
            self.resolved_override
                .entry((stem.to_ascii_lowercase(), restype))
                .or_insert(file);
        }
        Ok(())
    }

    fn merge_into(self, out: &mut CollectedSimOverlays) {
        out.resolved_override.extend(self.resolved_override);
        out.txi_flags.extend(self.txi_flags);
        out.tpc_flags.extend(self.tpc_flags);
    }
}

/// A digest of the path, size and modification time of every file under
/// each of `folders`, each folder once, in path order. A file written again
/// in place changes it, and reading it opens no file. A folder reached
/// through a link is not entered.
pub fn folders_stamp<'a>(folders: impl IntoIterator<Item = &'a Path>) -> [u8; 32] {
    stamp_folders(folders, |_| false, false)
}

/// The content-hash stamp of mod folders (`installs::OPENED` cache). Each
/// file's BLAKE3 content hash is cached in memory by `(path, size, mtime)`
/// once its modification time is past the filesystem's racy window, so
/// unchanged files are not re-read while a file saved twice in quick
/// succession still produces a new stamp. It leaves out the files that are
/// not part of a mod ([`crate::not_part_of_mod`]), so a commit to a mod's
/// git repository or a change to its kjk Studio project leaves it the same.
pub fn mod_folders_stamp<'a>(folders: impl IntoIterator<Item = &'a Path>) -> [u8; 32] {
    stamp_folders(folders, crate::not_part_of_mod, true)
}

struct CachedModFileHash {
    size: u64,
    modified_ns: u128,
    cached_at: std::time::SystemTime,
    digest: [u8; 32],
}

static MOD_FILE_HASH_CACHE: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<PathBuf, CachedModFileHash>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

/// Minimum age before a `(size, mtime)` cache hit is trusted without
/// re-reading the file's bytes, guarding against two quick writes that land
/// on the same filesystem timestamp tick with equal length.
const RACY_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

fn cached_mod_file_digest(path: &Path, meta: &fs::Metadata) -> Option<[u8; 32]> {
    let size = meta.len();
    let modified = meta.modified().ok();
    let modified_ns = modified
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    let now = std::time::SystemTime::now();
    if let Some(mtime) = modified
        && now
            .duration_since(mtime)
            .is_ok_and(|age| age >= RACY_WINDOW)
        && let Ok(cache) = MOD_FILE_HASH_CACHE.lock()
        && let Some(entry) = cache.get(path)
        && entry.size == size
        && entry.modified_ns == modified_ns
        && entry
            .cached_at
            .duration_since(mtime)
            .is_ok_and(|age| age >= RACY_WINDOW)
    {
        return Some(entry.digest);
    }
    let digest = blake3_file(path).ok()?;
    if let Ok(mut cache) = MOD_FILE_HASH_CACHE.lock() {
        cache.insert(
            path.to_path_buf(),
            CachedModFileHash {
                size,
                modified_ns,
                cached_at: std::time::SystemTime::now(),
                digest,
            },
        );
    }
    Some(digest)
}

fn stamp_folders<'a>(
    folders: impl IntoIterator<Item = &'a Path>,
    skip: fn(&str) -> bool,
    hash_contents: bool,
) -> [u8; 32] {
    let folders: std::collections::BTreeSet<&Path> = folders.into_iter().collect();
    let mut hasher = blake3::Hasher::new();
    hasher.update(if hash_contents {
        b"kjk-mod-folders-stamp-v2\n"
    } else {
        b"kjk-folders-stamp-v1\n"
    });
    for folder in folders {
        hasher.update(folder.as_os_str().as_encoded_bytes());
        hasher.update(b"\n");
        stamp_folder(&mut hasher, folder, folder, skip, hash_contents);
    }
    *hasher.finalize().as_bytes()
}

/// Adds each file under `dir`, a folder inside `root`, to `hasher`, in name
/// order (`folders_stamp` / `mod_folders_stamp`). Leaves out each file and
/// folder whose path inside `root` `skip` refuses. A folder's path ends with
/// `/`.
fn stamp_folder(
    hasher: &mut blake3::Hasher,
    root: &Path,
    dir: &Path,
    skip: fn(&str) -> bool,
    hash_contents: bool,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        hasher.update(b"unreadable\n");
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Ok(link) = fs::symlink_metadata(&path) else {
            continue;
        };
        let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
        let rel = match link.is_dir() {
            true => format!("{rel}/"),
            false => rel.into_owned(),
        };
        if skip(&rel) {
            continue;
        }
        if link.is_dir() {
            stamp_folder(hasher, root, &path, skip, hash_contents);
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        hasher.update(path.as_os_str().as_encoded_bytes());
        if hash_contents {
            if let Some(digest) = cached_mod_file_digest(&path, &meta) {
                hasher.update(&digest);
            } else {
                hasher.update(b"unreadable-file\n");
            }
        } else {
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_nanos());
            hasher.update(&meta.len().to_le_bytes());
            hasher.update(&modified.to_le_bytes());
        }
    }
}

fn resolve_layer_path(base_dir: Option<&Path>, raw: &Path) -> PathBuf {
    if raw.is_absolute() {
        raw.to_path_buf()
    } else if let Some(base) = base_dir {
        base.join(raw)
    } else {
        raw.to_path_buf()
    }
}

fn normalize_rel(raw: &str) -> String {
    raw.replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

fn push_toml_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04X}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}
