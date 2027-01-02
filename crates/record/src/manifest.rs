//! Tier-1 `mod.toml` v0.1 manifest schema and parser.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use toml_edit::{DocumentMut, Item, TableLike};
use vfs::Game;

/// The newest engine API contract version (`engine_api = "0.4"`, the level
/// files of kjk Studio).
pub const SUPPORTED_ENGINE_API: &str = "0.4";
/// All accepted `engine_api` versions. The game still loads `"0.1"` mods
/// (Phases 1 to 3), `"0.2"` mods (Phase 4) and `"0.3"` mods (Phase 5).
pub const SUPPORTED_ENGINE_APIS: &[&str] = &["0.1", "0.2", "0.3", "0.4"];
/// The first engine API version that allows `[sim]` and `pause_policy`.
pub const SIM_REPLACE_ENGINE_API: &str = "0.3";
/// The first engine API version that allows the level folders (`areas/`,
/// `maps/`, `lighting/`, `bakes/` and `ja/`) and their four capabilities.
pub const LEVEL_DATA_ENGINE_API: &str = "0.4";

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
    /// The scripts and modules of the mod may remove vehicles and objects in space that another
    /// mod, the game or a player brought. Without it they can remove only their own.
    pub remove_vehicles: bool,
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
    /// The scripts of conversations that `on_dialog_cond` answers in the place of the game,
    /// in lower case letters.
    pub conditions: Vec<String>,
}

/// The most characters of the name of a script in the games' files.
const MOST_SCRIPT_NAME: usize = 16;

/// One entry of `[events.subscribe]`: events that the mod's `on_event` or `kjk_on_event`
/// hears. An event has to pass every filter of the entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EventSpec {
    /// A topic such as `character.died`, or the beginning of topics, such as `bounty.*`.
    pub topic: String,
    /// Only events with a character that a player plays, or a vehicle that a player steers.
    pub with_player: bool,
    /// Only events with something that has this component of the mod.
    pub with_component: Option<String>,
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

/// The bytes of the module `named` of the mod at `root`, which is a folder or a packed mod.
fn read_module(root: &Path, named: &str) -> Result<Vec<u8>, ModFileReadError> {
    if !root.is_file() {
        return read_mod_file_bounded(root, named, MOST_WASM_BYTES);
    }
    crate::pkg::ModSource::open(root)
        .and_then(|source| source.read_file(named, MOST_WASM_BYTES))
        .map_err(|why| ModFileReadError::Io(std::io::Error::other(why)))
}

