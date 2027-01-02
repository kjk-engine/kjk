//! Tier-1 `mod.toml` v0.1 manifest schema and parser.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use toml_edit::{DocumentMut, Item, TableLike};
use vfs::Game;

/// The newest engine API contract version (`engine_api = "0.5"`, a mod's
/// own set of controls, `[controls]`).
pub const SUPPORTED_ENGINE_API: &str = "0.5";
/// All accepted `engine_api` versions. The game still loads `"0.1"` mods
/// (Phases 1 to 3), `"0.2"` mods (Phase 4), `"0.3"` mods (Phase 5) and
/// `"0.4"` mods (the level files of kjk Studio).
pub const SUPPORTED_ENGINE_APIS: &[&str] = &["0.1", "0.2", "0.3", "0.4", "0.5"];
/// The first engine API version that allows `[sim]` and `pause_policy`.
pub const SIM_REPLACE_ENGINE_API: &str = "0.3";
/// The first engine API version that allows the level folders (`areas/`,
/// `maps/`, `lighting/`, `bakes/` and `ja/`) and their four capabilities.
pub const LEVEL_DATA_ENGINE_API: &str = "0.4";
/// The first engine API version that allows `[controls]`, a mod's own set
/// of controls on the controller menu.
pub const CONTROLS_ENGINE_API: &str = "0.5";

/// An `engine_api` version as two numbers, so that versions compare as
/// numbers and never as text. `0.10` is newer than `0.4`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EngineApi {
    pub major: u32,
    pub minor: u32,
}

impl EngineApi {
    /// Reads `<major>.<minor>`, such as `0.4`.
    pub fn parse(text: &str) -> Option<EngineApi> {
        let (major, minor) = text.split_once('.')?;
        let number = |part: &str| {
            (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| part.parse().ok())
                .flatten()
        };
        Some(EngineApi {
            major: number(major)?,
            minor: number(minor)?,
        })
    }

    /// The version of a constant of this module, such as
    /// [`LEVEL_DATA_ENGINE_API`].
    pub(crate) fn of(constant: &str) -> EngineApi {
        EngineApi::parse(constant).expect("the engine API constants are versions")
    }
}

impl fmt::Display for EngineApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Default mod tier number when `[mod].tier` is omitted.
pub const SUPPORTED_TIER: u8 = 1;
/// Supported mod tier numbers (Tier-1 data, Tier-2 cold scripts, Tier-3 WASM).
pub const SUPPORTED_TIERS: &[u8] = &[1, 2, 3];

/// Declared mod capabilities in `[capabilities]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ModCapabilities {
    pub rules: bool,
    pub records: bool,
    pub assets: bool,
    pub tsl_patch: bool,
    /// The mod declares power shapes in `powers/*.toml`.
    pub powers: bool,
    /// The mod declares lightsaber styles in `styles/*.toml`.
    pub styles: bool,
    /// The mod has a WebAssembly module with hooks (`[wasm]`).
    pub wasm: bool,
    /// The mod declares player inputs in `[inputs.<id>]` (Phase 2B.2).
    pub inputs: bool,
    /// The mod declares synced or authority-only character components in
    /// `[components.<id>]` (Phase 2B.3).
    pub components: bool,
    /// The mod ships UI token or layout overrides in `ui/`.
    pub ui: bool,
    /// The mod ships a client-side view WASM module (`[view_wasm]`).
    pub view_wasm: bool,
    /// Opt-in capability permitting `[view_wasm]` to call `set_look_steer`
    /// (requires `view_wasm = true`; still blocked when `!allow_client_mods`
    /// or `FriendlyFire::Full`).
    pub view_look_steer: bool,
    /// The mod stores world-scoped key/value state (`[kv]`, PR 4.3).
    pub kv: bool,
    /// The mod ships host-only Tier-2 cold event scripts (`[scripts]`, PR 4.6).
    pub scripts: bool,
    /// The mod replaces built-in simulation stages (`[sim]`, PR 5.1).
    pub sim_replace: bool,
    /// The mod adds to areas of the game in `areas/` (`engine_api` 0.4).
    pub areas: bool,
    /// The mod changes light kinds in `lighting/` or ships bakes in
    /// `bakes/` (`engine_api` 0.4).
    pub lighting: bool,
    /// The mod adds new maps in `maps/` (`engine_api` 0.4).
    pub maps: bool,
    /// The mod uses files of the player's Jedi Academy install: cuts in
    /// `ja/`, or a Jedi Academy prop, effect, room or sky (`engine_api` 0.4).
    pub ja_assets: bool,
}

impl ModCapabilities {
    /// The level file capabilities the mod declares.
    pub fn level(&self) -> std::collections::BTreeSet<level_data::Capability> {
        use level_data::Capability;
        [
            (Capability::Areas, self.areas),
            (Capability::Lighting, self.lighting),
            (Capability::Maps, self.maps),
            (Capability::JaAssets, self.ja_assets),
        ]
        .into_iter()
        .filter_map(|(capability, declared)| declared.then_some(capability))
        .collect()
    }
}

/// Optional `[scripts]` declaration for Tier-2 Rhai cold event scripts (PR 4.6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ScriptsSection {
    /// Entry `.rhai` file relative to the mod folder.
    pub entry: String,
    /// Hook ordering priority among script subscribers (lower runs first).
    pub priority: i32,
    /// Static event topic patterns (`"bounty.*"`, `"*"`, etc.).
    pub topics: Vec<String>,
    /// Static module tag filters for `on_module_enter`.
    pub modules: Vec<String>,
    /// Static trigger tag filters for `on_trigger`.
    pub triggers: Vec<String>,
    /// Static item tag filters for `on_item_use`.
    pub items: Vec<String>,
    /// Static entity tag filters for `on_entity_death`.
    pub entities: Vec<String>,
    /// Static quest ID filters for `on_quest_stage`.
    pub quests: Vec<String>,
}

/// Optional `[kv]` quota and cross-mod visibility declaration in `mod.toml` (PR 4.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModKvSpec {
    pub max_bytes: usize,
    pub max_keys: usize,
    pub all_peers_max_bytes: usize,
    pub exported_prefixes: Vec<String>,
}

/// A mod's `[view_wasm]` section: its client-side presentation WASM module.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ViewWasmSection {
    /// The module file, relative to the mod's folder (`.wasm`, stays inside folder).
    pub module: String,
    /// Ordering priority among view mods (lower runs first).
    pub priority: i32,
    /// Subscribed `"<mod_id>:<component_id>"` pairs read from `PresentedSnapshot`.
    pub components: Vec<String>,
    /// Target sim mod IDs whose declared action inputs this view mod may invoke.
    pub targets: Vec<String>,
    /// Subscribed sim mod IDs whose discrete notices this view mod receives,
    /// numbered 0..len in this list's order.
    pub notices: Vec<String>,
}

/// Whether a mod affects deterministic simulation state or is strictly client-only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModSimImpact {
    SimAffecting,
    ClientOnly,
}

impl ModSimImpact {
    pub const fn is_sim_affecting(self) -> bool {
        matches!(self, ModSimImpact::SimAffecting)
    }

    pub const fn is_client_only(self) -> bool {
        matches!(self, ModSimImpact::ClientOnly)
    }
}

/// Error returned by [`read_mod_file_bounded`].
#[derive(Debug)]
pub enum ModFileReadError {
    /// Path text failed the relative-path check before any filesystem call.
    UnsafePath,
    /// Canonicalized target escaped the mod's canonical root directory.
    OutsideRoot { resolved: PathBuf },
    /// File exceeded the requested byte limit.
    TooLarge { limit: u64 },
    /// Underlying filesystem error.
    Io(std::io::Error),
}

impl fmt::Display for ModFileReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModFileReadError::UnsafePath => {
                f.write_str("path is not a safe relative path inside the mod folder")
            }
            ModFileReadError::OutsideRoot { resolved } => {
                write!(
                    f,
                    "path resolves to {}, outside the mod folder",
                    resolved.display()
                )
            }
            ModFileReadError::TooLarge { limit } => {
                write!(f, "file is larger than {limit} bytes")
            }
            ModFileReadError::Io(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for ModFileReadError {}

/// Reads `rel_path` inside `root` with a byte limit `max_bytes`.
///
/// Validates `rel_path` with [`mod_abi::view::is_safe_mod_rel_path`] and checks
/// that every path component is [`Component::Normal`] before touching the
/// filesystem, then canonicalizes both `root` and the joined path to reject
/// symbolic links escaping `root`, and reads at most `max_bytes` bytes.
pub fn read_mod_file_bounded(
    root: &Path,
    rel_path: &str,
    max_bytes: u64,
) -> Result<Vec<u8>, ModFileReadError> {
    if !mod_abi::view::is_safe_mod_rel_path(rel_path) {
        return Err(ModFileReadError::UnsafePath);
    }
    if !Path::new(rel_path)
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(ModFileReadError::UnsafePath);
    }
    let folder = root.canonicalize().map_err(ModFileReadError::Io)?;
    let named = root.join(rel_path);
    let resolved = named.canonicalize().map_err(ModFileReadError::Io)?;
    if !resolved.starts_with(&folder) || resolved == folder {
        return Err(ModFileReadError::OutsideRoot { resolved });
    }
    let file = fs::File::open(&resolved).map_err(ModFileReadError::Io)?;
    if let Ok(meta) = file.metadata()
        && meta.len() > max_bytes
    {
        return Err(ModFileReadError::TooLarge { limit: max_bytes });
    }
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(ModFileReadError::Io)?;
    if bytes.len() as u64 > max_bytes {
        return Err(ModFileReadError::TooLarge { limit: max_bytes });
    }
    Ok(bytes)
}

/// Reads the bytes of a `[view_wasm]` module inside `root`, enforcing the same
/// containment and size rules as [`read_wasm_module`].
pub fn read_view_wasm_module(
    id: &str,
    root: &Path,
    section: &ViewWasmSection,
) -> Result<Vec<u8>, String> {
    let named = root.join(&section.module);
    read_mod_file_bounded(root, &section.module, MOST_WASM_BYTES).map_err(|err| match err {
        ModFileReadError::UnsafePath => format!(
            "The mod {id} names the view WASM module {:?}, which is not a safe relative path inside the mod's folder.",
            section.module
        ),
        ModFileReadError::OutsideRoot { resolved } => format!(
            "The mod {id} names the view WASM module {}, which is a link to {}, outside the mod's folder.",
            named.display(),
            resolved.display()
        ),
        ModFileReadError::TooLarge { limit } => format!(
            "The mod {id} names the view WASM module {}, which is larger than {limit} bytes.",
            named.display()
        ),
        ModFileReadError::Io(error) => format!(
            "The mod {id} names the view WASM module {}, which cannot be read ({error}).",
            named.display()
        ),
    })
}

/// Shared canonical classifier used by both `kjk mod check` and multiplayer
/// join digests. When no install stock lookup is available, uses conservative
/// additive TXI checks (prefer [`classify_mod_sim_impact_with_stock`] when an
/// install is open).
pub fn classify_mod_sim_impact(
    manifest: &ModManifest,
    root: &Path,
    materialized_dir: Option<&Path>,
) -> ModSimImpact {
    classify_mod_sim_impact_with_stock(manifest, root, materialized_dir, None, None)
}

/// Like [`classify_mod_sim_impact`], reusing `cached_index` when already built
/// and comparing `.txi`/`.tpc` additive flags against `stock` when an install
/// is open.
pub fn classify_mod_sim_impact_with_stock(
    manifest: &ModManifest,
    root: &Path,
    materialized_dir: Option<&Path>,
    cached_index: Option<&vfs::DirIndex>,
    stock: Option<&vfs::resolver::StockTxiLookup>,
) -> ModSimImpact {
    let source = match root.is_file() {
        true => match crate::pkg::ModSource::open(root) {
            Ok(source) => source,
            Err(_) => return ModSimImpact::SimAffecting,
        },
        false => crate::pkg::ModSource::Dir(root.to_path_buf()),
    };
    classify_mod_sim_impact_in(manifest, &source, materialized_dir, cached_index, stock)
}

/// Like [`classify_mod_sim_impact_with_stock`], for a mod's opened `source`,
/// so a packed mod is not read from disk again.
pub fn classify_mod_sim_impact_in(
    manifest: &ModManifest,
    source: &crate::pkg::ModSource,
    materialized_dir: Option<&Path>,
    cached_index: Option<&vfs::DirIndex>,
    stock: Option<&vfs::resolver::StockTxiLookup>,
) -> ModSimImpact {
    let caps = &manifest.capabilities;
    let has_sim_inputs = manifest
        .inputs
        .iter()
        .any(|inp| !matches!(inp.kind, ModInputKind::View { .. }));
    if caps.rules
        || caps.records
        || caps.powers
        || caps.styles
        || caps.wasm
        || has_sim_inputs
        || (caps.inputs && manifest.inputs.is_empty())
        || caps.components
        || caps.kv
        || caps.scripts
        || caps.sim_replace
        || manifest.sim.is_some()
        || manifest.wasm.is_some()
        || !manifest.components.is_empty()
        || manifest.kv.is_some()
        || manifest.scripts.is_some()
    {
        return ModSimImpact::SimAffecting;
    }

    // A mod for both games is its presets alone. With any other file it is
    // taken to change the simulation, as that is asked of one game at a time.
    if manifest.any_game && !only_words(source) {
        return ModSimImpact::SimAffecting;
    }

    // A level file with boxes, solid props or panels, links, a new map or
    // a Jedi Academy cut changes the simulation. A level file that cannot
    // be read counts as one that does.
    let exists = match source {
        crate::pkg::ModSource::Dir(root) => root.exists(),
        crate::pkg::ModSource::Archive(_) => true,
    };
    if exists {
        let level_sim =
            crate::level::mod_level_files(source).map_or(true, |level| level.changes_sim);
        if level_sim {
            return ModSimImpact::SimAffecting;
        }
    }

    let game = manifest.game;
    let is_mod_data = |rel: &str| vfs::sim_entry(game, rel) == Some(vfs::SimEntry::ModData);
    let root = match source {
        crate::pkg::ModSource::Dir(root) => root.as_path(),
        crate::pkg::ModSource::Archive(archive) => {
            let affects_sim = archive
                .entries()
                .iter()
                .any(|entry| is_mod_data(&entry.path))
                || vfs::profile::archive_sim_file_impact_with_stock(game, archive, stock)
                    .map_or(true, |(has_sim, _)| has_sim);
            return if affects_sim {
                ModSimImpact::SimAffecting
            } else {
                ModSimImpact::ClientOnly
            };
        }
    };

    let built;
    let mut made_textures = BTreeMap::new();
    let index = match cached_index {
        Some(index) => Some(index),
        None if root.is_dir() => match vfs::DirIndex::of_mod_folder(root) {
            Ok(index) => {
                // A cached index has the models and the textures that kjk
                // makes from the mod's own files. This one does not.
                let sources = mod_assets::Sources::of(&index);
                if sources.has_models() {
                    return ModSimImpact::SimAffecting;
                }
                made_textures = sources.textures();
                built = index;
                Some(&built)
            }
            Err(_) => return ModSimImpact::SimAffecting,
        },
        None => None,
    };
    if let Some(index) = index
        && (index.iter().any(|(rel, _)| is_mod_data(rel))
            || vfs::profile::dir_sim_file_impact_with_made(
                game,
                root,
                Some(index),
                made_textures,
                stock,
            )
            .map_or(true, |(has_sim, _)| has_sim))
    {
        return ModSimImpact::SimAffecting;
    }

    if let Some(mat) = materialized_dir {
        if vfs::profile::dir_sim_file_impact_with_stock(manifest.game, mat, None, stock)
            .map_or(true, |(has_sim, _)| has_sim)
        {
            return ModSimImpact::SimAffecting;
        }
    } else if caps.tsl_patch && tsl_patch_source_affects_sim(root, stock) {
        return ModSimImpact::SimAffecting;
    }

    ModSimImpact::ClientOnly
}

/// Whether the mod has nothing but its `mod.toml` and texts about it.
fn only_words(source: &crate::pkg::ModSource) -> bool {
    let words = |name: &str| {
        let name = name.to_ascii_lowercase();
        !name.contains('/')
            && (name == "mod.toml"
                || name == "license"
                || name.ends_with(".md")
                || name.ends_with(".txt"))
    };
    match source {
        crate::pkg::ModSource::Archive(archive) => {
            archive.entries().iter().all(|entry| words(&entry.path))
        }
        // Without what its package leaves out (`vfs::not_part_of_mod`).
        crate::pkg::ModSource::Dir(root) if root.exists() => vfs::DirIndex::of_mod_folder(root)
            .is_ok_and(|files| files.iter().all(|(name, _)| words(name))),
        crate::pkg::ModSource::Dir(_) => true,
    }
}

/// Returns whether the mod at `root` contains any `.txi` or `.tpc` files (in
/// `override/`, the mod root, or `tslpatchdata/`), or a picture with a `.txi`
/// in `textures/`. Used by `kjk mod check` to
/// warn when no game install is available to compare texture additive flags
/// against the stock layers.
pub fn mod_has_txi_or_tpc_files(manifest: &ModManifest, root: &Path) -> bool {
    if vfs::profile::dir_has_txi_or_tpc(manifest.game, root).unwrap_or(false) {
        return true;
    }
    let sources = vfs::DirIndex::of_mod_folder(root).map(|index| mod_assets::Sources::of(&index));
    if sources.is_ok_and(|sources| sources.has_texture_settings()) {
        return true;
    }
    if manifest.capabilities.tsl_patch {
        let data_dir = find_subdir_ci(root, "tslpatchdata").unwrap_or_else(|| root.to_path_buf());
        if has_matching_file(&data_dir, "txi") || has_matching_file(&data_dir, "tpc") {
            return true;
        }
    }
    false
}

/// Assigns compact `sim_mod_index` values (`0, 1, 2, ...`) only to
/// simulation-affecting mods in solved load order. Client-only mods receive no
/// `sim_mod_index` so inserting or reordering them never shifts sim mod indices.
pub fn sim_mod_indices(solved: &[crate::SolvedMod]) -> Vec<(u32, usize)> {
    sim_mod_indices_with_stock(solved, None, None, &crate::pkg::ModSources::default())
}

/// Like [`sim_mod_indices`], reusing prebuilt directory indices and comparing
/// texture additive flags against `stock` when an install is open. Each mod
/// is read from its source in `sources`, so a packed mod is not opened
/// again. A packed mod that cannot be opened changes the simulation.
pub fn sim_mod_indices_with_stock(
    solved: &[crate::SolvedMod],
    built_indices: Option<&BTreeMap<PathBuf, std::sync::Arc<vfs::DirIndex>>>,
    stock: Option<&vfs::resolver::StockTxiLookup>,
    sources: &crate::pkg::ModSources,
) -> Vec<(u32, usize)> {
    let mut next_index = 0u32;
    let mut out = Vec::new();
    for (pos, solved_mod) in solved.iter().enumerate() {
        let cached_idx = built_indices
            .and_then(|map| map.get(&solved_mod.root))
            .map(std::sync::Arc::as_ref);
        // A root that is not a file is read as a folder, as
        // `classify_mod_sim_impact_with_stock` does, even when it is missing.
        let root = &solved_mod.root;
        let source = (sources.get(root)).or_else(|error| match root.is_file() {
            true => Err(error),
            false => Ok(crate::pkg::ModSource::Dir(root.clone())),
        });
        let affects_sim = match source {
            Ok(source) => {
                classify_mod_sim_impact_in(&solved_mod.manifest, &source, None, cached_idx, stock)
                    .is_sim_affecting()
            }
            Err(_) => true,
        };
        if affects_sim {
            out.push((next_index, pos));
            next_index += 1;
        }
    }
    out
}

/// Maps each sim-affecting mod ID in `solved` to its `sim_mod_index`.
pub fn sim_mod_index_map(solved: &[crate::SolvedMod]) -> BTreeMap<String, u32> {
    sim_mod_indices(solved)
        .into_iter()
        .map(|(sim_idx, pos)| (solved[pos].manifest.id.clone(), sim_idx))
        .collect()
}

fn has_matching_file(dir: &Path, ext: &str) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return true;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if has_matching_file(&path, ext) {
                return true;
            }
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        {
            return true;
        }
    }
    false
}

fn find_subdir_ci(parent: &Path, name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(parent).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        {
            return Some(path);
        }
    }
    None
}

fn find_file_ci(parent: &Path, name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(parent).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        {
            return Some(path);
        }
    }
    None
}

fn resolve_rel_path_ci(base: &Path, rel: &str) -> Option<PathBuf> {
    let trimmed = rel.trim().replace('\\', "/");
    let trimmed = trimmed.trim_start_matches("./").trim_end_matches('/');
    if trimmed.is_empty() {
        return Some(base.to_path_buf());
    }
    if trimmed.starts_with('/') || trimmed.contains(':') {
        return None;
    }
    let mut cur = base.to_path_buf();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return None;
        }
        let entries = fs::read_dir(&cur).ok()?;
        let mut found = None;
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(seg))
            {
                found = Some(entry.path());
                break;
            }
        }
        cur = found?;
    }
    Some(cur)
}

type IniSection = (String, Vec<(String, String)>);

/// Parses an INI file into `(section_name_lower, entries)` preserving section order.
fn parse_simple_ini(path: &Path) -> Option<Vec<IniSection>> {
    let text = fs::read_to_string(path).ok()?;
    let mut sections: Vec<IniSection> = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let name = line[1..line.len() - 1].trim().to_ascii_lowercase();
            sections.push((name, Vec::new()));
            continue;
        }
        if let Some((k, v)) = line.split_once('=')
            && let Some((_, entries)) = sections.last_mut()
        {
            entries.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    Some(sections)
}

/// Offline inspection of a `tsl_patch` mod directory when no materialized
/// overlay is available yet. Walks `namespaces.ini` option folders when
/// present; returns `true` (sim-affecting) whenever parsing or walking fails,
/// when any option's INI modifies 2DA/GFF/Compile/HACK/SSF/TLK data, or when
/// any option ships sim-affecting files or textures whose additive flag differs
/// from `stock`.
fn tsl_patch_source_affects_sim(
    root: &Path,
    stock: Option<&vfs::resolver::StockTxiLookup>,
) -> bool {
    let data_dir = if let Some(dir) = find_subdir_ci(root, "tslpatchdata") {
        dir
    } else if find_file_ci(root, "namespaces.ini").is_some()
        || find_file_ci(root, "changes.ini").is_some()
    {
        root.to_path_buf()
    } else {
        return true;
    };

    if let Some(ns_path) =
        find_file_ci(&data_dir, "namespaces.ini").or_else(|| find_file_ci(root, "namespaces.ini"))
    {
        let Some(sections) = parse_simple_ini(&ns_path) else {
            return true;
        };
        let find_sec = |name: &str| {
            let lower = name.to_ascii_lowercase();
            sections.iter().find(|(s, _)| *s == lower)
        };
        let mut chosen: Vec<&[(String, String)]> = Vec::new();
        if let Some((_, ns_entries)) = find_sec("namespaces")
            && !ns_entries.is_empty()
        {
            for (k, v) in ns_entries {
                if let Some((_, entries)) = find_sec(v) {
                    chosen.push(entries);
                } else if let Some((_, entries)) = find_sec(k) {
                    chosen.push(entries);
                } else {
                    return true;
                }
            }
        } else {
            let mut numbered: Vec<(usize, &[(String, String)])> = sections
                .iter()
                .filter_map(|(name, entries)| {
                    let num = name.strip_prefix("namespace")?.parse::<usize>().ok()?;
                    Some((num, entries.as_slice()))
                })
                .collect();
            numbered.sort_by_key(|(n, _)| *n);
            for (_, entries) in numbered {
                chosen.push(entries);
            }
        }
        if chosen.is_empty() {
            return true;
        }
        let mut options: Vec<(PathBuf, PathBuf, Option<String>)> = Vec::with_capacity(chosen.len());
        let mut option_dirs: std::collections::BTreeSet<PathBuf> =
            std::collections::BTreeSet::new();
        for entries in chosen {
            let get = |key: &str| {
                entries
                    .iter()
                    .find(|(k, _)| k == key)
                    .map(|(_, v)| v.as_str())
                    .filter(|v| !v.is_empty())
            };
            let ini_name = get("ininame").unwrap_or("changes.ini");
            let raw_data_path = get("datapath").unwrap_or("");
            let info_name = get("infoname").map(str::to_string);
            let norm = raw_data_path
                .trim()
                .replace('\\', "/")
                .trim_start_matches("./")
                .trim_end_matches('/')
                .to_ascii_lowercase();
            let resolved_dir = if norm.is_empty() {
                Some(data_dir.clone())
            } else if norm == "tslpatchdata" || norm.starts_with("tslpatchdata/") {
                resolve_rel_path_ci(root, raw_data_path)
            } else {
                resolve_rel_path_ci(&data_dir, raw_data_path)
            };
            let Some(resolved_dir) = resolved_dir.filter(|d| d.is_dir()) else {
                return true;
            };
            let Some(resolved_ini) =
                resolve_rel_path_ci(&resolved_dir, ini_name).filter(|p| p.is_file())
            else {
                return true;
            };
            option_dirs.insert(resolved_dir.clone());
            options.push((resolved_dir, resolved_ini, info_name));
        }
        for (opt_dir, opt_ini, info_name) in &options {
            if tsl_patch_option_affects_sim(
                opt_dir,
                opt_ini,
                info_name.as_deref(),
                &option_dirs,
                stock,
            ) {
                return true;
            }
        }
        return false;
    }

    let Some(changes_ini) = find_file_ci(&data_dir, "changes.ini") else {
        return true;
    };
    let option_dirs = std::collections::BTreeSet::from([data_dir.clone()]);
    tsl_patch_option_affects_sim(&data_dir, &changes_ini, None, &option_dirs, stock)
}

fn tsl_patch_option_affects_sim(
    data_dir: &Path,
    ini_path: &Path,
    info_name: Option<&str>,
    option_dirs: &std::collections::BTreeSet<PathBuf>,
    stock: Option<&vfs::resolver::StockTxiLookup>,
) -> bool {
    let Some(sections) = parse_simple_ini(ini_path) else {
        return true;
    };
    for (sec, entries) in &sections {
        if matches!(
            sec.as_str(),
            "2dalist" | "gfflist" | "compilelist" | "hacklist" | "ssflist" | "tlklist"
        ) && !entries.is_empty()
        {
            return true;
        }
    }

    let ini_file_name = ini_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("changes.ini");
    let mut txi_flags = BTreeMap::new();
    let mut tpc_flags = BTreeMap::new();
    let mut stack = vec![data_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            return true;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                // Skip sibling namespace option directories when walking `data_root`.
                if !option_dirs.contains(&path) {
                    stack.push(path);
                }
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if vfs::system_file(name)
                || name.eq_ignore_ascii_case("changes.ini")
                || name.eq_ignore_ascii_case("namespaces.ini")
                || name.eq_ignore_ascii_case("info.rtf")
                || name.eq_ignore_ascii_case(ini_file_name)
                || info_name.is_some_and(|info| name.eq_ignore_ascii_case(info))
            {
                continue;
            }
            let Some((stem, ext)) = name.rsplit_once('.') else {
                return true;
            };
            let Some(rt) = fmt_odyssey::ResType::from_extension(ext) else {
                return true;
            };
            if fmt_odyssey::is_sim_restype(rt) {
                return true;
            }
            if matches!(rt, fmt_odyssey::ResType::TXI | fmt_odyssey::ResType::TPC) {
                let Ok(additive) =
                    vfs::resolver::cached_path_sets_additive_blending(rt, &path, 0, None)
                else {
                    return true;
                };
                let stem_lower = stem.to_ascii_lowercase();
                match rt {
                    fmt_odyssey::ResType::TXI => {
                        txi_flags.insert(stem_lower, additive);
                    }
                    fmt_odyssey::ResType::TPC => {
                        tpc_flags.insert(stem_lower, additive);
                    }
                    _ => {}
                }
            }
        }
    }

    !vfs::resolver::diff_additive_txi(&txi_flags, &tpc_flags, stock).is_empty()
}

/// The hook functions a WASM mod may export, as `[wasm.hooks]` names them.
pub const WASM_HOOKS: [&str; 13] = [
    mod_abi::wasm::EXPORT_DAMAGE,
    mod_abi::wasm::EXPORT_STATUS,
    mod_abi::wasm::EXPORT_POWER,
    mod_abi::wasm::EXPORT_TACTIC,
    mod_abi::wasm::EXPORT_SABER_MOVE,
    mod_abi::wasm::EXPORT_ACTION,
    mod_abi::wasm::EXPORT_COMPONENT_TICK,
    mod_abi::wasm::EXPORT_MOVE_TICK,
    mod_abi::wasm::EXPORT_SAVE_UPGRADE,
    mod_abi::wasm::EXPORT_SERVICE_CALL,
    mod_abi::wasm::EXPORT_ON_EVENT,
    mod_abi::wasm::EXPORT_COMBAT_TICK,
    mod_abi::wasm::EXPORT_ON_MODE_CHANGE,
];

/// Declared type of a mod setting (`[settings.<key>]`, PR 5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModSettingKind {
    Bool,
    Int,
    Float,
    String,
    Choice,
}

/// Default or configured value of a mod setting (`[settings.<key>]`, PR 5.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum ModSettingValue {
    Bool(bool),
    Int(i32),
    /// Canonical IEEE-754 `f32` bit pattern (`-0.0 -> +0.0`, NaN rejected at parse time).
    Float(u32),
    String(String),
    Choice(String),
}

impl ModSettingValue {
    /// Constructs a canonicalized `ModSettingValue::Float`.
    pub fn float(v: f32) -> Self {
        let bits = if v == 0.0 { 0 } else { v.to_bits() };
        Self::Float(bits)
    }

    /// Returns the `f32` value when this is `ModSettingValue::Float`.
    pub fn as_f32(&self) -> Option<f32> {
        match *self {
            Self::Float(bits) => Some(f32::from_bits(bits)),
            _ => None,
        }
    }
}

/// One typed setting declared in `[settings.<key>]` of `mod.toml` (PR 5.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModSettingSpec {
    pub key: String,
    pub kind: ModSettingKind,
    pub default: ModSettingValue,
    pub choices: Vec<String>,
    pub label: String,
    pub description: String,
    pub sim_relevant: bool,
}

/// Declared byte layout of a mod component (`[components.<id>]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ModComponentSize {
    /// Fixed number of bytes per row (`1..=64`).
    Fixed(u16),
    /// Variable buffer up to `max` bytes per row (`1..=512`).
    Variable(u16),
}

/// Replication rule for a mod component (`[components.<id>].sync`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ModComponentSync {
    AllPeers,
    AuthorityOnly,
}

/// Optional authority-to-client throttled mirror rule (`[components.<id>].mirror`)
/// executed deterministically in `Stage::ModMirror` (PR 4.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModComponentMirror {
    /// Same-mod `authority_only` source component ID to copy from.
    pub from: String,
    /// Minimum period in milliseconds between per-entity staggered copies (`1..=60_000`).
    pub every_ms: u32,
}

/// How long a mod component's rows live (`[components.<id>].lifetime`, Phase F).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModComponentLifetime {
    /// Lives with its entity; party rows move with the party into a new area.
    #[default]
    Entity,
    /// Dropped for every entity at every area change and every save load.
    Area,
    /// Kept for the whole game across area changes and save loads.
    Game,
}

impl ModComponentLifetime {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Entity => "entity",
            Self::Area => "area",
            Self::Game => "game",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "entity" => Some(Self::Entity),
            "area" => Some(Self::Area),
            "game" => Some(Self::Game),
            _ => None,
        }
    }
}

/// One component declared in `[components.<id>]` of `mod.toml` (Phase 2B.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModComponentSpec {
    pub id: String,
    pub size: ModComponentSize,
    pub sync: ModComponentSync,
    pub mirror: Option<ModComponentMirror>,
    pub lifetime: ModComponentLifetime,
    /// The bytes of a row at which its places begin, each three little-endian
    /// `f32` in metres (`[components.<id>].places`). `None` when the mod does
    /// not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub places: Option<Vec<u16>>,
}

/// What the game does with a mod action that a player sends while the game
/// is paused (`[inputs.<id>].pause_policy`, PR 5.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub enum ActionPausePolicy {
    /// The host keeps the action and runs it when the game resumes
    /// (`pause_policy = "buffer"`). This is the default.
    #[default]
    BufferUntilResume,
    /// The host runs the action at once in a step in which no time passes
    /// (`pause_policy = "run_zero_dt"`, or the older `during_pause = true`).
    /// Characters, projectiles, effects and scripts stay frozen.
    RunZeroDt,
    /// The game resumes and the host runs the action in the next step
    /// (`pause_policy = "resume"`).
    ResumeAndStep,
}

impl ActionPausePolicy {
    /// The policy's byte in digests and on the wire.
    pub fn index(self) -> u8 {
        match self {
            Self::BufferUntilResume => 0,
            Self::RunZeroDt => 1,
            Self::ResumeAndStep => 2,
        }
    }

    /// The policy's name in `mod.toml`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BufferUntilResume => "buffer",
            Self::RunZeroDt => "run_zero_dt",
            Self::ResumeAndStep => "resume",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        match key {
            "buffer" => Some(Self::BufferUntilResume),
            "run_zero_dt" => Some(Self::RunZeroDt),
            "resume" => Some(Self::ResumeAndStep),
            _ => None,
        }
    }
}

/// A built-in simulation stage that a `[sim]` mod may replace (PR 5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub enum SimStageKey {
    /// `"combat.action"`: the game's own firing, lightsaber, strike, grapple
    /// and projectile systems.
    CombatAction,
    /// `"decide.combat_ai"`: the game's own choice of combat targets and
    /// combat pacing for computer-controlled characters.
    DecideCombatAi,
    /// `"force.cast"`: Force casting from the real-time Force buttons, the
    /// power wheel and the action bar, and the upkeep of real-time channels
    /// and toggled powers.
    ForceCast,
    /// `"rules.kotor"`: the rules that the real-time mode changes on
    /// purpose. While a mod replaces them, the engine uses the original rule
    /// of the game that is running, K1 or TSL.
    RulesKotor,
    /// `"items.combat"`: readying and throwing grenades, setting mines, and
    /// the quick use of medpacs, stims, shields, grenades and mines.
    ItemsCombat,
}