/// Reads the bytes of a `[view_wasm]` module inside `root`, enforcing the same
/// containment and size rules as [`read_wasm_module`].
pub fn read_view_wasm_module(
    id: &str,
    root: &Path,
    section: &ViewWasmSection,
) -> Result<Vec<u8>, String> {
    let named = root.join(&section.module);
    read_module(root, &section.module).map_err(|err| match err {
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
        || caps.remove_vehicles
        || manifest.sim.is_some()
        || manifest.wasm.is_some()
        || !manifest.components.is_empty()
        || manifest.kv.is_some()
        || manifest.scripts.is_some()
        || !manifest.campaign.is_empty()
        || !manifest.vehicle.is_empty()
        || !manifest.space.is_empty()
    {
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
pub const WASM_HOOKS: [&str; 31] = [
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
    mod_abi::campaign::EXPORT_SYSTEM_TICK,
    mod_abi::campaign::EXPORT_TIME_ADVANCE,
    mod_abi::campaign::EXPORT_PRICE_QUOTE,
    mod_abi::vehicle::EXPORT_HANDLING,
    mod_abi::vehicle::EXPORT_CRAFT_DAMAGE,
    mod_abi::vehicle::EXPORT_PART_TICK,
    mod_abi::pilots::EXPORT_PILOT_PLAN,
    mod_abi::pilots::EXPORT_PILOT_DECIDE,
    mod_abi::pilots::EXPORT_TURRET_CHOOSE,
    mod_abi::pilots::EXPORT_MISSILE_GUIDE,
    mod_abi::providers::EXPORT_SPACE_SENSORS,
    mod_abi::providers::EXPORT_SPACE_DETAIL,
    mod_abi::providers::EXPORT_SPACE_TRAVEL,
    mod_abi::providers::EXPORT_SPACE_PRICES,
    mod_abi::providers::EXPORT_SPACE_TRADE,
    mod_abi::providers::EXPORT_SPACE_ENCOUNTER,
    mod_abi::providers::EXPORT_SPACE_GENERATE,
    mod_abi::interact::EXPORT_ACTOR_TICK,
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

/// A kind of entity that a mod component can belong to (`[components.<id>].on`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModComponentKind {
    /// A player's character, a companion or a creature.
    Character,
    /// A vehicle, a ship or a station.
    Craft,
    /// Everything else, such as a door, a placeable or a cargo capsule in space.
    Object,
}

impl ModComponentKind {
    pub const ALL: [Self; 3] = [Self::Character, Self::Craft, Self::Object];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Character => "character",
            Self::Craft => "craft",
            Self::Object => "object",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == key)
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
    /// The kinds of entities that can have the component (`[components.<id>].on`), in
    /// order. It is all of them when the mod does not say.
    pub on: Vec<ModComponentKind>,
}

impl ModComponentSpec {
    /// The most bytes that a row of the component has.
    pub const fn most_bytes(&self) -> usize {
        match self.size {
            ModComponentSize::Fixed(bytes) | ModComponentSize::Variable(bytes) => bytes as usize,
        }
    }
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
    pub default_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_gamepad: Option<String>,
    pub kind: ModInputKind,
    /// The channel of a seat that the input belongs to: one of the engine, such as `flight`, or
    /// one of a mod, such as `my_mod:sensors`. The input then works only while the player's
    /// character sits in a vehicle's seat with this channel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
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
    read_module(root, &section.module).map_err(|err| match err {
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

/// The text of the script that `section` names in the mod at `root`, a folder or a packed
/// mod, with at most `most` bytes. `id` is the mod's ID, for the words of a refusal.
pub fn read_script(
    id: &str,
    root: &Path,
    section: &ScriptsSection,
    most: u64,
) -> Result<String, String> {
    crate::pkg::ModSource::open(root)
        .and_then(|source| source.read_to_string(&section.entry, most))
        .map_err(|why| {
            format!(
                "The mod {id} names the script {:?}, which cannot be read. {why}",
                section.entry
            )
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
    /// Unified mod state schema version, the highest of `[mod].schema_version` and the
    /// `schema_version` of the mod's campaign tables. It is `0` when none is given.
    pub schema_version: u32,
    /// Opt-in flag allowing a co-op host to redistribute this mod's `.kjkmod`
    /// archive to joining peers (`[mod].redistributable`, defaults to `false`, PR 4.4).
    pub redistributable: bool,
    /// The game it is for. In a profile, `solve_order` makes it the
    /// profile's game when the mod is for both.
    pub game: Game,
    /// The second game of a mod that is for both KOTOR games
    /// (`game = ["k1", "tsl"]`).
    pub other_game: Option<Game>,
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
    /// The events that the mod hears (`[events.subscribe]`), in the order of the file.
    pub events: Vec<EventSpec>,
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
    /// Optional `[streaming]` section declaring multi-cell compatibility (`PR 4.0b` / `H8`).
    pub streaming: StreamingSection,
    /// `[wasm.system]`, `[tables.<name>]`, `[encounters.<name>]` and `[session]`.
    pub campaign: crate::campaign::CampaignSections,
    /// `[vehicle]`.
    pub vehicle: crate::vehicle::VehicleSections,
    /// `[space]`.
    pub space: crate::space::SpaceSections,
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

impl ModManifest {
    /// Whether the mod runs code in the simulation and does not say that this code works when
    /// several areas are active at once (`[streaming].multi_cell`). A mod without such code works
    /// with any number of areas.
    pub fn needs_one_area(&self) -> bool {
        let has_code = self.wasm.is_some() || self.scripts.is_some();
        has_code && !is_multi_cell_allowed(&self.id, Some(&self.streaming))
    }

    /// The hook functions of the module that are never called, because `mod.toml` does not say
    /// what they are for. The mod loads all the same. `kjk mod check` warns its author.
    pub fn unused_hooks(&self) -> Vec<&'static str> {
        // Always in this order, whatever the order of `WASM_HOOKS` is.
        let known = [
            (
                mod_abi::wasm::EXPORT_ON_EVENT,
                self.events.is_empty(),
                "mod.toml lists the hook function `kjk_on_event`, but `[events.subscribe]` names no event for it",
            ),
            (
                mod_abi::wasm::EXPORT_SERVICE_CALL,
                self.provides.is_empty(),
                "mod.toml lists the hook function `kjk_service_call`, but `[[provides]]` names no interface for it",
            ),
        ];
        let is_listed = |hook: &str| {
            let mut hooks = self.wasm.iter().flat_map(|wasm| &wasm.hooks);
            hooks.any(|(own, _)| own == hook)
        };
        (known.into_iter())
            .filter(|(hook, is_unused, _)| *is_unused && is_listed(hook))
            .map(|(.., text)| text)
            .collect()
    }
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
                    | "events"
                    | "sim"
                    | "client"
                    | "presentation"
                    | "settings"
                    | "streaming"
                    | "tables"
                    | "encounters"
                    | "session"
                    | "vehicle"
                    | "space"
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
        let (game, other_game) = games(mod_tbl)?;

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
            if !matches!(surface.as_str(), "ui.hud" | "ui.dialog" | "ui.vehicle_hud") {
                return Err(format!(
                    "mod.toml `[mod].replaces` names unknown surface {surface:?} (expected \"ui.hud\", \"ui.dialog\" or \"ui.vehicle_hud\")"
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
                        "remove_vehicles" => caps.remove_vehicles = b,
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

        let events = doc.get("events").map(events_section).transpose()?;
        let events = events.unwrap_or_else(Vec::new);

        let sim_api = api >= EngineApi::of(SIM_REPLACE_ENGINE_API);
        let inputs = match doc.get("inputs") {
            None => Vec::new(),
            Some(item) => inputs_section(item, sim_api, &id)?,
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
            if src.on != comp.on {
                return Err(format!(
                    "mod.toml `[components.{}].mirror` must have the same `on` as its source {:?}",
                    comp.id, src.id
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
        check_events(&events, scripts.is_some(), wasm.as_ref(), &components)?;

        let names: Vec<&str> = components.iter().map(|own| own.id.as_str()).collect();
        let campaign =
            crate::campaign::CampaignSections::of(&doc, wasm.as_ref(), scripts.is_some(), &names)?;
        let schema_version = schema_version.max(campaign.schema_version());
        let vehicle = crate::vehicle::VehicleSections::of(&doc, wasm.as_ref())?;
        let space = crate::space::SpaceSections::of(&doc, wasm.as_ref())?;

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
            other_game,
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
            events,
            sim,
            client_provides,
            client_hud_slots,
            presentation,
            settings,
            streaming,
            campaign,
            vehicle,
            space,
        })
    }

    /// [`Self::from_toml`] for a file. An error also names the line that has to change.
    pub(crate) fn with_lines(toml_src: &str) -> Result<Self, String> {
        Self::from_toml(toml_src).map_err(|why| match line_of(toml_src, &why) {
            Some(line) => format!("{why}. This is about line {line} of mod.toml"),
            None => why,
        })
    }

    /// Reads and validates a `mod.toml` manifest file on disk.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let failed = |err: &dyn fmt::Display| format!("failed reading {}: {err}", path.display());
        let bytes = path.metadata().map_err(|err| failed(&err))?.len();
        crate::limits::text_files_checked([("mod.toml", bytes)]).map_err(|err| failed(&err))?;
        let src = fs::read_to_string(path).map_err(|err| failed(&err))?;
        Self::with_lines(&src).map_err(|err| format!("{}: {err}", path.display()))
    }
}

/// The line of the manifest `src` that the message `why` is about, counted from 1. The messages
/// name the table and the key between backticks, such as `[mod].tier`.
fn line_of(src: &str, why: &str) -> Option<usize> {
    let names: Vec<&str> = why.split('`').skip(1).step_by(2).collect();
    let (table, rest) = (names.iter())
        .find_map(|name| name.strip_prefix('[')?.split_once(']'))
        .filter(|(table, _)| !table.is_empty())?;
    let alone = || names.iter().find(|name| !name.starts_with('[')).copied();
    let key = rest.strip_prefix('.').or_else(alone);
    let key = key.and_then(|key| key.split([' ', '=', '[']).next());
    let mut head = None;
    let mut is_there = false;
    for (nth, line) in (1..).zip(src.lines()) {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            is_there = line.trim_matches(['[', ']']).trim() == table;
            if is_there {
                head = head.or(Some(nth));
            }
        } else if is_there && let Some((own, _)) = line.split_once('=') {
            let own = own.trim().trim_matches(['"', '\'']);
            if Some(own) == key {
                return Some(nth);
            }
        }
    }
    head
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
                | "conditions"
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
    let conditions = optional_str_array(tbl, "conditions", "[scripts]", true)?;
    let is_name = |name: &&String| {
        (1..=MOST_SCRIPT_NAME).contains(&name.len())
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    if let Some(name) = conditions.iter().find(|name| !is_name(name)) {
        return Err(format!(
            "mod.toml `[scripts].conditions` has {name:?}, which is not the name of a script. A name has 1 to {MOST_SCRIPT_NAME} letters, digits and underscores"
        ));
    }
    Ok(ScriptsSection {
        entry,
        priority,
        topics,
        modules,
        triggers,
        items,
        entities,
        quests,
        conditions,
    })
}

/// The most bytes of a topic (`sim_core::cold_cx::MAX_EVENT_TOPIC_BYTES`).
const MOST_TOPIC_BYTES: usize = 64;

/// Reads and checks `[events.subscribe]`.
fn events_section(item: &Item) -> Result<Vec<EventSpec>, String> {
    let tbl = item
        .as_table_like()
        .ok_or_else(|| "mod.toml `[events]` must be a table".to_string())?;
    if let Some((key, _)) = tbl.iter().find(|(key, _)| *key != "subscribe") {
        return Err(format!("unknown key `{key}` in `[events]`"));
    }
    let Some(subscribe) = tbl.get("subscribe") else {
        return Ok(Vec::new());
    };
    let subscribe = subscribe
        .as_table_like()
        .ok_or_else(|| "mod.toml `[events.subscribe]` must be a table of topics".to_string())?;
    let mut out = Vec::new();
    for (topic, item) in subscribe.iter() {
        let name = topic.strip_suffix('*').unwrap_or(topic);
        if topic.is_empty() || topic.len() > MOST_TOPIC_BYTES || name.contains('*') {
            return Err(format!(
                "mod.toml `[events.subscribe]` has the topic {topic:?}. A topic has 1 to {MOST_TOPIC_BYTES} bytes, and only its last character may be `*`"
            ));
        }
        let mut spec = EventSpec {
            topic: topic.to_string(),
            with_player: false,
            with_component: None,
        };
        if let Some(filters) = item.as_table_like() {
            for (key, value) in filters.iter() {
                match (key, value.as_bool(), value.as_str()) {
                    ("with_player", Some(value), _) => spec.with_player = value,
                    ("with_component", _, Some(id)) => spec.with_component = Some(id.to_string()),
                    ("with_player" | "with_component", ..) => {
                        return Err(format!(
                            "mod.toml `[events.subscribe].{topic:?}.{key}` has the wrong type. `with_player` is true or false, and `with_component` is the name of a component"
                        ));
                    }
                    _ => {
                        return Err(format!(
                            "unknown key `{key}` for the topic {topic:?} in `[events.subscribe]`. The filters are `with_player` and `with_component`. A topic with a dot in its name needs quotation marks"
                        ));
                    }
                }
            }
        } else if item.as_bool() != Some(true) {
            return Err(format!(
                "mod.toml `[events.subscribe].{topic:?}` must be `true` or a table of filters"
            ));
        }
        out.push(spec);
    }
    Ok(out)
}

/// Checks `[events.subscribe]`.
fn check_events(
    events: &[EventSpec],
    has_script: bool,
    wasm: Option<&WasmSection>,
    components: &[ModComponentSpec],
) -> Result<(), String> {
    let mut hooks = wasm.iter().flat_map(|wasm| &wasm.hooks);
    let hears = hooks.any(|(hook, _)| hook == mod_abi::wasm::EXPORT_ON_EVENT);
    if !events.is_empty() && !has_script && !hears {
        return Err(
            "mod.toml has `[events.subscribe]`, but the mod has neither a `[scripts]` section nor the hook function `kjk_on_event` in `[wasm.hooks]`".to_string(),
        );
    }
    for spec in events {
        if let Some(id) = &spec.with_component
            && !components.iter().any(|component| component.id == *id)
        {
            return Err(format!(
                "mod.toml `[events.subscribe].{:?}.with_component` names {id:?}, which is not declared in `[components]`",
                spec.topic
            ));
        }
    }
    Ok(())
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
                | "system"
                | "actors"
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

/// The channel of an input of the mod `mod_id`. A name without the ID of a mod is one of the
/// engine's channels or one of the mod's own.
fn input_channel(raw: &str, mod_id: &str) -> Result<String, String> {
    let raw = raw.trim().to_ascii_lowercase();
    if mod_abi::vehicle::SEAT_CHANNELS.contains(&raw.as_str()) {
        return Ok(raw);
    }
    let (owner, name) = raw.split_once(':').unwrap_or((mod_id, &raw));
    match (validate_mod_id(owner), validate_mod_id(name)) {
        (Ok(owner), Ok(name)) => Ok(format!("{owner}:{name}")),
        _ => Err(format!(
            "{raw:?} is not the name of a channel. A name such as `sensors` may contain only ASCII \
             letters, digits, `.`, `_`, and `-`. The channel of another mod has the ID of that mod \
             and a colon in front"
        )),
    }
}

/// Two inputs with the same `tag` are one action, so they have to belong to the same channel.
fn one_channel_each(inputs: &[ModInputSpec]) -> Result<(), String> {
    let actions = inputs.iter().filter_map(|input| match input.kind {
        ModInputKind::Action { tag, .. } => Some((tag, input)),
        _ => None,
    });
    let mut seen: BTreeMap<u16, &ModInputSpec> = BTreeMap::new();
    for (tag, input) in actions {
        let first = seen.entry(tag).or_insert(input);
        if first.channel != input.channel {
            return Err(format!(
                "mod.toml `[inputs.{}]` and `[inputs.{}]` have the same `tag` {tag}, so they need \
                 the same `channel`",
                first.id, input.id
            ));
        }
    }
    Ok(())
}

fn inputs_section(item: &Item, sim_api: bool, mod_id: &str) -> Result<Vec<ModInputSpec>, String> {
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
                    | "kind"
                    | "power"
                    | "tag"
                    | "during_pause"
                    | "pause_policy"
                    | "channel"
            ) {
                return Err(format!("unknown key `{key}` in `{section}`"));
            }
        }
        let name = required_str(sub, "name", &section)?;
        let default_key = match sub.get("default_key") {
            None => String::new(),
            Some(v) => v
                .as_str()
                .ok_or_else(|| format!("mod.toml `{section}.default_key` must be a string"))?
                .trim()
                .to_string(),
        };
        let default_gamepad = match sub.get("default_gamepad") {
            None => None,
            Some(v) => {
                let s = v
                    .as_str()
                    .ok_or_else(|| {
                        format!("mod.toml `{section}.default_gamepad` must be a string")
                    })?
                    .trim()
                    .to_string();
                (!s.is_empty()).then_some(s)
            }
        };
        let kind_str = required_str(sub, "kind", &section)?;
        let channel = match sub.get("channel") {
            None => None,
            Some(_) if !matches!(kind_str.as_str(), "action" | "view") => {
                return Err(format!(
                    "mod.toml `{section}` with kind = {kind_str:?} cannot set `channel`. Only the kinds \"action\" and \"view\" can"
                ));
            }
            Some(v) => {
                let raw = v
                    .as_str()
                    .ok_or_else(|| format!("mod.toml `{section}.channel` must be a string"))?;
                let channel = input_channel(raw, mod_id);
                Some(channel.map_err(|why| format!("mod.toml `{section}.channel`: {why}"))?)
            }
        };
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
            default_key,
            default_gamepad,
            kind,
            channel,
        });
    }
    one_channel_each(&out)?;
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

/// Reads `on` of a component: the kinds of entities that can have it.
fn component_kinds(item: &Item, section: &str) -> Result<Vec<ModComponentKind>, String> {
    let known = || quoted_names(ModComponentKind::ALL.map(ModComponentKind::as_str));
    let list = (item.as_array())
        .filter(|list| !list.is_empty())
        .ok_or_else(|| {
            format!(
                "mod.toml `{section}.on` must be a list with at least one of {}",
                known()
            )
        })?;
    let kind = |value: &toml_edit::Value| {
        (value.as_str())
            .and_then(ModComponentKind::from_key)
            .ok_or_else(|| {
                format!(
                    "mod.toml `{section}.on` has {value} (expected one of {})",
                    known()
                )
            })
    };
    let mut kinds = (list.iter().map(kind)).collect::<Result<Vec<_>, _>>()?;
    kinds.sort_unstable();
    kinds.dedup();
    Ok(kinds)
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
                "size" | "max" | "sync" | "mirror" | "lifetime" | "places" | "on"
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
        let on = match sub.get("on") {
            None => ModComponentKind::ALL.to_vec(),
            Some(item) => component_kinds(item, &section)?,
        };
        out.push(ModComponentSpec {
            id,
            size,
            sync,
            mirror,
            lifetime,
            places,
            on,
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

/// The game or the two games of `[mod].game`: one key, or a list of both
/// KOTOR games.
fn games(mod_tbl: &dyn TableLike) -> Result<(Game, Option<Game>), String> {
    let known = |raw: &str| {
        Game::from_key(raw).ok_or_else(|| format!("mod.toml `[mod].game` has unknown value {raw:?}"))
    };
    let Some(list) = mod_tbl.get("game").and_then(|item| item.as_array()) else {
        return Ok((known(&required_str(mod_tbl, "game", "[mod]")?)?, None));
    };
    let list = (list.iter())
        .map(|value| known(value.as_str().unwrap_or("").trim()))
        .collect::<Result<Vec<Game>, String>>()?;
    match list[..] {
        [game] => Ok((game, None)),
        [game, other] if game != other && !list.contains(&Game::JediAcademy) => Ok((game, Some(other))),
        _ => Err("mod.toml `[mod].game` may list only \"k1\" and \"tsl\", each once".into()),
    }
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