impl SimStageKey {
    /// Every stage key a mod may replace, in a fixed order.
    pub const ALL: [SimStageKey; 5] = [
        SimStageKey::CombatAction,
        SimStageKey::DecideCombatAi,
        SimStageKey::ForceCast,
        SimStageKey::RulesKotor,
        SimStageKey::ItemsCombat,
    ];

    /// The key's name in `mod.toml`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CombatAction => "combat.action",
            Self::DecideCombatAi => "decide.combat_ai",
            Self::ForceCast => "force.cast",
            Self::RulesKotor => "rules.kotor",
            Self::ItemsCombat => "items.combat",
        }
    }

    /// The key for a name in `mod.toml`.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|stage| stage.as_str() == key)
    }
}

/// A part of the client that a switchable mode provides in place of the
/// engine's real-time version (`[client].provides`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub enum ClientCapability {
    /// `"ui.kotor_hud"`: KOTOR's HUD, with the action bar, the target menu,
    /// KOTOR's banners and the solo button. The engine hides the combat
    /// parts of the real-time HUD.
    KotorHud,
    /// `"input.kotor_controls"`: KOTOR's controls, with strafe keys that
    /// turn the camera, target cycling, camera pan, the pause key as a
    /// toggle and KOTOR's gamepad layout. The engine turns off the
    /// real-time combat keys.
    KotorControls,
    /// `"camera.kotor_rig"`: the engine's KOTOR camera rig in place of the
    /// real-time camera.
    KotorRig,
    /// `"cursor.free"`: a free mouse pointer in place of the real-time
    /// crosshair.
    FreeCursor,
}

impl ClientCapability {
    /// Every client capability, in a fixed order.
    pub const ALL: [ClientCapability; 4] = [
        ClientCapability::KotorHud,
        ClientCapability::KotorControls,
        ClientCapability::KotorRig,
        ClientCapability::FreeCursor,
    ];

    /// The capability's name in `mod.toml`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::KotorHud => "ui.kotor_hud",
            Self::KotorControls => "input.kotor_controls",
            Self::KotorRig => "camera.kotor_rig",
            Self::FreeCursor => "cursor.free",
        }
    }

    /// The capability for a name in `mod.toml`.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|caps| caps.as_str() == key)
    }
}

/// The names of `keys`, quoted and joined for an error message.
fn quoted_names(keys: impl IntoIterator<Item = &'static str>) -> String {
    keys.into_iter()
        .map(|key| format!("{key:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// How characters move while a `[sim]` mod is active (PR 5.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub enum LocomotionMode {
    /// Jedi Academy movement with jumps, crouches and combat buttons
    /// (`locomotion_mode = "ja_default"`). This is the default.
    #[default]
    JaDefault,
    /// Ground movement only (`locomotion_mode = "ground_nav"`). The game
    /// ignores the jump, crouch, attack, block, kick and feat buttons.
    GroundNav,
}

impl LocomotionMode {
    /// The mode's name in `mod.toml`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::JaDefault => "ja_default",
            Self::GroundNav => "ground_nav",
        }
    }
}

/// Which character animation driver a mod requests under `[presentation]` (PR 5.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimDriver {
    /// Retargeted Jedi Academy skeleton with KOTOR gait & scripted overlays.
    #[default]
    JaHybrid,
    /// Native Odyssey supermodel (`s_male02`/`s_female02`/creature MDL) playback
    /// requiring no Jedi Academy install.
    OdysseyNative,
}

impl AnimDriver {
    /// The driver's name in `mod.toml`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::JaHybrid => "ja_hybrid",
            Self::OdysseyNative => "odyssey_native",
        }
    }
}

/// The longest name a set of controls may have (`[controls].set`), in
/// characters: it fits the controller menu's switch beside another's.
pub const CONTROL_SET_LONGEST: usize = 24;

/// A mod's `[controls]` section: its inputs (`[inputs.<id>]`) are a set of
/// controls of their own, which the controller menu shows on a page of
/// their own, picked by name beside Jedi Academy's and the combat modes',
/// with the game's own controls the set does not use left out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ControlsSection {
    /// The set's name on the controller menu (`set = "Starship"`). Empty in a
    /// mod with presets for other modes alone (`ControlPreset::mode`), which has
    /// no set of its own.
    pub set: String,
    /// What a combat mode's Default preset is for (`about`), as a
    /// `ControlPreset`'s: none where empty.
    pub about: Vec<String>,
    /// The game's own controls the set does not use (`leaves_out`).
    pub leaves_out: LeavesOut,
    /// Whether a combat mode's buttons may differ with a gun in hand
    /// (`guns`): not said where None (`ModManifest::guns_unsaid`).
    pub guns: Option<bool>,
    /// The buttons a combat mode's set gives the game's own controls by
    /// default (`[controls.gamepad]`, `map = "LB+Y"`), by their settings
    /// names.
    pub gamepad: Vec<(String, String)>,
    /// The buttons they have besides with a gun in hand
    /// (`[controls.gamepad_guns]`), which take them from what is there with
    /// other weapons.
    pub gamepad_guns: Vec<(String, String)>,
    /// The keys likewise (`[controls.keys]`, `map = "KeyM"`).
    pub keys: Vec<(String, String)>,
    /// What the set calls the game's own controls (`[controls.names]`,
    /// `map = "Star chart"`).
    pub names: Vec<(String, String)>,
    /// Lines the controller menu adds to a button (`[[controls.notes]]`).
    pub notes: Vec<ControlNote>,
    /// A combat mode's built-in presets besides Default
    /// (`[[controls.presets]]`).
    pub presets: Vec<ControlPreset>,
    /// The sections the controller menu and Mouse and Keyboard list its
    /// controls in (`[[controls.sections]]`).
    pub sections: Vec<ControlSection>,
    /// The shorter wordings of any of its names (the set's, `names`, the
    /// presets', the sections', the notes' and its `[inputs.<id>]`'s), each by
    /// the name in full, longest first (`control_wordings`).
    pub shorter: Vec<(String, Vec<String>)>,
}

/// A section of a set of controls (`[[controls.sections]]`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ControlSection {
    /// Its heading: one of the game's own (`"Movement"`), or a new one.
    pub name: String,
    /// The controls it has, in order, by the names of the game's own controls
    /// and of the mod's `[inputs.<id>]`.
    pub controls: Vec<String>,
}

/// The longest heading a `[[controls.sections]]` entry may have, in
/// characters.
pub const CONTROL_SECTION_LONGEST: usize = 24;

/// The game's own modes' names in a preset's `mode` (`ControlPreset::mode`):
/// Jedi Academy's controls, which Advanced shares, and Classic's.
pub const CONTROL_MODE_JA: &str = "jedi_academy";
pub const CONTROL_MODE_CLASSIC: &str = "classic";

/// `[mod].game` of a mod for KOTOR and KOTOR 2 alike (`ModManifest::any_game`).
pub const BOTH_GAMES: &str = "both";

/// The longest name of a preset for a mode not the mod's own
/// (`ControlPreset::mode`), in characters: as a player may name a saved one,
/// which Share makes it of.
pub const CONTROL_SHARED_LONGEST: usize = 32;

/// The chord modifier's name in a preset's `gamepad` table.
pub const CONTROL_MODIFIER: &str = "modifier";

/// A built-in preset of a combat mode's controls (`[[controls.presets]]`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ControlPreset {
    /// The mode whose controls it is for (`CONTROL_MODE_JA`,
    /// `CONTROL_MODE_CLASSIC` or a combat mode's mod ID). Empty for the mod's
    /// own mode.
    pub mode: String,
    /// The name the controller menu shows.
    pub name: String,
    /// What it is for, in a line: the longest wording first, of which the menu
    /// shows the first with room.
    pub about: Vec<String>,
    /// The buttons it has otherwise than the mode's Default, by the names of
    /// the game's own controls and of the mod's `[inputs.<id>]`.
    pub gamepad: Vec<(String, String)>,
    /// The game's own controls' buttons with a gun, likewise.
    pub gamepad_guns: Vec<(String, String)>,
}

/// The longest name of a `[[controls.presets]]` entry, and the longest its
/// shortest `about` may be, in characters: that fits the smallest window.
pub const CONTROL_PRESET_LONGEST: (usize, usize) = (24, 60);

/// How long the name of a control of a set's own (`[inputs.<id>].name`) should
/// be at most, in characters: a goal, not a limit. The Layout tab draws every
/// name around the controller at one size, which the longest decides.
pub const CONTROL_NAME_GOAL: usize = 20;

impl ModManifest {
    /// Whether the mod is for `game`.
    pub fn fits(&self, game: Game) -> bool {
        self.game == game || (self.any_game && matches!(game, Game::Kotor1 | Game::Kotor2))
    }

    /// The mod's `[mod].game` as its `mod.toml` has it: a game's key, or
    /// `BOTH_GAMES`.
    pub fn game_key(&self) -> &'static str {
        if self.any_game {
            BOTH_GAMES
        } else {
            self.game.key()
        }
    }

    /// What `kjk mod check` asks the maker of a mod with controls of its own
    /// (`[controls]`) that does not say: whether they build on the game's
    /// (`LeavesOut`), and whether a combat mode's differ with a gun
    /// (`ControlsSection::guns`), which only the game's own may.
    pub fn controls_unsaid(&self) -> Vec<String> {
        let Some(own) = self.controls.as_ref().filter(|own| !own.set.is_empty()) else {
            return Vec::new();
        };
        let mode = self.sim.as_ref().is_some_and(|sim| sim.switchable);
        let scratch = (own.leaves_out == LeavesOut::Unsaid).then_some(
            "do your controls build on the game's, or start from scratch? Add `leaves_out = []` to `[controls]` to build on them (or list those you do not want, such as [\"jump\"]), or `leaves_out = \"all\"` to start from scratch",
        );
        let guns = (mode && own.guns.is_none() && own.leaves_out != LeavesOut::All).then_some(
            "should buttons be able to do something else with a gun in hand? Add `guns = true` to `[controls]` for an \"Any weapon | Guns\" switch on the controller menu, or `guns = false` for the same buttons with every weapon",
        );
        (scratch.into_iter().chain(guns))
            .map(str::to_string)
            .collect()
    }

    /// The names it draws on the Layout tab (its inputs' and `[controls.names]`')
    /// whose shortest wording is longer than `CONTROL_NAME_GOAL`, each in words
    /// for `kjk mod check`. Only a mod with `[controls]` has a page they are
    /// drawn on.
    pub fn long_control_names(&self) -> Vec<String> {
        let Some(own) = &self.controls else {
            return Vec::new();
        };
        let inputs = (self.inputs.iter())
            .map(|input| (format!("`[inputs.{}].name`", input.id), &input.name));
        let names =
            (own.names.iter()).map(|(name, words)| (format!("`[controls.names].{name}`"), words));
        (inputs.chain(names))
            .filter_map(|(at, words)| {
                let least = (own.shorter.iter().find(|(name, _)| name == words))
                    .and_then(|(_, shorter)| shorter.last())
                    .unwrap_or(words);
                let long = least.chars().count();
                (long > CONTROL_NAME_GOAL).then(|| {
                    format!(
                        "{at} {least:?} has {long} characters; the goal is text at 100% size on the controller menu's Layout tab in every window size, so keep a name to {CONTROL_NAME_GOAL}, or give shorter wordings for smaller windows: [\"Activate the shields\", \"Raise shields\", \"Shields\"]"
                    )
                })
            })
            .collect()
    }
}

/// How many wordings a name of a set of controls may have
/// (`control_wordings`).
pub const CONTROL_WORDINGS_MOST: usize = 4;

/// How many wordings an `about` may have, and how long each but the shortest.
pub const CONTROL_ABOUT_MOST: (usize, usize) = (4, 120);

/// A line the controller menu adds to a button, for what a mod does with it
/// that no binding says (`[[controls.notes]]`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ControlNote {
    /// A button (`"RT"`, `"LB+RS"`), or a control's name (`"use"`, or one of
    /// the mod's `[inputs.<id>]`) for the button it is on.
    pub on: String,
    /// The line (`"Hold: Charge"`).
    pub text: String,
}

/// The names `[controls.names]` has for the bindings with any weapon and those
/// with a gun, and the longest either may be renamed to, in characters: both
/// stand on one switch.
pub const CONTROL_WEAPON_NAMES: [&str; 2] = ["any_weapon", "guns"];
pub const CONTROL_WEAPON_NAME_LONGEST: usize = 12;

/// The longest `[controls.names]` may call `name`.
fn names_longest(name: &str) -> usize {
    if CONTROL_WEAPON_NAMES.contains(&name) {
        CONTROL_WEAPON_NAME_LONGEST
    } else {
        CONTROL_NOTE_LONGEST
    }
}

/// The longest line a `[[controls.notes]]` entry may add, in characters.
pub const CONTROL_NOTE_LONGEST: usize = 32;

/// The game's own controls a set of controls leaves out (`[controls]
/// .leaves_out`): `"all"`, or a list of their settings names (`"jump"`,
/// `"block"`). A name the game does not know is kept, and shows nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub enum LeavesOut {
    /// Not said: none (`ModManifest::controls_unsaid`).
    #[default]
    Unsaid,
    /// Every one of the game's own controls.
    All,
    /// These, by their settings names.
    These(Vec<String>),
}

/// A mod's `[presentation]` section (PR 5.4).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PresentationSection {
    /// Character animation driver (`"ja_hybrid"` or `"odyssey_native"`).
    pub anim_driver: AnimDriver,
}

/// A mod's `[sim]` section: the built-in stages it replaces (PR 5.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SimSection {
    /// The stages the mod replaces, without repeats, in `SimStageKey::ALL`
    /// order.
    pub replaces: Vec<SimStageKey>,
    /// How characters move while the mod is active.
    pub locomotion_mode: LocomotionMode,
    /// Whether a player can turn the mod on and off during play. A mod that
    /// is not switchable is always active.
    pub switchable: bool,
    /// The name of the mode in the game's menus.
    pub mode_title: Option<String>,
}

/// What a mod input declared in `[inputs.<id>]` does (Phase 2B.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum ModInputKind {
    /// Sets a bit in `Command::extra` (bits 16..64) while held.
    Held,
    /// Casts a Force power identified by its `spells.2da` row label.
    Cast { power: String },
    /// Sends `Action::Mod { mod_index, tag, payload: [] }` to the host.
    Action {
        tag: u16,
        pause_policy: ActionPausePolicy,
    },
    /// Client-only view input delivered to `[view_wasm]` via `read_view_inputs`
    /// (`tag` in `0..64`, setting bit `1u64 << tag`). Never affects simulation.
    View { tag: u16 },
}

/// One player input declared in `[inputs.<id>]` of `mod.toml` (Phase 2B.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModInputSpec {
    pub id: String,
    pub name: String,
    /// Its shorter wordings, longest first, which `ControlsSection::shorter`
    /// takes: only a mod with `[controls]` may have any.
    #[serde(skip)]
    pub shorter: Vec<String>,
    pub default_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_gamepad: Option<String>,
    /// The buttons it has besides with a gun in hand (`default_gamepad_guns`).
    pub default_gamepad_guns: Option<String>,
    pub kind: ModInputKind,
}

/// The largest `.wasm` module a mod may have, in bytes (8 MiB). The game
/// refuses a larger file before it reads it (`read_wasm_module`).
pub const MOST_WASM_BYTES: u64 = 8 * 1024 * 1024;

/// The bytes of the module that `section` names in the mod folder `root`.
/// The module's real path, after links are followed, must be inside the
/// real path of `root`, and the file may be at most `MOST_WASM_BYTES`
/// long. `id` is the mod's ID, for the words of a refusal.
pub fn read_wasm_module(id: &str, root: &Path, section: &WasmSection) -> Result<Vec<u8>, String> {
    let named = root.join(&section.module);
    read_mod_file_bounded(root, &section.module, MOST_WASM_BYTES).map_err(|err| match err {
        ModFileReadError::UnsafePath => format!(
            "The mod {id} names the WASM module {:?}, which is not a safe relative path inside the mod's folder.",
            section.module
        ),
        ModFileReadError::OutsideRoot { resolved } => format!(
            "The mod {id} names the WASM module {}, which is a link to {}, outside the mod's folder.",
            named.display(),
            resolved.display()
        ),
        ModFileReadError::TooLarge { limit } => format!(
            "The mod {id} names the WASM module {}, which is larger than {limit} bytes.",
            named.display()
        ),
        ModFileReadError::Io(error) => format!(
            "The mod {id} names the WASM module {}, which cannot be read ({error}). Build it with `kjk mod build`.",
            named.display()
        ),
    })
}

/// The most numbers that `[wasm].rules` and `[wasm].rows` may list together.
pub const MOST_WASM_NUMBERS: usize = mod_abi::wasm::MOST_INIT_NUMBERS;

/// A mod's `[wasm]` section: its WebAssembly module and the hooks it offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WasmSection {
    /// The module's file, relative to the mod's folder. It ends in `.wasm`
    /// and stays inside the folder.
    pub module: String,
    /// The hook functions the module exports, each with its priority, in the
    /// order of `WASM_HOOKS`. A lower priority runs first.
    pub hooks: Vec<(String, i32)>,
    /// The keys of the mod's rule numbers (`mods.<id>.<key>`) that the host
    /// passes to `init_post_load`, in this order.
    pub rules: Vec<String>,
    /// The rows that the host passes to `init_post_load` after the rules, in
    /// this order, each as a table and a label (`spells.SITH_BLEED`).
    pub rows: Vec<(String, String)>,
    /// Optional `feat.2da` label required on an actor before the host calls
    /// `kjk_move_tick` (zero WASM calls for actors lacking the feat).
    pub motion_require_feat: Option<String>,
    /// Optional component ID declared in `[components.<id>]` required on an
    /// actor before the host calls `kjk_move_tick`.
    pub motion_require_component: Option<String>,
}

impl WasmSection {
    /// Each key of `rules` is a number that the rule files of the mod `id`
    /// set in `book` (`mods.<id>.<key>`). A key that is not there would
    /// reach the module as NaN, so the first one is refused.
    pub fn rules_checked(&self, id: &str, book: &rules::RuleBook) -> Result<(), String> {
        match self
            .rules
            .iter()
            .find(|key| book.mod_number(id, key).is_none())
        {
            Some(key) => Err(format!(
                "{id}: `[wasm].rules` lists the rule `{key}`, and no rule file of the mod sets the number `mods.{id}.{key}`. The module would get NaN for it."
            )),
            None => Ok(()),
        }
    }

    /// Each row of `rows` of the mod `id` is in the game's merged tables, as
    /// `find` looks it up by its table and its label. A row that is not
    /// there would reach the module as NaN, so the first one is refused.
    pub fn rows_checked(
        &self,
        id: &str,
        find: &dyn Fn(&str, &str) -> Option<usize>,
    ) -> Result<(), String> {
        if let Some((table, label)) = self
            .rows
            .iter()
            .find(|(table, label)| find(table, label).is_none())
        {
            return Err(format!(
                "{id}: `[wasm].rows` lists the row `{table}.{label}`, and the table {table}.2da has no row with the label {label} with this profile's mods. The module would get NaN for it."
            ));
        }
        if let Some(feat_label) = &self.motion_require_feat
            && find("feat", feat_label).is_none()
        {
            return Err(format!(
                "{id}: `[wasm].motion_require_feat` names `{feat_label}`, and feat.2da has no row with that label with this profile's mods."
            ));
        }
        Ok(())
    }
}

/// One service interface declared in `[provides]` of `mod.toml` (PR 4.5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProvidedInterface {
    /// Canonical `<ns>.<name>@<major>` interface identifier.
    pub interface: String,
    /// Whether another mod may explicitly override this provider via `[overrides]`.
    pub overridable: bool,
}

/// Parsed Tier-1 `mod.toml` manifest (`engine_api = "0.1"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Unified mod state schema version (`[mod].schema_version`, PR 4.3).
    /// Defaults to `0` when omitted.
    pub schema_version: u32,
    /// Opt-in flag allowing a co-op host to redistribute this mod's `.kjkmod`
    /// archive to joining peers (`[mod].redistributable`, defaults to `false`, PR 4.4).
    pub redistributable: bool,
    /// The game it is for. Of a mod for both games (`any_game`), KOTOR.
    pub game: Game,
    /// `game = "both"`: a mod of nothing but controller presets for other modes
    /// (`ControlPreset::mode`), which KOTOR and KOTOR 2 both take.
    pub any_game: bool,
    pub tier: u8,
    pub engine_api: String,
    pub authors: Vec<String>,
    pub description: Option<String>,
    /// The short name of the mod's licence, such as `CC-BY-4.0`. It is one
    /// word of at most 64 bytes.
    pub license: Option<String>,
    /// The web address of the mod's repository. It starts with `https://` and
    /// has at most 200 bytes.
    pub repository: Option<String>,
    pub requires_mods: Vec<String>,
    pub requires_interfaces: Vec<String>,
    pub optional_requires_interfaces: Vec<String>,
    pub provides: Vec<ProvidedInterface>,
    pub overrides: Vec<String>,
    pub conflicts: Vec<String>,
    pub after: Vec<String>,
    pub before: Vec<String>,
    pub optional_after: Vec<String>,
    pub capabilities: ModCapabilities,
    /// Built-in surfaces this mod replaces (for example `["ui.hud"]`).
    pub replaces: Vec<String>,
    /// The mod's `[wasm]` section, if it has one.
    pub wasm: Option<WasmSection>,
    /// The mod's `[view_wasm]` section, if it has one.
    pub view_wasm: Option<ViewWasmSection>,
    /// The mod's declared player inputs (`[inputs.<id>]`), in declaration order.
    pub inputs: Vec<ModInputSpec>,
    /// The mod's declared character components (`[components.<id>]`), in declaration order.
    pub components: Vec<ModComponentSpec>,
    /// Optional world-scoped KV quota and exported prefixes (`[kv]`, PR 4.3).
    pub kv: Option<ModKvSpec>,
    /// Optional Tier-2 cold event script configuration (`[scripts]`, PR 4.6).
    pub scripts: Option<ScriptsSection>,
    /// The built-in simulation stages the mod replaces (`[sim]`, PR 5.1).
    pub sim: Option<SimSection>,
    /// The client parts the mod provides while its mode is on
    /// (`[client].provides`), without repeats, in `ClientCapability::ALL`
    /// order. Only a switchable mod may list any.
    pub client_provides: Vec<ClientCapability>,
    /// The ordered action-bar slot layout declared in `[client].hud_slots`,
    /// empty when omitted.
    pub client_hud_slots: Vec<HudSlotKind>,
    /// Client presentation configuration (`[presentation]`, PR 5.4).
    pub presentation: Option<PresentationSection>,
    /// Typed settings declared in `[settings.<key>]` in declaration order (PR 5.2).
    pub settings: Vec<ModSettingSpec>,
    /// The mod's own set of controls (`[controls]`, engine API 0.5).
    pub controls: Option<ControlsSection>,
    /// Optional `[streaming]` section declaring multi-cell compatibility (`PR 4.0b` / `H8`).
    pub streaming: StreamingSection,
}

/// Optional `[streaming]` section in `mod.toml` (`PR 4.0b` / `H8`).
///
/// Defaults to `multi_cell = false` so untagged third-party mods safely keep a
/// campaign in `UniverseMode::SingleCell` unless they opt in explicitly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StreamingSection {
    pub multi_cell: bool,
}

/// Built-in engine combat modes that are natively multi-cell compatible (`H8`).
pub const BUILTIN_MULTI_CELL_MODES: &[&str] = &["combat_action", "combat_rtwp"];

/// Returns `true` when `mod_id` is explicitly cleared for `UniverseMode::MultiCell`
/// (either a built-in multi-cell engine mode or a mod declaring `[streaming] multi_cell = true`).
pub fn is_multi_cell_allowed(mod_id: &str, streaming: Option<&StreamingSection>) -> bool {
    BUILTIN_MULTI_CELL_MODES
        .iter()
        .any(|id| id.eq_ignore_ascii_case(mod_id))
        || streaming.is_some_and(|s| s.multi_cell)
}

/// One slot kind of KOTOR's personal action bar declared in `[client].hud_slots`
/// of a switchable HUD mod's `mod.toml` (Phase E, Part 4.2).
///
/// This is purely a layout description with no rule numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HudSlotKind {
    ForcePowers,
    Medpacs,
    Stims,
    Shields,
    StimsAndShields,
    Grenades,
    Mines,
    GrenadesAndMines,
    Forms,
}

impl HudSlotKind {
    pub const ALL: [Self; 9] = [
        Self::ForcePowers,
        Self::Medpacs,
        Self::Stims,
        Self::Shields,
        Self::StimsAndShields,
        Self::Grenades,
        Self::Mines,
        Self::GrenadesAndMines,
        Self::Forms,
    ];

    /// KOTOR 1's 4-slot action bar layout.
    pub const K1_DEFAULT: &'static [Self] = &[
        Self::ForcePowers,
        Self::Medpacs,
        Self::StimsAndShields,
        Self::Mines,
    ];

    /// KOTOR 2 (TSL)'s 6-slot action bar layout (mines only; grenades belong in
    /// the enemy target menu).
    pub const TSL_DEFAULT: &'static [Self] = &[
        Self::ForcePowers,
        Self::Medpacs,
        Self::Stims,
        Self::Shields,
        Self::Mines,
        Self::Forms,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ForcePowers => "force_powers",
            Self::Medpacs => "medpacs",
            Self::Stims => "stims",
            Self::Shields => "shields",
            Self::StimsAndShields => "stims_and_shields",
            Self::Grenades => "grenades",
            Self::Mines => "mines",
            Self::GrenadesAndMines => "grenades_and_mines",
            Self::Forms => "forms",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "force_powers" => Some(Self::ForcePowers),
            "medpacs" => Some(Self::Medpacs),
            "stims" => Some(Self::Stims),
            "shields" => Some(Self::Shields),
            "stims_and_shields" => Some(Self::StimsAndShields),
            "grenades" => Some(Self::Grenades),
            "mines" => Some(Self::Mines),
            "grenades_and_mines" => Some(Self::GrenadesAndMines),
            "forms" => Some(Self::Forms),
            _ => None,
        }
    }
}

impl ModManifest {
    /// The mod's `engine_api` as two numbers. `from_toml` accepts only
    /// versions that read as numbers.
    pub fn engine_api_version(&self) -> EngineApi {
        EngineApi::parse(&self.engine_api).unwrap_or(EngineApi { major: 0, minor: 0 })
    }

    /// Parses and validates a `mod.toml` document.
    pub fn from_toml(toml_src: &str) -> Result<Self, String> {
        let doc: DocumentMut = toml_src
            .parse()
            .map_err(|err| format!("invalid mod.toml syntax: {err}"))?;

        for (key, _) in doc.iter() {
            if !matches!(
                key,
                "mod"
                    | "requires"
                    | "optional_requires"
                    | "provides"
                    | "order"
                    | "capabilities"
                    | "wasm"
                    | "view_wasm"
                    | "inputs"
                    | "components"
                    | "kv"
                    | "scripts"
                    | "sim"
                    | "client"
                    | "presentation"
                    | "settings"
                    | "controls"
                    | "streaming"
            ) {
                return Err(format!("unknown top-level section {key:?} in mod.toml"));
            }
        }

        let mod_tbl = doc
            .get("mod")
            .and_then(Item::as_table_like)
            .ok_or_else(|| "mod.toml missing required `[mod]` table".to_string())?;

        for (key, _) in mod_tbl.iter() {
            if !matches!(
                key,
                "id" | "name"
                    | "version"
                    | "schema_version"
                    | "redistributable"
                    | "game"
                    | "tier"
                    | "engine_api"
                    | "authors"
                    | "description"
                    | "license"
                    | "repository"
                    | "replaces"
                    | "overrides"
            ) {
                return Err(format!("unknown key `{key}` in `[mod]`"));
            }
        }

        let id_raw = required_str(mod_tbl, "id", "[mod]")?;
        let id = validate_mod_id(&id_raw)?;
        let name = required_str(mod_tbl, "name", "[mod]")?;
        let version = required_str(mod_tbl, "version", "[mod]")?;
        let schema_version = match mod_tbl.get("schema_version") {
            None => 0,
            Some(item) => {
                let raw = item.as_integer().ok_or_else(|| {
                    "mod.toml `[mod].schema_version` must be a non-negative integer".to_string()
                })?;
                if raw < 0 || raw >= i64::from(u32::MAX) {
                    return Err(format!(
                        "mod.toml `[mod].schema_version` out of range: {raw}"
                    ));
                }
                raw as u32
            }
        };
        let redistributable = match mod_tbl.get("redistributable") {
            None => false,
            Some(item) => item
                .as_bool()
                .ok_or_else(|| "mod.toml `[mod].redistributable` must be a boolean".to_string())?,
        };
        let game_raw = required_str(mod_tbl, "game", "[mod]")?;
        let any_game = game_raw == BOTH_GAMES;
        let game = if any_game {
            Game::Kotor1
        } else {
            Game::from_key(&game_raw)
                .ok_or_else(|| format!("mod.toml `[mod].game` has unknown value {game_raw:?}"))?
        };

        let tier = match mod_tbl.get("tier") {
            None => SUPPORTED_TIER,
            Some(item) => {
                let raw = item
                    .as_integer()
                    .ok_or_else(|| "mod.toml `[mod].tier` must be an integer".to_string())?;
                let parsed = u8::try_from(raw)
                    .map_err(|_| format!("mod.toml `[mod].tier` out of range: {raw}"))?;
                if !SUPPORTED_TIERS.contains(&parsed) {
                    return Err(format!(
                        "unsupported mod.toml `[mod].tier` {parsed} (expected 1, 2, or 3)"
                    ));
                }
                parsed
            }
        };

        let engine_api = required_str(mod_tbl, "engine_api", "[mod]")?;
        if !SUPPORTED_ENGINE_APIS.contains(&engine_api.as_str()) {
            return Err(format!(
                "unsupported `[mod].engine_api` {engine_api:?} (expected one of {})",
                SUPPORTED_ENGINE_APIS
                    .iter()
                    .map(|api| format!("{api:?}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }

        let authors = optional_str_array(mod_tbl, "authors", "[mod]", false)?;
        let description = optional_str(mod_tbl, "description")?;
        let license = optional_str(mod_tbl, "license")?;
        license.as_deref().map_or(Ok(()), validate_license)?;
        let repository = optional_str(mod_tbl, "repository")?;
        repository.as_deref().map_or(Ok(()), validate_repository)?;
        let replaces = optional_str_array(mod_tbl, "replaces", "[mod]", true)?;
        for surface in &replaces {
            if !matches!(surface.as_str(), "ui.hud" | "ui.dialog") {
                return Err(format!(
                    "mod.toml `[mod].replaces` names unknown surface {surface:?} (expected \"ui.hud\" or \"ui.dialog\")"
                ));
            }
        }

        let overrides_raw = optional_str_array(mod_tbl, "overrides", "[mod]", true)?;
        let mut overrides = Vec::with_capacity(overrides_raw.len());
        for iface in overrides_raw {
            overrides.push(crate::id::validate_interface_id(&iface)?);
        }

        let (requires_mods, mut requires_interfaces, conflicts) = match doc.get("requires") {
            None => (Vec::new(), Vec::new(), Vec::new()),
            Some(item) => {
                let tbl = item
                    .as_table_like()
                    .ok_or_else(|| "mod.toml `[requires]` must be a table".to_string())?;
                for (key, _) in tbl.iter() {
                    if !matches!(key, "mods" | "interfaces" | "games" | "conflicts") {
                        return Err(format!("unknown key `{key}` in `[requires]`"));
                    }
                }
                let raw_ifaces = optional_str_array(tbl, "interfaces", "[requires]", true)?;
                let mut req_ifaces = Vec::with_capacity(raw_ifaces.len());
                for iface in raw_ifaces {
                    req_ifaces.push(crate::id::validate_interface_id(&iface)?);
                }
                for key in optional_str_array(tbl, "games", "[requires]", true)? {
                    let game = Game::from_key(&key).ok_or_else(|| {
                        format!(
                            "mod.toml `[requires].games` names {key:?}, which is not \"k1\", \"tsl\" or \"ja\""
                        )
                    })?;
                    require_interface(&mut req_ifaces, crate::engine::game_interface(game));
                }
                (
                    validate_id_list(optional_str_array(tbl, "mods", "[requires]", true)?)?,
                    req_ifaces,
                    validate_id_list(optional_str_array(tbl, "conflicts", "[requires]", true)?)?,
                )
            }
        };

        let optional_requires_interfaces = match doc.get("optional_requires") {
            None => Vec::new(),
            Some(item) => {
                let tbl = item
                    .as_table_like()
                    .ok_or_else(|| "mod.toml `[optional_requires]` must be a table".to_string())?;
                for (key, _) in tbl.iter() {
                    if !matches!(key, "interfaces") {
                        return Err(format!("unknown key `{key}` in `[optional_requires]`"));
                    }
                }
                let raw = optional_str_array(tbl, "interfaces", "[optional_requires]", true)?;
                let mut out = Vec::with_capacity(raw.len());
                for iface in raw {
                    out.push(crate::id::validate_interface_id(&iface)?);
                }
                out
            }
        };

        let provides = match doc.get("provides") {
            None => Vec::new(),
            Some(item) => provides_section(item)?,
        };

        let (after, before, optional_after) = match doc.get("order") {
            None => (Vec::new(), Vec::new(), Vec::new()),
            Some(item) => {
                let tbl = item
                    .as_table_like()
                    .ok_or_else(|| "mod.toml `[order]` must be a table".to_string())?;
                for (key, _) in tbl.iter() {
                    if !matches!(key, "after" | "before" | "optional_after") {
                        return Err(format!("unknown key `{key}` in `[order]`"));
                    }
                }
                (
                    validate_id_list(optional_str_array(tbl, "after", "[order]", true)?)?,
                    validate_id_list(optional_str_array(tbl, "before", "[order]", true)?)?,
                    validate_id_list(optional_str_array(tbl, "optional_after", "[order]", true)?)?,
                )
            }
        };

        let capabilities = match doc.get("capabilities") {
            None => ModCapabilities::default(),
            Some(item) => {
                let tbl = item
                    .as_table_like()
                    .ok_or_else(|| "mod.toml `[capabilities]` must be a table".to_string())?;
                let mut caps = ModCapabilities::default();
                for (key, val) in tbl.iter() {
                    let b = val.as_bool().ok_or_else(|| {
                        format!("mod.toml `[capabilities].{key}` must be a boolean")
                    })?;
                    match key {
                        "rules" => caps.rules = b,
                        "records" => caps.records = b,
                        "assets" => caps.assets = b,
                        "tsl_patch" => caps.tsl_patch = b,
                        "powers" => caps.powers = b,
                        "styles" => caps.styles = b,
                        "wasm" => caps.wasm = b,
                        "inputs" => caps.inputs = b,
                        "components" => caps.components = b,
                        "ui" => caps.ui = b,
                        "view_wasm" => caps.view_wasm = b,
                        "view_look_steer" => caps.view_look_steer = b,
                        "kv" => caps.kv = b,
                        "scripts" => caps.scripts = b,
                        "sim_replace" => caps.sim_replace = b,
                        "areas" => caps.areas = b,
                        "lighting" => caps.lighting = b,
                        "maps" => caps.maps = b,
                        "ja_assets" => caps.ja_assets = b,
                        _ => return Err(format!("unknown key `{key}` in `[capabilities]`")),
                    }
                }
                caps
            }
        };
        if capabilities.ja_assets {
            require_interface(&mut requires_interfaces, crate::engine::GAME_JA);
        }
        let api = EngineApi::parse(&engine_api).ok_or_else(|| {
            format!("`[mod].engine_api` {engine_api:?} is not a version such as \"0.4\"")
        })?;
        if api < EngineApi::of(LEVEL_DATA_ENGINE_API)
            && let Some(capability) = capabilities.level().first()
        {
            return Err(format!(
                "mod.toml declares `capabilities.{}`, which needs `[mod].engine_api = \"{LEVEL_DATA_ENGINE_API}\"` or newer",
                capability.key()
            ));
        }

        let wasm = match doc.get("wasm") {
            None => None,
            Some(item) => Some(wasm_section(item)?),
        };
        match (capabilities.wasm, wasm.is_some()) {
            (true, false) => {
                return Err(
                    "mod.toml has `capabilities.wasm = true` but no `[wasm]` section".to_string(),
                );
            }
            (false, true) => {
                return Err(
                    "mod.toml has a `[wasm]` section but `capabilities.wasm` is not true"
                        .to_string(),
                );
            }
            _ => {}
        }

        let sim_api = api >= EngineApi::of(SIM_REPLACE_ENGINE_API);
        let inputs = match doc.get("inputs") {
            None => Vec::new(),
            Some(item) => inputs_section(item, sim_api)?,
        };
        match (capabilities.inputs, !inputs.is_empty()) {
            (true, false) => {
                return Err(
                    "mod.toml has `capabilities.inputs = true` but no `[inputs.<id>]` entries"
                        .to_string(),
                );
            }
            (false, true) => {
                return Err(
                    "mod.toml has `[inputs]` entries but `capabilities.inputs` is not true"
                        .to_string(),
                );
            }
            _ => {}
        }

        let components = match doc.get("components") {
            None => Vec::new(),
            Some(item) => components_section(item)?,
        };
        match (capabilities.components, !components.is_empty()) {
            (true, false) => {
                return Err(
                    "mod.toml has `capabilities.components = true` but no `[components.<id>]` entries"
                        .to_string(),
                );
            }
            (false, true) => {
                return Err(
                    "mod.toml has `[components]` entries but `capabilities.components` is not true"
                        .to_string(),
                );
            }
            _ => {}
        }

        if let Some(wasm_sec) = &wasm
            && let Some(req_comp) = &wasm_sec.motion_require_component
            && !components
                .iter()
                .any(|c| c.id == *req_comp && c.sync == ModComponentSync::AllPeers)
        {
            return Err(format!(
                "mod.toml `[wasm].motion_require_component` names {req_comp:?}, which is not a declared `all_peers` component in `[components]`"
            ));
        }

        // Validate `[components.<id>].mirror` rules (PR 4.2):
        // - source must be a same-mod `authority_only` component with identical size
        // - hard-refused when the mod registers predicted hooks (`kjk_move_tick` or `kjk_eval_move`)
        let has_predicted_hook = wasm.as_ref().is_some_and(|w| {
            w.hooks.iter().any(|(name, _)| {
                name == mod_abi::wasm::EXPORT_MOVE_TICK || name == mod_abi::wasm::EXPORT_SABER_MOVE
            })
        });
        for comp in &components {
            let Some(mirror) = &comp.mirror else {
                continue;
            };
            if has_predicted_hook {
                return Err(format!(
                    "mod.toml `[components.{}].mirror` is not allowed on mods with predicted hooks (`kjk_move_tick` or `kjk_eval_move`)",
                    comp.id
                ));
            }
            if mirror.from == comp.id {
                return Err(format!(
                    "mod.toml `[components.{}].mirror.from` cannot reference itself",
                    comp.id
                ));
            }
            let Some(src) = components.iter().find(|c| c.id == mirror.from) else {
                return Err(format!(
                    "mod.toml `[components.{}].mirror.from` names {:?}, which is not declared in `[components]`",
                    comp.id, mirror.from
                ));
            };
            if src.sync != ModComponentSync::AuthorityOnly {
                return Err(format!(
                    "mod.toml `[components.{}].mirror.from` ({:?}) must have `sync = \"authority_only\"`",
                    comp.id, mirror.from
                ));
            }
            if src.size != comp.size {
                return Err(format!(
                    "mod.toml `[components.{}].mirror` size ({:?}) must match source {:?} ({:?})",
                    comp.id, comp.size, src.id, src.size
                ));
            }
        }

        let view_wasm = match doc.get("view_wasm") {
            None => None,
            Some(item) => Some(view_wasm_section(item)?),
        };
        if capabilities.view_look_steer && !capabilities.view_wasm {
            return Err(
                "mod.toml has `capabilities.view_look_steer = true` but `capabilities.view_wasm` is not true"
                    .to_string(),
            );
        }
        match (capabilities.view_wasm, view_wasm.is_some()) {
            (true, false) => {
                return Err(
                    "mod.toml has `capabilities.view_wasm = true` but no `[view_wasm]` section"
                        .to_string(),
                );
            }
            (false, true) => {
                return Err(
                    "mod.toml has a `[view_wasm]` section but `capabilities.view_wasm` is not true"
                        .to_string(),
                );
            }
            _ => {}
        }

        let kv = match doc.get("kv") {
            None => None,
            Some(item) => Some(kv_section(item)?),
        };
        if kv.is_some() && !capabilities.kv {
            return Err(
                "mod.toml has a `[kv]` section but `capabilities.kv` is not true".to_string(),
            );
        }

        let scripts = match doc.get("scripts") {
            None => None,
            Some(item) => Some(scripts_section(item)?),
        };
        match (capabilities.scripts, scripts.is_some()) {
            (true, false) => {
                return Err(
                    "mod.toml has `capabilities.scripts = true` but no `[scripts]` section"
                        .to_string(),
                );
            }
            (false, true) => {
                return Err(
                    "mod.toml has a `[scripts]` section but `capabilities.scripts` is not true"
                        .to_string(),
                );
            }
            _ => {}
        }

        let sim = match doc.get("sim") {
            None => None,
            Some(item) => Some(sim_section(item)?),
        };
        match (capabilities.sim_replace, sim.is_some()) {
            (true, false) => {
                return Err(
                    "mod.toml has `capabilities.sim_replace = true` but no `[sim]` section"
                        .to_string(),
                );
            }
            (false, true) => {
                return Err(
                    "mod.toml has a `[sim]` section but `capabilities.sim_replace` is not true"
                        .to_string(),
                );
            }
            _ => {}
        }
        if sim.is_some() && !sim_api {
            return Err(format!(
                "mod.toml has a `[sim]` section, which needs `[mod].engine_api = \"{SIM_REPLACE_ENGINE_API}\"` or newer"
            ));
        }
        let (client_provides, client_hud_slots) = match doc.get("client") {
            None => (Vec::new(), Vec::new()),
            Some(item) => client_section(item, sim.as_ref())?,
        };

        let presentation = match doc.get("presentation") {
            None => None,
            Some(item) => Some(presentation_section(item)?),
        };
        if presentation.is_some() && !sim_api {
            return Err(format!(
                "mod.toml has a `[presentation]` section, which needs `[mod].engine_api = \"{SIM_REPLACE_ENGINE_API}\"` or newer"
            ));
        }

        let settings = match doc.get("settings") {
            None => Vec::new(),
            Some(item) => settings_section(item)?,
        };

        let controls = match doc.get("controls") {
            None => None,
            Some(item) => Some(controls_section(item)?),
        };
        if controls.is_some() && api < EngineApi::of(CONTROLS_ENGINE_API) {
            return Err(format!(
                "mod.toml has a `[controls]` section, which needs `[mod].engine_api = \"{CONTROLS_ENGINE_API}\"` or newer"
            ));
        }
        let mut controls = controls;
        match &mut controls {
            Some(own) => own.shorter.extend(
                (inputs.iter())
                    .filter(|input| !input.shorter.is_empty())
                    .map(|input| (input.name.clone(), input.shorter.clone())),
            ),
            None => {
                if let Some(input) = inputs.iter().find(|input| !input.shorter.is_empty()) {
                    return Err(format!(
                        "mod.toml `[inputs.{}].name` has shorter wordings, which need a `[controls]` section",
                        input.id
                    ));
                }
            }
        }
        // Only a combat mode's controls have bindings of their own.
        if let Some(own) = &controls
            && !(own.gamepad.is_empty()
                && own.keys.is_empty()
                && own.presets.iter().all(|preset| !preset.mode.is_empty())
                && own.about.is_empty()
                && own.guns.is_none()
                && own.gamepad_guns.is_empty()
                && own.names.is_empty())
            && !sim.as_ref().is_some_and(|sim| sim.switchable)
        {
            return Err(
                "mod.toml has `[controls].about`, `[controls].guns`, `[controls.gamepad]`, `[controls.gamepad_guns]`, `[controls.keys]`, `[controls.names]` or `[[controls.presets]]`, which only a combat mode (`[sim]` with `switchable = true`) may have; a mod's own inputs have `default_gamepad` and `default_key`, and a preset for another mode names it with `mode`"
                    .to_string(),
            );
        }
        if let Some(own) = &controls
            && own.guns != Some(true)
            && !(own.gamepad_guns.is_empty()
                && own
                    .presets
                    .iter()
                    .all(|preset| !preset.mode.is_empty() || preset.gamepad_guns.is_empty())
                && !(sim.as_ref().is_some_and(|sim| sim.switchable)
                    && inputs
                        .iter()
                        .any(|input| input.default_gamepad_guns.is_some())))
        {
            return Err(
                "mod.toml has buttons for guns (`gamepad_guns` or `default_gamepad_guns`), which need `guns = true` in `[controls]`"
                    .to_string(),
            );
        }
        if controls.as_ref().is_some_and(|own| !own.set.is_empty()) && inputs.is_empty() {
            return Err(
                "mod.toml has a `[controls]` section but no `[inputs.<id>]` entries for it to show"
                    .to_string(),
            );
        }

        // Only presets mean the same in both games: a file, a rule or an input is
        // one game's. Beside the presets there is room only for the sections
        // that say what the mod is, what it needs and where it loads.
        let sections_alone = doc.iter().all(|(key, _)| {
            matches!(
                key,
                "mod" | "controls" | "capabilities" | "requires" | "optional_requires" | "order"
            )
        });
        let presets_alone = controls.as_ref().is_some_and(|own| own.set.is_empty())
            && capabilities == ModCapabilities::default()
            && replaces.is_empty()
            && overrides.is_empty()
            && sections_alone;
        if any_game && !presets_alone {
            return Err(format!(
                "mod.toml `[mod].game = \"{BOTH_GAMES}\"` is for a mod with nothing but `[[controls.presets]]` that each have a `mode`; any other mod is for one game"
            ));
        }

        let streaming = match doc.get("streaming") {
            None => StreamingSection::default(),
            Some(item) => {
                let tbl = item
                    .as_table_like()
                    .ok_or_else(|| "`[streaming]` must be a table".to_string())?;
                let mut section = StreamingSection::default();
                for (k, v) in tbl.iter() {
                    match k {
                        "multi_cell" => {
                            section.multi_cell = v.as_bool().ok_or_else(|| {
                                "`[streaming].multi_cell` must be a bool".to_string()
                            })?;
                        }
                        other => {
                            return Err(format!(
                                "unknown key {other:?} in `[streaming]` section of mod.toml"
                            ));
                        }
                    }
                }
                section
            }
        };

        Ok(ModManifest {
            id,
            name,
            version,
            schema_version,
            redistributable,
            game,
            any_game,
            tier,
            engine_api,
            authors,
            description,
            license,
            repository,
            requires_mods,
            requires_interfaces,
            optional_requires_interfaces,
            provides,
            overrides,
            conflicts,
            after,
            before,
            optional_after,
            capabilities,
            replaces,
            wasm,
            view_wasm,
            inputs,
            components,
            kv,
            scripts,
            sim,
            client_provides,
            client_hud_slots,
            presentation,
            settings,
            controls,
            streaming,
        })
    }

    /// Reads and validates a `mod.toml` manifest file on disk.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let failed = |err: &dyn fmt::Display| format!("failed reading {}: {err}", path.display());
        let bytes = path.metadata().map_err(|err| failed(&err))?.len();
        crate::limits::text_files_checked([("mod.toml", bytes)]).map_err(|err| failed(&err))?;
        let src = fs::read_to_string(path).map_err(|err| failed(&err))?;
        Self::from_toml(&src).map_err(|err| format!("{}: {err}", path.display()))
    }
}

/// The longest mod ID, in bytes. A mod's ID can reach co-op messages,
/// whose texts are at most 128 bytes (`net::wire::MAX_TEXT`), and a refusal
/// of a peer's game data, whose group names are at most 96 bytes. With 64
/// bytes, an ID and a prefix such as `wasm/` fit in both.
pub const MOST_MOD_ID_BYTES: usize = 64;

/// The longest version of a mod, in bytes.
pub const MOST_VERSION_BYTES: usize = 32;

/// Refuses a version that kjk does not put into a file name or into an answer
/// to an AI. A version has letters, digits, `.`, `-`, `+` and `_`, no `..`,
/// and at most `MOST_VERSION_BYTES` bytes. A profile still loads a mod with
/// another version, because older mods have such versions.
pub fn validate_mod_version(version: &str) -> Result<(), String> {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+' | b'_');
    if version.is_empty()
        || version.len() > MOST_VERSION_BYTES
        || version.contains("..")
        || !version.bytes().all(allowed)
    {
        return Err(format!(
            "mod.toml `[mod].version` is {version:?}. A version may have letters, digits, `.`, `-`, `+` and `_`, at most {MOST_VERSION_BYTES} of them, and no `..`. An example is \"1.0.0\""
        ));
    }
    Ok(())
}

/// The longest short name of a licence, in bytes.
const MOST_LICENSE_BYTES: usize = 64;

/// Refuses a licence that is not a short name. A short name has letters,
/// digits, `.`, `-` and `+`, at least one letter, and at most
/// `MOST_LICENSE_BYTES` bytes. The names of the SPDX list have only these. The
/// text of the licence belongs in a file of the mod and not in `mod.toml`.
fn validate_license(license: &str) -> Result<(), String> {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+');
    let letter = license.bytes().any(|b| b.is_ascii_alphabetic());
    if !letter || license.len() > MOST_LICENSE_BYTES || !license.bytes().all(allowed) {
        return Err(format!(
            "mod.toml `[mod].license` is {license:?}. It is the short name of a licence, such as \"MIT\" or \"CC-BY-4.0\". It may have letters, digits, `.`, `-` and `+`, and at most {MOST_LICENSE_BYTES} of them"
        ));
    }
    Ok(())
}

/// The longest web address of a repository, in bytes.
const MOST_REPOSITORY_BYTES: usize = 200;

/// Refuses an address of a repository that is not a plain `https` address. The
/// address has a host with a dot, and only letters, digits and `-._~/%:`. It
/// has no `@`, so it never has a name or a password for a login in it, and it
/// has at most `MOST_REPOSITORY_BYTES` bytes.
fn validate_repository(address: &str) -> Result<(), String> {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"-._~/%:".contains(&b);
    let host = (address.strip_prefix("https://"))
        .and_then(|rest| rest.split(['/', ':']).next())
        .filter(|host| host.split('.').count() > 1 && host.split('.').all(|part| !part.is_empty()));
    if host.is_none() || address.len() > MOST_REPOSITORY_BYTES || !address.bytes().all(allowed) {
        return Err(format!(
            "mod.toml `[mod].repository` is {address:?}. It is the web address of the mod's repository, such as \"https://github.com/name/my-mod\". It starts with https://, it has no login in it, and it has at most {MOST_REPOSITORY_BYTES} letters"
        ));
    }
    Ok(())
}

/// The name of the package of the mod `manifest`, such as
/// `my-mod-1.0.0.kjkmod`. The ID and the version are checked first, so the
/// name is always the name of one file and never a path.
pub fn package_name(manifest: &ModManifest) -> Result<String, String> {
    validate_mod_version(&manifest.version)?;
    let id = validate_mod_id(&manifest.id)?;
    Ok(format!("{id}-{}.kjkmod", manifest.version))
}

/// Validates and lowercases a mod identifier (`[a-z0-9._-]`, at most
/// `MOST_MOD_ID_BYTES` bytes).
pub fn validate_mod_id(raw: &str) -> Result<String, String> {
    let id = raw.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("mod id must be non-empty".to_string());
    }
    if id.len() > MOST_MOD_ID_BYTES {
        return Err(format!(
            "mod id {raw:?} is {} bytes long, and a mod id may be at most {MOST_MOD_ID_BYTES} bytes",
            id.len()
        ));
    }
    if id.starts_with('.') || id.ends_with('.') || id.starts_with('-') || id.ends_with('-') {
        return Err(format!(
            "mod id {raw:?} cannot start or end with `.` or `-`"
        ));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(format!(
            "mod id {raw:?} may contain only ASCII letters, digits, `.`, `_`, and `-`"
        ));
    }
    Ok(id)
}

/// Parses `[provides]` (either `[[provides]]` array of tables or `[provides]` map).
fn provides_section(item: &Item) -> Result<Vec<ProvidedInterface>, String> {
    let mut out = Vec::new();
    if let Some(arr) = item.as_array_of_tables() {
        for tbl in arr.iter() {
            for (k, _) in tbl.iter() {
                if !matches!(k, "interface" | "overridable") {
                    return Err(format!("unknown key `{k}` in `[[provides]]`"));
                }
            }
            let raw = required_str(tbl, "interface", "[[provides]]")?;
            let interface = crate::id::validate_interface_id(&raw)?;
            let overridable = match tbl.get("overridable") {
                None => false,
                Some(v) => v.as_bool().ok_or_else(|| {
                    "mod.toml `[[provides]].overridable` must be a boolean".to_string()
                })?,
            };
            out.push(ProvidedInterface {
                interface,
                overridable,
            });
        }
        return Ok(out);
    }
    if let Some(tbl) = item.as_table_like() {
        for (raw_iface, val) in tbl.iter() {
            let interface = crate::id::validate_interface_id(raw_iface)?;
            let overridable = if let Some(b) = val.as_bool() {
                if !b {
                    continue;
                }
                false
            } else if let Some(sub) = val.as_table_like() {
                for (k, _) in sub.iter() {
                    if k != "overridable" {
                        return Err(format!("unknown key `{k}` in `[provides.{raw_iface}]`"));
                    }
                }
                match sub.get("overridable") {
                    None => false,
                    Some(v) => v.as_bool().ok_or_else(|| {
                        format!("mod.toml `[provides.{raw_iface}].overridable` must be a boolean")
                    })?,
                }
            } else {
                return Err(format!(
                    "mod.toml `[provides.{raw_iface}]` must be `true` or `{{ overridable = ... }}`"
                ));
            };
            out.push(ProvidedInterface {
                interface,
                overridable,
            });
        }
        return Ok(out);
    }
    Err("mod.toml `[provides]` must be a table or array of tables".to_string())
}

/// Reads and checks a `[kv]` section (PR 4.3).
fn kv_section(item: &Item) -> Result<ModKvSpec, String> {
    const MAX_KV_BYTES_PER_MOD: usize = 32 * 1024;
    const MAX_KV_KEYS_PER_MOD: usize = 256;
    const MAX_ALL_PEERS_KV_BYTES_PER_MOD: usize = 1024;

    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[kv]` must be a table".to_string())?;
    for (key, _) in tbl.iter() {
        if !matches!(
            key,
            "max_bytes" | "max_keys" | "all_peers_max_bytes" | "exported_prefixes"
        ) {
            return Err(format!("unknown key `{key}` in `[kv]`"));
        }
    }
    let parse_usize = |key: &str, default: usize, limit: usize| -> Result<usize, String> {
        match tbl.get(key) {
            None => Ok(default),
            Some(v) => {
                let raw = v.as_integer().ok_or_else(|| {
                    format!("mod.toml `[kv].{key}` must be a non-negative integer")
                })?;
                if raw < 0 || (raw as usize) > limit {
                    return Err(format!(
                        "mod.toml `[kv].{key}` = {raw} out of range 0..={limit}"
                    ));
                }
                Ok(raw as usize)
            }
        }
    };
    let max_bytes = parse_usize("max_bytes", MAX_KV_BYTES_PER_MOD, MAX_KV_BYTES_PER_MOD)?;
    let max_keys = parse_usize("max_keys", MAX_KV_KEYS_PER_MOD, MAX_KV_KEYS_PER_MOD)?;
    let all_peers_max_bytes = parse_usize(
        "all_peers_max_bytes",
        MAX_ALL_PEERS_KV_BYTES_PER_MOD.min(max_bytes),
        MAX_ALL_PEERS_KV_BYTES_PER_MOD,
    )?;
    if all_peers_max_bytes > max_bytes {
        return Err(format!(
            "mod.toml `[kv].all_peers_max_bytes` ({all_peers_max_bytes}) cannot exceed `max_bytes` ({max_bytes})"
        ));
    }
    let exported_prefixes = optional_str_array(tbl, "exported_prefixes", "[kv]", false)?;
    for prefix in &exported_prefixes {
        if prefix.is_empty() || prefix.len() > 128 {
            return Err(format!(
                "mod.toml `[kv].exported_prefixes` entry {prefix:?} must be 1..=128 bytes"
            ));
        }
    }
    Ok(ModKvSpec {
        max_bytes,
        max_keys,
        all_peers_max_bytes,
        exported_prefixes,
    })
}

/// Reads and checks a Tier-2 `[scripts]` section (PR 4.6).
fn scripts_section(item: &Item) -> Result<ScriptsSection, String> {
    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[scripts]` must be a table".to_string())?;
    for (key, _) in tbl.iter() {
        if !matches!(
            key,
            "entry"
                | "priority"
                | "topics"
                | "modules"
                | "triggers"
                | "items"
                | "entities"
                | "quests"
        ) {
            return Err(format!("unknown key `{key}` in `[scripts]`"));
        }
    }
    let entry = required_str(tbl, "entry", "[scripts]")?;
    if !entry.ends_with(".rhai") {
        return Err(format!(
            "mod.toml `[scripts].entry` ({entry:?}) must be a `.rhai` file"
        ));
    }
    if !mod_abi::view::is_safe_mod_rel_path(&entry) {
        return Err(format!(
            "mod.toml `[scripts].entry` ({entry:?}) must be a safe relative path inside the mod folder"
        ));
    }
    let priority = match tbl.get("priority") {
        None => 0,
        Some(v) => {
            let raw = v
                .as_integer()
                .ok_or_else(|| "mod.toml `[scripts].priority` must be an integer".to_string())?;
            i32::try_from(raw)
                .map_err(|_| format!("mod.toml `[scripts].priority` out of i32 range: {raw}"))?
        }
    };
    let topics = optional_str_array(tbl, "topics", "[scripts]", false)?;
    let modules = optional_str_array(tbl, "modules", "[scripts]", true)?;
    let triggers = optional_str_array(tbl, "triggers", "[scripts]", true)?;
    let items = optional_str_array(tbl, "items", "[scripts]", true)?;
    let entities = optional_str_array(tbl, "entities", "[scripts]", true)?;
    let quests = optional_str_array(tbl, "quests", "[scripts]", true)?;
    Ok(ScriptsSection {
        entry,
        priority,
        topics,
        modules,
        triggers,
        items,
        entities,
        quests,
    })
}

/// Reads and checks a `[wasm]` section.
fn wasm_section(item: &Item) -> Result<WasmSection, String> {
    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[wasm]` must be a table".to_string())?;
    for (key, _) in tbl.iter() {
        if !matches!(
            key,
            "module"
                | "hooks"
                | "rules"
                | "rows"
                | "motion_require_feat"
                | "motion_require_component"
        ) {
            return Err(format!("unknown key `{key}` in `[wasm]`"));
        }
    }
    let module = required_str(tbl, "module", "[wasm]")?;
    if !mod_abi::view::is_safe_mod_rel_path(&module) || !module.ends_with(".wasm") {
        return Err(format!(
            "mod.toml `[wasm].module` {module:?} must be a `.wasm` file inside the mod's folder"
        ));
    }
    let hooks_tbl = tbl
        .get("hooks")
        .and_then(Item::as_table_like)
        .ok_or_else(|| "mod.toml `[wasm.hooks]` must be a table of hook functions".to_string())?;
    let mut hooks = Vec::new();
    for (key, val) in hooks_tbl.iter() {
        if !WASM_HOOKS.contains(&key) {
            return Err(format!(
                "unknown hook function `{key}` in `[wasm.hooks]`. The hook functions are {}",
                WASM_HOOKS.join(", ")
            ));
        }
        let priority = val
            .as_integer()
            .and_then(|raw| i32::try_from(raw).ok())
            .ok_or_else(|| format!("mod.toml `[wasm.hooks].{key}` must be an integer priority"))?;
        hooks.push((key.to_string(), priority));
    }
    if hooks.is_empty() {
        return Err("mod.toml `[wasm.hooks]` lists no hook function".to_string());
    }
    hooks.sort_by_key(|(name, _)| WASM_HOOKS.iter().position(|hook| hook == name));
    let rules = optional_str_array(tbl, "rules", "[wasm]", false)?;
    let mut rows = Vec::new();
    for row in optional_str_array(tbl, "rows", "[wasm]", false)? {
        let (table, label) = row
            .split_once('.')
            .filter(|(table, label)| !table.is_empty() && !label.is_empty())
            .ok_or_else(|| {
                format!("mod.toml `[wasm].rows` entry {row:?} must be a table and a label, as `spells.SITH_BLEED`")
            })?;
        rows.push((table.to_ascii_lowercase(), label.to_string()));
    }
    if rules.len() + rows.len() > MOST_WASM_NUMBERS {
        return Err(format!(
            "mod.toml `[wasm]` lists {} rules and rows, and the host passes at most {MOST_WASM_NUMBERS}",
            rules.len() + rows.len()
        ));
    }
    let motion_require_feat = match tbl.get("motion_require_feat") {
        None => None,
        Some(item) => {
            let s = item
                .as_str()
                .ok_or_else(|| {
                    "mod.toml `[wasm].motion_require_feat` must be a string".to_string()
                })?
                .trim();
            if s.is_empty() {
                return Err("mod.toml `[wasm].motion_require_feat` must be non-empty".to_string());
            }
            Some(s.to_string())
        }
    };
    let motion_require_component = match tbl.get("motion_require_component") {
        None => None,
        Some(item) => {
            let s = item
                .as_str()
                .ok_or_else(|| {
                    "mod.toml `[wasm].motion_require_component` must be a string".to_string()
                })?
                .trim();
            if s.is_empty() {
                return Err(
                    "mod.toml `[wasm].motion_require_component` must be non-empty".to_string(),
                );
            }
            Some(s.to_string())
        }
    };
    Ok(WasmSection {
        module,
        hooks,
        rules,
        rows,
        motion_require_feat,
        motion_require_component,
    })
}

/// Reads and checks a `[view_wasm]` section.
fn view_wasm_section(item: &Item) -> Result<ViewWasmSection, String> {
    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[view_wasm]` must be a table".to_string())?;
    for (key, _) in tbl.iter() {
        if !matches!(
            key,
            "module" | "priority" | "components" | "targets" | "notices"
        ) {
            return Err(format!("unknown key `{key}` in `[view_wasm]`"));
        }
    }
    let module = required_str(tbl, "module", "[view_wasm]")?;
    if !mod_abi::view::is_safe_mod_rel_path(&module) || !module.ends_with(".wasm") {
        return Err(format!(
            "mod.toml `[view_wasm].module` {module:?} must be a `.wasm` file inside the mod's folder"
        ));
    }
    let priority = match tbl.get("priority") {
        None => 0,
        Some(v) => v
            .as_integer()
            .and_then(|raw| i32::try_from(raw).ok())
            .ok_or_else(|| "mod.toml `[view_wasm].priority` must be an integer".to_string())?,
    };
    let raw_components = optional_str_array(tbl, "components", "[view_wasm]", true)?;
    let mut components = Vec::with_capacity(raw_components.len());
    for comp in raw_components {
        let Some((raw_mod_id, raw_comp_id)) = comp.split_once(':') else {
            return Err(format!(
                "mod.toml `[view_wasm].components` entry {comp:?} must be `<mod_id>:<component_id>`"
            ));
        };
        let mod_id = validate_mod_id(raw_mod_id)?;
        let comp_id = validate_mod_id(raw_comp_id)?;
        components.push(format!("{mod_id}:{comp_id}"));
    }
    let targets = validate_id_list(optional_str_array(tbl, "targets", "[view_wasm]", true)?)?;
    let notices = validate_id_list(optional_str_array(tbl, "notices", "[view_wasm]", true)?)?;
    let mut seen_notices = std::collections::BTreeSet::new();
    for mod_id in &notices {
        if !seen_notices.insert(mod_id.as_str()) {
            return Err(format!(
                "mod.toml `[view_wasm].notices` lists duplicate mod id {mod_id:?}"
            ));
        }
    }
    Ok(ViewWasmSection {
        module,
        priority,
        components,
        targets,
        notices,
    })
}

/// The `[sim]` section of a `mod.toml` (PR 5.1).
fn sim_section(item: &Item) -> Result<SimSection, String> {
    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[sim]` must be a table".to_string())?;
    for (key, _) in tbl.iter() {
        if !matches!(
            key,
            "replaces" | "locomotion_mode" | "switchable" | "mode_title"
        ) {
            return Err(format!("unknown key `{key}` in `[sim]`"));
        }
    }
    let mut replaces = Vec::new();
    for name in optional_str_array(tbl, "replaces", "[sim]", true)? {
        let stage = SimStageKey::from_key(&name).ok_or_else(|| {
            format!(
                "mod.toml `[sim].replaces` names unknown stage {name:?} (expected one of {})",
                quoted_names(SimStageKey::ALL.map(SimStageKey::as_str))
            )
        })?;
        if replaces.contains(&stage) {
            return Err(format!(
                "mod.toml `[sim].replaces` names the stage {name:?} twice"
            ));
        }
        replaces.push(stage);
    }
    if replaces.is_empty() {
        return Err("mod.toml `[sim].replaces` must name at least one stage".to_string());
    }
    replaces.sort();
    let locomotion_mode = match tbl.get("locomotion_mode") {
        None => LocomotionMode::JaDefault,
        Some(v) => match v.as_str().map(str::trim) {
            Some("ja_default") => LocomotionMode::JaDefault,
            Some("ground_nav") => LocomotionMode::GroundNav,
            _ => {
                return Err(
                    "mod.toml `[sim].locomotion_mode` must be \"ja_default\" or \"ground_nav\""
                        .to_string(),
                );
            }
        },
    };
    let switchable = match tbl.get("switchable") {
        None => false,
        Some(v) => v
            .as_bool()
            .ok_or_else(|| "mod.toml `[sim].switchable` must be a boolean".to_string())?,
    };
    let mode_title = match tbl.get("mode_title") {
        None => None,
        Some(v) => {
            let title = v
                .as_str()
                .map(str::trim)
                .filter(|title| !title.is_empty())
                .ok_or_else(|| {
                    "mod.toml `[sim].mode_title` must be a non-empty string".to_string()
                })?;
            Some(title.to_string())
        }
    };
    Ok(SimSection {
        replaces,
        locomotion_mode,
        switchable,
        mode_title,
    })
}

/// The `[client]` section of a `mod.toml`: the client parts that the mod's
/// mode provides (`provides`). The mod's `[sim]` section is `sim`.
///
/// Only a switchable mod may list a client part, because the engine turns
/// its own part back on when the mode turns off. A mod that provides
/// `"ui.kotor_hud"` must replace `"combat.action"`, because the HUD sends
/// the actions of combat rounds.
fn client_section(
    item: &Item,
    sim: Option<&SimSection>,
) -> Result<(Vec<ClientCapability>, Vec<HudSlotKind>), String> {
    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[client]` must be a table".to_string())?;
    if let Some((key, _)) = tbl
        .iter()
        .find(|(key, _)| !matches!(*key, "provides" | "hud_slots"))
    {
        return Err(format!("unknown key `{key}` in `[client]`"));
    }
    let mut provides = Vec::new();
    for name in optional_str_array(tbl, "provides", "[client]", true)? {
        let caps = ClientCapability::from_key(&name).ok_or_else(|| {
            format!(
                "mod.toml `[client].provides` names unknown capability {name:?} (expected one of {})",
                quoted_names(ClientCapability::ALL.map(ClientCapability::as_str))
            )
        })?;
        if provides.contains(&caps) {
            return Err(format!(
                "mod.toml `[client].provides` names the capability {name:?} twice"
            ));
        }
        provides.push(caps);
    }
    provides.sort();
    if !provides.is_empty() && !sim.is_some_and(|sim| sim.switchable) {
        return Err(
            "mod.toml `[client].provides` needs a `[sim]` section with `switchable = true`, because only a mode that turns off may replace a part of the client"
                .to_string(),
        );
    }
    if provides.contains(&ClientCapability::KotorHud)
        && !sim.is_some_and(|sim| sim.replaces.contains(&SimStageKey::CombatAction))
    {
        return Err(
            "mod.toml `[client].provides` names \"ui.kotor_hud\", which needs `[sim].replaces` to name \"combat.action\", because the HUD sends the actions of combat rounds"
                .to_string(),
        );
    }
    let mut hud_slots = Vec::new();
    for name in optional_str_array(tbl, "hud_slots", "[client]", true)? {
        let kind = HudSlotKind::from_key(&name).ok_or_else(|| {
            format!(
                "mod.toml `[client].hud_slots` names unknown slot kind {name:?} (expected one of {})",
                quoted_names(HudSlotKind::ALL.map(HudSlotKind::as_str))
            )
        })?;
        hud_slots.push(kind);
    }
    if !hud_slots.is_empty() && !provides.contains(&ClientCapability::KotorHud) {
        return Err(
            "mod.toml `[client].hud_slots` needs `[client].provides` to name \"ui.kotor_hud\""
                .to_string(),
        );
    }
    if hud_slots.len() > 6 {
        return Err(format!(
            "mod.toml `[client].hud_slots` lists {} slots (at most 6 supported)",
            hud_slots.len()
        ));
    }
    Ok((provides, hud_slots))
}

/// The `[presentation]` section of a `mod.toml` (PR 5.4).
fn controls_section(item: &Item) -> Result<ControlsSection, String> {
    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[controls]` must be a table".to_string())?;
    for (key, _) in tbl.iter() {
        if !matches!(
            key,
            "set"
                | "about"
                | "leaves_out"
                | "guns"
                | "gamepad"
                | "keys"
                | "notes"
                | "presets"
                | "gamepad_guns"
                | "names"
                | "sections"
        ) {
            return Err(format!("unknown key `{key}` in `[controls]`"));
        }
    }
    let mut shorter = Vec::new();
    // Presets for other modes alone need no set of controls of the mod's own.
    let presets_alone = tbl.get("presets").is_some() && tbl.iter().all(|(key, _)| key == "presets");
    let set = if presets_alone {
        String::new()
    } else {
        control_named(tbl.get("set"), CONTROL_SET_LONGEST, &mut shorter).ok_or_else(|| {
            format!(
                "mod.toml `[controls].set` must be a name of 1 to {CONTROL_SET_LONGEST} characters, or {WORDINGS}"
            )
        })?
    };
    let presets = control_presets(tbl.get("presets"), &mut shorter)?;
    if presets_alone && presets.iter().any(|preset| preset.mode.is_empty()) {
        return Err(format!(
            "mod.toml each `[[controls.presets]]` of a mod with no `[controls].set` must name the `mode` it is for: \"{CONTROL_MODE_JA}\", \"{CONTROL_MODE_CLASSIC}\" or the ID of a mod's combat mode"
        ));
    }
    let leaves_out = match tbl.get("leaves_out") {
        None => LeavesOut::Unsaid,
        Some(item) if item.as_str() == Some("all") => LeavesOut::All,
        Some(item) => {
            let names = item.as_array().and_then(|array| {
                (array.iter())
                    .map(|name| {
                        name.as_str()
                            .map(str::trim)
                            .filter(|name| control_name(name))
                            .map(str::to_string)
                    })
                    .collect::<Option<Vec<String>>>()
            });
            match names {
                Some(names) => LeavesOut::These(names),
                None => {
                    return Err(
                        "mod.toml `[controls].leaves_out` must be \"all\" or a list of control names such as \"jump\""
                            .to_string(),
                    );
                }
            }
        }
    };
    let guns = (tbl.get("guns"))
        .map(|item| {
            (item.as_bool())
                .ok_or_else(|| "mod.toml `[controls].guns` must be a boolean".to_string())
        })
        .transpose()?;
    let about = match tbl.get("about") {
        None => Vec::new(),
        Some(item) => control_about(item).ok_or_else(|| {
            format!(
                "mod.toml `[controls].about` must be 1 to {} characters, or a list of up to {}, longest first and each up to {}, the last of 1 to {}",
                CONTROL_PRESET_LONGEST.1,
                CONTROL_ABOUT_MOST.0,
                CONTROL_ABOUT_MOST.1,
                CONTROL_PRESET_LONGEST.1
            )
        })?,
    };
    Ok(ControlsSection {
        set,
        about,
        leaves_out,
        guns,
        gamepad: control_defaults(tbl.get("gamepad"), "gamepad")?,
        gamepad_guns: control_defaults(tbl.get("gamepad_guns"), "gamepad_guns")?,
        keys: control_defaults(tbl.get("keys"), "keys")?,
        names: control_names(tbl.get("names"), &mut shorter)?,
        notes: control_notes(tbl.get("notes"), &mut shorter)?,
        presets,
        sections: control_sections(tbl.get("sections"), &mut shorter)?,
        shorter,
    })
}

/// Whether `name` may be a control's settings name (`jump`, `quick_save`), or
/// the ID of one of the mod's inputs, which may have `-` and `.` too
/// (`validate_mod_id`).
fn control_name(name: &str) -> bool {
    !name.is_empty()
        && (name.chars())
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.'))
}

/// `[controls.gamepad]` or `[controls.keys]`: each control's name with the
/// button or key it has by default.
fn control_defaults(item: Option<&Item>, table: &str) -> Result<Vec<(String, String)>, String> {
    let Some(item) = item else {
        return Ok(Vec::new());
    };
    let tbl = (item.as_table_like())
        .ok_or_else(|| format!("mod.toml `[controls.{table}]` must be a table"))?;
    (tbl.iter())
        .map(|(name, bound)| {
            let bound = bound.as_str().map(str::trim).filter(|bound| !bound.is_empty());
            match bound {
                Some(bound) if control_name(name) => Ok((name.to_string(), bound.to_string())),
                _ => Err(format!(
                    "mod.toml `[controls.{table}].{name}` must be a control name such as `map` with a binding in quotes (\"none\" for none)"
                )),
            }
        })
        .collect()
}

/// `words` trimmed, where they are 1 to `most` characters on one line.
fn control_words(words: Option<&str>, most: usize) -> Option<String> {
    (words.map(str::trim))
        .filter(|words| !words.is_empty() && words.chars().count() <= most)
        .filter(|words| !words.chars().any(char::is_control))
        .map(str::to_string)
}

/// What a name's list of wordings must be, in an error's words.
const WORDINGS: &str = "a list of up to 4 wordings, each shorter than the one before";

/// A name's wordings: one, or a list of up to `CONTROL_WORDINGS_MOST`, each of
/// 1 to `most` characters and shorter than the one before; the first apart from
/// the rest. The menu shows the longest there is room for. None where it is
/// neither.
fn control_wordings(item: Option<&Item>, most: usize) -> Option<(String, Vec<String>)> {
    let item = item?;
    let words: Vec<String> = match item.as_array() {
        Some(list) => (list.iter())
            .map(|words| control_words(words.as_str(), most))
            .collect::<Option<_>>()?,
        None => vec![control_words(item.as_str(), most)?],
    };
    let shrinks = (words.windows(2)).all(|pair| pair[1].chars().count() < pair[0].chars().count());
    if words.len() > CONTROL_WORDINGS_MOST || !shrinks {
        return None;
    }
    let mut words = words.into_iter();
    Some((words.next()?, words.collect()))
}

/// The name `item` in full (`control_wordings`), its shorter wordings added to
/// `shorter`, by it.
fn control_named(
    item: Option<&Item>,
    most: usize,
    shorter: &mut Vec<(String, Vec<String>)>,
) -> Option<String> {
    let (name, rest) = control_wordings(item, most)?;
    if !rest.is_empty() {
        shorter.push((name.clone(), rest));
    }
    Some(name)
}

/// `[controls.names]`: what the set calls the game's own controls.
fn control_names(
    item: Option<&Item>,
    shorter: &mut Vec<(String, Vec<String>)>,
) -> Result<Vec<(String, String)>, String> {
    let Some(item) = item else {
        return Ok(Vec::new());
    };
    let tbl = (item.as_table_like())
        .ok_or_else(|| "mod.toml `[controls.names]` must be a table".to_string())?;
    (tbl.iter())
        .map(|(name, words)| {
            let most = names_longest(name);
            (control_named(Some(words), most, shorter).filter(|_| control_name(name)))
                .map(|words| (name.to_string(), words))
                .ok_or_else(|| {
                    format!(
                        "mod.toml `[controls.names].{name}` must be a control name such as `map` with 1 to {most} characters, or {WORDINGS}"
                    )
                })
        })
        .collect()
}

/// A preset's `about`: its words, or a list of wordings, the longest first
/// (`CONTROL_ABOUT_MOST`), the last short enough for the smallest window
/// (`CONTROL_PRESET_LONGEST`). None where it is neither.
fn control_about(item: &Item) -> Option<Vec<String>> {
    let (most, longest) = CONTROL_ABOUT_MOST;
    let wordings: Vec<Option<&str>> = match item.as_array() {
        Some(list) => list.iter().map(|words| words.as_str()).collect(),
        None => vec![item.as_str()],
    };
    let last = wordings.len().checked_sub(1).filter(|last| *last < most)?;
    (wordings.into_iter().enumerate())
        .map(|(at, words)| {
            let most = if at == last {
                CONTROL_PRESET_LONGEST.1
            } else {
                longest
            };
            control_words(words, most)
        })
        .collect()
}

/// `[[controls.presets]]`: each with its `name`, what it is `about` and its
/// `gamepad` table.
fn control_presets(
    item: Option<&Item>,
    shorter: &mut Vec<(String, Vec<String>)>,
) -> Result<Vec<ControlPreset>, String> {
    let Some(item) = item else {
        return Ok(Vec::new());
    };
    let (name_most, about_most) = CONTROL_PRESET_LONGEST;
    let wrong = || {
        format!(
            "mod.toml each `[[controls.presets]]` must have a `name` of 1 to {name_most} characters, or {CONTROL_SHARED_LONGEST} with a `mode` (or {WORDINGS}), an `about` of 1 to {about_most} (or a list of up to {}, longest first and each up to {}, the last of 1 to {about_most}) and a `gamepad` table, may have a `gamepad_guns` table and the `mode` it is for, and has nothing else",
            CONTROL_ABOUT_MOST.0, CONTROL_ABOUT_MOST.1
        )
    };
    let tables = item.as_array_of_tables().ok_or_else(wrong)?;
    (tables.iter())
        .map(|table| {
            let about = (table.get("about").and_then(control_about)).ok_or_else(wrong)?;
            if !(table.iter()).all(|(key, _)| {
                matches!(key, "name" | "about" | "mode" | "gamepad" | "gamepad_guns")
            }) {
                return Err(wrong());
            }
            let mode: String = match table.get("mode") {
                None => String::new(),
                Some(mode) => (mode.as_str().map(validate_mod_id))
                    .and_then(Result::ok)
                    .ok_or_else(wrong)?,
            };
            let longest = if mode.is_empty() {
                name_most
            } else {
                CONTROL_SHARED_LONGEST
            };
            Ok(ControlPreset {
                mode,
                name: control_named(table.get("name"), longest, shorter).ok_or_else(wrong)?,
                about,
                gamepad: control_defaults(
                    Some(table.get("gamepad").ok_or_else(wrong)?),
                    "presets.gamepad",
                )?,
                gamepad_guns: control_defaults(table.get("gamepad_guns"), "presets.gamepad_guns")?,
            })
        })
        .collect()
}

/// `[[controls.sections]]`: each with its `name` and its `controls`.
fn control_sections(
    item: Option<&Item>,
    shorter: &mut Vec<(String, Vec<String>)>,
) -> Result<Vec<ControlSection>, String> {
    let Some(item) = item else {
        return Ok(Vec::new());
    };
    let wrong = || {
        format!(
            "mod.toml each `[[controls.sections]]` must have a `name` of 1 to {CONTROL_SECTION_LONGEST} characters (or {WORDINGS}) and a list of `controls` such as [\"jump\"], and nothing else"
        )
    };
    let tables = item.as_array_of_tables().ok_or_else(wrong)?;
    (tables.iter())
        .map(|table| {
            if !(table.iter()).all(|(key, _)| matches!(key, "name" | "controls")) {
                return Err(wrong());
            }
            let name = control_named(table.get("name"), CONTROL_SECTION_LONGEST, shorter);
            let controls = table
                .get("controls")
                .and_then(Item::as_array)
                .and_then(|array| {
                    (array.iter())
                        .map(|control| {
                            control
                                .as_str()
                                .map(str::trim)
                                .filter(|name| control_name(name))
                        })
                        .map(|control| control.map(str::to_string))
                        .collect::<Option<Vec<String>>>()
                });
            let (name, controls) = name.zip(controls).ok_or_else(wrong)?;
            if controls.is_empty() {
                return Err(wrong());
            }
            Ok(ControlSection { name, controls })
        })
        .collect()
}

/// `[[controls.notes]]`: each with what it is `on` and its `text`.
fn control_notes(
    item: Option<&Item>,
    shorter: &mut Vec<(String, Vec<String>)>,
) -> Result<Vec<ControlNote>, String> {
    let Some(item) = item else {
        return Ok(Vec::new());
    };
    let wrong = || {
        format!(
            "mod.toml each `[[controls.notes]]` must have `on`, a button or a control's name, and `text` of 1 to {CONTROL_NOTE_LONGEST} characters (or {WORDINGS}), and nothing else"
        )
    };
    let tables: Vec<&dyn TableLike> = if let Some(tables) = item.as_array_of_tables() {
        tables.iter().map(|table| table as &dyn TableLike).collect()
    } else {
        (item.as_array().ok_or_else(wrong)?.iter())
            .map(|value| value.as_inline_table().map(|table| table as &dyn TableLike))
            .collect::<Option<_>>()
            .ok_or_else(wrong)?
    };
    (tables.into_iter())
        .map(|table| {
            let known = table.iter().all(|(key, _)| matches!(key, "on" | "text"));
            let on = control_words(table.get("on").and_then(Item::as_str), usize::MAX);
            let text = control_named(table.get("text"), CONTROL_NOTE_LONGEST, shorter);
            (on.zip(text).filter(|_| known))
                .map(|(on, text)| ControlNote { on, text })
                .ok_or_else(wrong)
        })
        .collect()
}

fn presentation_section(item: &Item) -> Result<PresentationSection, String> {
    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[presentation]` must be a table".to_string())?;
    for (key, _) in tbl.iter() {
        if !matches!(key, "anim_driver") {
            return Err(format!("unknown key `{key}` in `[presentation]`"));
        }
    }
    let anim_driver = match tbl.get("anim_driver") {
        None => AnimDriver::JaHybrid,
        Some(v) => match v.as_str().map(str::trim) {
            Some("ja_hybrid") => AnimDriver::JaHybrid,
            Some("odyssey_native") => AnimDriver::OdysseyNative,
            _ => {
                return Err(
                    "mod.toml `[presentation].anim_driver` must be \"ja_hybrid\" or \"odyssey_native\""
                        .to_string(),
                );
            }
        },
    };
    Ok(PresentationSection { anim_driver })
}

fn inputs_section(item: &Item, sim_api: bool) -> Result<Vec<ModInputSpec>, String> {
    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[inputs]` must be a table".to_string())?;
    let mut out = Vec::new();
    for (raw_id, entry) in tbl.iter() {
        let id = validate_mod_id(raw_id)?;
        let section = format!("[inputs.{id}]");
        let sub = entry
            .as_table_like()
            .ok_or_else(|| format!("mod.toml `{section}` must be a table"))?;
        for (key, _) in sub.iter() {
            if !matches!(
                key,
                "name"
                    | "default_key"
                    | "default_gamepad"
                    | "default_gamepad_guns"
                    | "kind"
                    | "power"
                    | "tag"
                    | "during_pause"
                    | "pause_policy"
            ) {
                return Err(format!("unknown key `{key}` in `{section}`"));
            }
        }
        // One wording, or a list of them, the longest first.
        let (name, shorter) = if sub.get("name").is_some_and(Item::is_array) {
            control_wordings(sub.get("name"), usize::MAX)
                .ok_or_else(|| format!("mod.toml `{section}.name` must be {WORDINGS}"))?
        } else {
            (required_str(sub, "name", &section)?, Vec::new())
        };
        let default_key = match sub.get("default_key") {
            None => String::new(),
            Some(v) => v
                .as_str()
                .ok_or_else(|| format!("mod.toml `{section}.default_key` must be a string"))?
                .trim()
                .to_string(),
        };
        let buttons = |key: &str| match sub.get(key) {
            None => Ok(None),
            Some(v) => {
                let s = v
                    .as_str()
                    .ok_or_else(|| format!("mod.toml `{section}.{key}` must be a string"))?
                    .trim()
                    .to_string();
                Ok::<_, String>((!s.is_empty()).then_some(s))
            }
        };
        let default_gamepad = buttons("default_gamepad")?;
        let default_gamepad_guns = buttons("default_gamepad_guns")?;
        let kind_str = required_str(sub, "kind", &section)?;
        if kind_str != "action" && sub.get("pause_policy").is_some() {
            return Err(format!(
                "mod.toml `{section}` with kind = {kind_str:?} cannot set `pause_policy`"
            ));
        }
        let kind = match kind_str.as_str() {
            "held" => {
                if sub.get("power").is_some()
                    || sub.get("tag").is_some()
                    || sub.get("during_pause").is_some()
                {
                    return Err(format!(
                        "mod.toml `{section}` with kind = \"held\" cannot set `power`, `tag`, or `during_pause`"
                    ));
                }
                ModInputKind::Held
            }
            "cast" => {
                if sub.get("tag").is_some() || sub.get("during_pause").is_some() {
                    return Err(format!(
                        "mod.toml `{section}` with kind = \"cast\" cannot set `tag` or `during_pause`"
                    ));
                }
                let power = required_str(sub, "power", &section)?;
                ModInputKind::Cast { power }
            }
            "action" => {
                if sub.get("power").is_some() {
                    return Err(format!(
                        "mod.toml `{section}` with kind = \"action\" cannot set `power`"
                    ));
                }
                let tag_raw = sub.get("tag").and_then(|v| v.as_integer()).ok_or_else(|| {
                    format!("mod.toml `{section}` with kind = \"action\" requires integer `tag`")
                })?;
                let tag = u16::try_from(tag_raw)
                    .map_err(|_| format!("mod.toml `{section}.tag` out of u16 range: {tag_raw}"))?;
                let during_pause = match sub.get("during_pause") {
                    None => None,
                    Some(v) => Some(v.as_bool().ok_or_else(|| {
                        format!("mod.toml `{section}.during_pause` must be a boolean")
                    })?),
                };
                let pause_policy = match (sub.get("pause_policy"), during_pause) {
                    (Some(_), Some(_)) => {
                        return Err(format!(
                            "mod.toml `{section}` cannot set both `pause_policy` and `during_pause`"
                        ));
                    }
                    (Some(v), None) => {
                        if !sim_api {
                            return Err(format!(
                                "mod.toml `{section}.pause_policy` needs `[mod].engine_api = \"{SIM_REPLACE_ENGINE_API}\"` or newer"
                            ));
                        }
                        v.as_str()
                            .map(str::trim)
                            .and_then(ActionPausePolicy::from_key)
                            .ok_or_else(|| {
                                format!(
                                    "mod.toml `{section}.pause_policy` must be \"buffer\", \"run_zero_dt\" or \"resume\""
                                )
                            })?
                    }
                    (None, Some(true)) => ActionPausePolicy::RunZeroDt,
                    (None, Some(false) | None) => ActionPausePolicy::BufferUntilResume,
                };
                ModInputKind::Action { tag, pause_policy }
            }
            "view" => {
                if sub.get("power").is_some() || sub.get("during_pause").is_some() {
                    return Err(format!(
                        "mod.toml `{section}` with kind = \"view\" cannot set `power` or `during_pause`"
                    ));
                }
                let tag_raw = sub.get("tag").and_then(|v| v.as_integer()).ok_or_else(|| {
                    format!(
                        "mod.toml `{section}` with kind = \"view\" requires integer `tag` (0..64)"
                    )
                })?;
                if !(0..64).contains(&tag_raw) {
                    return Err(format!(
                        "mod.toml `{section}.tag` for kind = \"view\" must be in 0..64, got {tag_raw}"
                    ));
                }
                ModInputKind::View {
                    tag: tag_raw as u16,
                }
            }
            other => {
                return Err(format!(
                    "mod.toml `{section}.kind` has unknown value {other:?} (expected \"held\", \"cast\", \"action\", or \"view\")"
                ));
            }
        };
        out.push(ModInputSpec {
            id,
            name,
            shorter,
            default_key,
            default_gamepad,
            default_gamepad_guns,
            kind,
        });
    }
    Ok(out)
}

/// How many bytes of a row one of its places takes.
const PLACE_BYTES: u16 = 12;

/// Reads `places` of a component: the bytes at which the places of a row begin.
fn component_places(
    item: &Item,
    section: &str,
    size: ModComponentSize,
    lifetime: ModComponentLifetime,
) -> Result<Vec<u16>, String> {
    let (ModComponentSize::Fixed(bytes) | ModComponentSize::Variable(bytes)) = size;
    let list = item
        .as_array()
        .ok_or_else(|| format!("mod.toml `{section}.places` must be a list of byte offsets"))?;
    if lifetime == ModComponentLifetime::Game && !list.is_empty() {
        return Err(format!(
            "mod.toml `{section}` lasts the whole game, so its rows belong to no area and cannot store places"
        ));
    }
    let fits = |at: &u16| (at.checked_add(PLACE_BYTES)).is_some_and(|end| end <= bytes);
    let offset = |value: &toml_edit::Value| {
        let at = value.as_integer().and_then(|at| u16::try_from(at).ok());
        at.filter(fits).ok_or_else(|| {
            format!(
                "mod.toml `{section}.places` has {value}, but a place takes {PLACE_BYTES} bytes of a row of {bytes} bytes"
            )
        })
    };
    list.iter().map(offset).collect()
}

fn components_section(item: &Item) -> Result<Vec<ModComponentSpec>, String> {
    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[components]` must be a table".to_string())?;
    let mut out = Vec::new();
    for (raw_id, entry) in tbl.iter() {
        let id = validate_mod_id(raw_id)?;
        let section = format!("[components.{id}]");
        let sub = entry
            .as_table_like()
            .ok_or_else(|| format!("mod.toml `{section}` must be a table"))?;
        for (key, _) in sub.iter() {
            if !matches!(
                key,
                "size" | "max" | "sync" | "mirror" | "lifetime" | "places"
            ) {
                return Err(format!("unknown key `{key}` in `{section}`"));
            }
        }
        let size = match (sub.get("size"), sub.get("max")) {
            (Some(_), Some(_)) => {
                return Err(format!(
                    "mod.toml `{section}` cannot specify both `size` and `max`"
                ));
            }
            (None, None) => {
                return Err(format!(
                    "mod.toml `{section}` must specify either `size` (1..=64) or `max` (1..=512)"
                ));
            }
            (Some(v), None) => {
                let raw = v
                    .as_integer()
                    .ok_or_else(|| format!("mod.toml `{section}.size` must be an integer"))?;
                let n = u16::try_from(raw)
                    .ok()
                    .filter(|&n| n >= 1 && usize::from(n) <= mod_abi::MAX_FIXED_COMPONENT_BYTES)
                    .ok_or_else(|| {
                        format!(
                            "mod.toml `{section}.size` must be between 1 and {} bytes, got {raw}",
                            mod_abi::MAX_FIXED_COMPONENT_BYTES
                        )
                    })?;
                ModComponentSize::Fixed(n)
            }
            (None, Some(v)) => {
                let raw = v
                    .as_integer()
                    .ok_or_else(|| format!("mod.toml `{section}.max` must be an integer"))?;
                let n = u16::try_from(raw)
                    .ok()
                    .filter(|&n| n >= 1 && usize::from(n) <= mod_abi::MAX_VAR_COMPONENT_BYTES)
                    .ok_or_else(|| {
                        format!(
                            "mod.toml `{section}.max` must be between 1 and {} bytes, got {raw}",
                            mod_abi::MAX_VAR_COMPONENT_BYTES
                        )
                    })?;
                ModComponentSize::Variable(n)
            }
        };
        let sync_str = required_str(sub, "sync", &section)?;
        let sync = match sync_str.as_str() {
            "all_peers" => ModComponentSync::AllPeers,
            "authority_only" => ModComponentSync::AuthorityOnly,
            other => {
                return Err(format!(
                    "mod.toml `{section}.sync` has unknown value {other:?} (expected \"all_peers\" or \"authority_only\")"
                ));
            }
        };
        let mirror = match sub.get("mirror") {
            None => None,
            Some(item) => {
                if sync != ModComponentSync::AllPeers {
                    return Err(format!(
                        "mod.toml `{section}.mirror` is only allowed when `sync = \"all_peers\"`"
                    ));
                }
                let mtbl = item
                    .as_table_like()
                    .ok_or_else(|| format!("mod.toml `{section}.mirror` must be a table"))?;
                for (key, _) in mtbl.iter() {
                    if !matches!(key, "from" | "every_ms") {
                        return Err(format!("unknown key `{key}` in `{section}.mirror`"));
                    }
                }
                let from_raw = required_str(mtbl, "from", &format!("{section}.mirror"))?;
                let from = validate_mod_id(&from_raw)?;
                let every_raw = mtbl
                    .get("every_ms")
                    .and_then(|v| v.as_integer())
                    .ok_or_else(|| {
                        format!("mod.toml `{section}.mirror.every_ms` must be a positive integer")
                    })?;
                let every_ms = u32::try_from(every_raw)
                    .ok()
                    .filter(|&ms| (1..=60_000).contains(&ms))
                    .ok_or_else(|| {
                        format!(
                            "mod.toml `{section}.mirror.every_ms` must be between 1 and 60000 ms, got {every_raw}"
                        )
                    })?;
                Some(ModComponentMirror { from, every_ms })
            }
        };
        let lifetime = match sub.get("lifetime") {
            None => ModComponentLifetime::Entity,
            Some(item) => {
                let raw = item
                    .as_str()
                    .ok_or_else(|| format!("mod.toml `{section}.lifetime` must be a string"))?;
                ModComponentLifetime::from_key(raw).ok_or_else(|| {
                    format!(
                        "mod.toml `{section}.lifetime` has unknown value {raw:?} (expected \"entity\", \"area\", or \"game\")"
                    )
                })?
            }
        };
        let places = (sub.get("places"))
            .map(|item| component_places(item, &section, size, lifetime))
            .transpose()?;
        out.push(ModComponentSpec {
            id,
            size,
            sync,
            mirror,
            lifetime,
            places,
        });
    }
    Ok(out)
}

/// The most `[settings.<key>]` tables one mod declares.
pub const MAX_MOD_SETTINGS: usize = 64;
/// The most `choices` one `[settings.<key>]` of kind `"choice"` lists.
pub const MAX_SETTING_CHOICES: usize = 64;
/// The longest text, in bytes, of a setting's string default or of one of
/// its choices.
pub const MAX_SETTING_TEXT_BYTES: usize = 256;

fn settings_section(item: &Item) -> Result<Vec<ModSettingSpec>, String> {
    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[settings]` must be a table".to_string())?;
    if tbl.len() > MAX_MOD_SETTINGS {
        return Err(format!(
            "mod.toml `[settings]` declares {} settings, more than the {MAX_MOD_SETTINGS} allowed",
            tbl.len()
        ));
    }
    let mut out = Vec::new();
    for (raw_key, entry) in tbl.iter() {
        let key = validate_mod_id(raw_key)?;
        let section = format!("[settings.{key}]");
        let sub = entry
            .as_table_like()
            .ok_or_else(|| format!("mod.toml `{section}` must be a table"))?;
        for (k, _) in sub.iter() {
            if !matches!(
                k,
                "kind"
                    | "type"
                    | "default"
                    | "choices"
                    | "label"
                    | "name"
                    | "description"
                    | "help"
                    | "sim_relevant"
            ) {
                return Err(format!("unknown key `{k}` in `{section}`"));
            }
        }
        for (key, alias) in [("kind", "type"), ("label", "name"), ("description", "help")] {
            if sub.contains_key(key) && sub.contains_key(alias) {
                return Err(format!(
                    "mod.toml `{section}` sets both `{key}` and `{alias}`, which name the same value"
                ));
            }
        }
        let kind_raw = sub
            .get("kind")
            .or_else(|| sub.get("type"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .ok_or_else(|| format!("mod.toml `{section}` missing string `kind` (or `type`)"))?;
        let kind = match kind_raw {
            "bool" => ModSettingKind::Bool,
            "int" | "i32" => ModSettingKind::Int,
            "float" | "f32" => ModSettingKind::Float,
            "string" | "str" => ModSettingKind::String,
            "choice" | "enum" => ModSettingKind::Choice,
            other => {
                return Err(format!(
                    "mod.toml `{section}.kind` has unknown value {other:?} (expected \"bool\", \"int\", \"float\", \"string\", or \"choice\")"
                ));
            }
        };
        let choices = optional_str_array(sub, "choices", &section, false)?;
        if kind != ModSettingKind::Choice && !choices.is_empty() {
            return Err(format!(
                "mod.toml `{section}` specifies `choices`, which is only valid for kind = \"choice\""
            ));
        }
        if kind == ModSettingKind::Choice && choices.is_empty() {
            return Err(format!(
                "mod.toml `{section}` with kind = \"choice\" requires a non-empty `choices` array"
            ));
        }
        if choices.len() > MAX_SETTING_CHOICES {
            return Err(format!(
                "mod.toml `{section}` lists {} choices, more than the {MAX_SETTING_CHOICES} allowed",
                choices.len()
            ));
        }
        for (at, choice) in choices.iter().enumerate() {
            setting_text(choice, &section, "choices")?;
            if choices[..at].contains(choice) {
                return Err(format!(
                    "mod.toml `{section}.choices` lists {choice:?} more than once"
                ));
            }
        }
        let default_item = sub
            .get("default")
            .ok_or_else(|| format!("mod.toml `{section}` missing required `default` value"))?;
        let default = match kind {
            ModSettingKind::Bool => ModSettingValue::Bool(
                default_item
                    .as_bool()
                    .ok_or_else(|| format!("mod.toml `{section}.default` must be a boolean"))?,
            ),
            ModSettingKind::Int => {
                let raw = default_item
                    .as_integer()
                    .ok_or_else(|| format!("mod.toml `{section}.default` must be an integer"))?;
                let val = i32::try_from(raw)
                    .map_err(|_| format!("mod.toml `{section}.default` out of i32 range: {raw}"))?;
                ModSettingValue::Int(val)
            }
            ModSettingKind::Float => {
                let raw = default_item
                    .as_float()
                    .or_else(|| default_item.as_integer().map(|i| i as f64))
                    .ok_or_else(|| format!("mod.toml `{section}.default` must be a number"))?;
                let f = raw as f32;
                if !f.is_finite() {
                    return Err(format!(
                        "mod.toml `{section}.default` must be a finite float"
                    ));
                }
                ModSettingValue::float(f)
            }
            ModSettingKind::String => ModSettingValue::String(
                setting_text(
                    default_item
                        .as_str()
                        .ok_or_else(|| format!("mod.toml `{section}.default` must be a string"))?,
                    &section,
                    "default",
                )?
                .to_string(),
            ),
            ModSettingKind::Choice => {
                let chosen = default_item
                    .as_str()
                    .ok_or_else(|| format!("mod.toml `{section}.default` must be a string"))?
                    .to_string();
                if !choices.iter().any(|c| c == &chosen) {
                    return Err(format!(
                        "mod.toml `{section}.default` ({chosen:?}) must be one of `choices`"
                    ));
                }
                ModSettingValue::Choice(chosen)
            }
        };
        let label = match sub.get("label").or_else(|| sub.get("name")) {
            None => key.clone(),
            Some(v) => v
                .as_str()
                .ok_or_else(|| format!("mod.toml `{section}.label` must be a string"))?
                .trim()
                .to_string(),
        };
        let description = match sub.get("description").or_else(|| sub.get("help")) {
            None => String::new(),
            Some(v) => v
                .as_str()
                .ok_or_else(|| format!("mod.toml `{section}.description` must be a string"))?
                .trim()
                .to_string(),
        };
        let sim_relevant = match sub.get("sim_relevant") {
            None => true,
            Some(v) => v
                .as_bool()
                .ok_or_else(|| format!("mod.toml `{section}.sim_relevant` must be a boolean"))?,
        };
        out.push(ModSettingSpec {
            key,
            kind,
            default,
            choices,
            label,
            description,
            sim_relevant,
        });
    }
    Ok(out)
}

/// `text` when it is no longer than `MAX_SETTING_TEXT_BYTES`, else the
/// error for `section.field`.
fn setting_text<'t>(text: &'t str, section: &str, field: &str) -> Result<&'t str, String> {
    if text.len() > MAX_SETTING_TEXT_BYTES {
        return Err(format!(
            "mod.toml `{section}.{field}` is {} bytes long, more than the {MAX_SETTING_TEXT_BYTES} allowed",
            text.len()
        ));
    }
    Ok(text)
}

impl ModManifest {
    /// Whether the mod itself needs Jedi Academy: it requires an interface
    /// that the engine provides only while Jedi Academy is on.
    pub fn needs_jedi_academy(&self) -> bool {
        (self.requires_interfaces.iter()).any(|name| crate::engine::needs_jedi_academy(name))
    }
}

/// Adds `interface` to `required` when it is not there yet.
fn require_interface(required: &mut Vec<String>, interface: &str) {
    if !required.iter().any(|known| known == interface) {
        required.push(interface.to_string());
    }
}

fn validate_id_list(items: Vec<String>) -> Result<Vec<String>, String> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(validate_mod_id(&item)?);
    }
    Ok(out)
}

fn required_str(tbl: &dyn TableLike, key: &str, section: &str) -> Result<String, String> {
    let val = tbl
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("mod.toml `{section}` missing non-empty string `{key}`"))?;
    Ok(val.to_string())
}

/// The text `[mod].key`, or `None` when it is not there.
fn optional_str(mod_tbl: &dyn TableLike, key: &str) -> Result<Option<String>, String> {
    let text = |item: &Item| {
        let text = item.as_str().map(str::to_string);
        text.ok_or_else(|| format!("mod.toml `[mod].{key}` must be a string"))
    };
    mod_tbl.get(key).map(text).transpose()
}

fn optional_str_array(
    tbl: &dyn TableLike,
    key: &str,
    section: &str,
    lowercase: bool,
) -> Result<Vec<String>, String> {
    let Some(item) = tbl.get(key) else {
        return Ok(Vec::new());
    };
    let arr = item
        .as_array()
        .ok_or_else(|| format!("mod.toml `{section}.{key}` must be an array of strings"))?;
    let mut out = Vec::with_capacity(arr.len());
    for elem in arr {
        let s = elem
            .as_str()
            .ok_or_else(|| format!("mod.toml `{section}.{key}` elements must all be strings"))?;
        let trimmed = s.trim();
        out.push(if lowercase {
            trimmed.to_ascii_lowercase()
        } else {
            trimmed.to_string()
        });
    }
    Ok(out)
}
