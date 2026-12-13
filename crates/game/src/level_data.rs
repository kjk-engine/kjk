//! Per-install level data loaded from a profile's mods (`areas/`, `maps/`,
//! `lighting/`, `bakes/` and `ja/cuts/`), keyed by lowercase module or cut
//! name (plan sections 5.6, 5.8, 5.9 and 5.10).
//!
//! Nothing here lives in a global. `installs::open_with_profile_in_store`
//! builds one [`LevelData`] value per opened install from the profile's
//! layers through [`record::ModSource`], and stores it on the `Install` behind
//! an `Arc`. Every runtime reader takes its data from there.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use level_data::area::{AreaFile, Prop};
use level_data::cut::CutFile;
use level_data::kinds::{KindsFile, LightKind};
use level_data::map::MapFile;
use level_data::{Change, LevelPath};
use record::{ModSource, ModSources, SolvedMod};
use vfs::kjkm::{KjkmArchive, MAX_ENTRY_UNCOMPRESSED};
use vfs::{DirIndex, Game};

/// Where a level's baked lightmaps and bake metadata live: either a folder on
/// disk (a mod folder's `bakes/<module>/`, a `--bake <folder>` override, or
/// the official lighting download) or a path prefix inside an opened `.kjkmod`
/// archive. A packed bake is never unpacked to disk.
#[derive(Clone, Debug)]
pub enum BakeSource {
    Dir(PathBuf),
    Archive {
        archive: Arc<KjkmArchive>,
        /// Lowercase prefix without trailing slash, such as `bakes/danm13`.
        prefix: String,
    },
}

impl BakeSource {
    /// Constructs a [`BakeSource`] for `module` inside `source` (`bakes/<module>`).
    /// On a directory source, matches the module subdirectory case-insensitively
    /// so mixed-case folders like `bakes/DanM13/` open on case-sensitive filesystems.
    pub fn from_mod_source(source: &ModSource, module: &str) -> Self {
        let module = module.to_ascii_lowercase();
        match source {
            ModSource::Dir(root) => {
                let bakes = root.join("bakes");
                let direct = bakes.join(&module);
                let resolved = std::fs::read_dir(&bakes)
                    .ok()
                    .and_then(|entries| {
                        let mut exact: Option<PathBuf> = None;
                        let mut case_folded: Vec<PathBuf> = Vec::new();
                        for entry in entries.flatten() {
                            let path = entry.path();
                            if !path.is_dir() {
                                continue;
                            }
                            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                                continue;
                            };
                            if name == module {
                                exact = Some(path);
                                break;
                            }
                            if name.eq_ignore_ascii_case(&module) {
                                case_folded.push(path);
                            }
                        }
                        exact.or_else(|| {
                            case_folded.sort();
                            case_folded.into_iter().next()
                        })
                    })
                    .unwrap_or(direct);
                BakeSource::Dir(resolved)
            }
            ModSource::Archive(archive) => BakeSource::Archive {
                archive: Arc::clone(archive),
                prefix: format!("bakes/{module}"),
            },
        }
    }

    /// A readable description of this source for log lines.
    pub fn label(&self) -> String {
        match self {
            BakeSource::Dir(path) => path.display().to_string(),
            BakeSource::Archive { prefix, .. } => format!("kjkmod::{prefix}"),
        }
    }

    /// The folder on disk when this source is backed by a directory, or `None`
    /// for an archive.
    pub fn dir_path(&self) -> Option<&Path> {
        match self {
            BakeSource::Dir(path) => Some(path.as_path()),
            BakeSource::Archive { .. } => None,
        }
    }

    /// Lists every file directly inside this bake source (no subdirectories),
    /// returning lowercase file names in deterministic sorted order.
    pub fn list_files(&self) -> Vec<String> {
        let mut names = Vec::new();
        match self {
            BakeSource::Dir(dir) => {
                let Ok(entries) = std::fs::read_dir(dir) else {
                    return names;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !path.is_file() {
                        continue;
                    }
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        names.push(name.to_ascii_lowercase());
                    }
                }
            }
            BakeSource::Archive { archive, prefix } => {
                let with_slash = format!("{prefix}/");
                for rel in archive.list_prefix(&with_slash, "") {
                    let Some(rest) = rel.get(with_slash.len()..) else {
                        continue;
                    };
                    if !rest.is_empty() && !rest.contains('/') {
                        names.push(rest.to_ascii_lowercase());
                    }
                }
            }
        }
        names.sort();
        names.dedup();
        names
    }

    /// Reads the bytes of `file` (a file name directly inside this bake,
    /// matched without case), or `None` when absent or unreadable.
    pub fn read(&self, file: &str) -> Option<Vec<u8>> {
        let wanted = file.to_ascii_lowercase();
        match self {
            BakeSource::Dir(dir) => {
                let direct = dir.join(&wanted);
                if direct.is_file() {
                    return std::fs::read(&direct).ok();
                }
                let entries = std::fs::read_dir(dir).ok()?;
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file()
                        && path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.eq_ignore_ascii_case(&wanted))
                    {
                        return std::fs::read(&path).ok();
                    }
                }
                None
            }
            BakeSource::Archive { archive, prefix } => {
                let rel = format!("{prefix}/{wanted}");
                archive
                    .read_entry_bounded(&rel, MAX_ENTRY_UNCOMPRESSED as u64)
                    .ok()
            }
        }
    }

    /// Reads `file` as UTF-8 text, or `None` when absent or not valid UTF-8.
    pub fn read_text(&self, file: &str) -> Option<String> {
        let bytes = self.read(file)?;
        String::from_utf8(bytes).ok()
    }

    /// Whether `file` exists directly inside this bake source.
    pub fn has(&self, file: &str) -> bool {
        let wanted = file.to_ascii_lowercase();
        match self {
            BakeSource::Dir(dir) => {
                if dir.join(&wanted).is_file() {
                    return true;
                }
                std::fs::read_dir(dir).ok().is_some_and(|entries| {
                    entries.flatten().any(|entry| {
                        let path = entry.path();
                        path.is_file()
                            && path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.eq_ignore_ascii_case(&wanted))
                    })
                })
            }
            BakeSource::Archive { archive, prefix } => {
                let rel = format!("{prefix}/{wanted}");
                archive.contains(&rel)
            }
        }
    }

    /// Whether this bake source contains at least one lightmap picture
    /// (`.klm` or `.png` other than `.dir.png`).
    pub fn has_lightmaps(&self) -> bool {
        self.list_files().iter().any(|name| {
            !name.ends_with(".dir.png") && (name.ends_with(".klm") || name.ends_with(".png"))
        })
    }
}

/// A file inside one of the profile's mods: its mod and its path there.
#[derive(Clone, Debug)]
pub struct ModFileRef {
    pub source: ModSource,
    pub path: String,
}

impl ModFileRef {
    /// The file's bytes, read with a packed mod's limit for one entry.
    pub fn read(&self) -> Result<Vec<u8>, String> {
        self.source
            .read_file(&self.path, MAX_ENTRY_UNCOMPRESSED as u64)
    }

    /// When the file last changed, for a file on disk.
    pub fn modified(&self) -> Option<std::time::SystemTime> {
        match &self.source {
            ModSource::Dir(root) => std::fs::metadata(root.join(&self.path))
                .ok()?
                .modified()
                .ok(),
            ModSource::Archive(_) => None,
        }
    }

    /// Where the file is, for the log.
    pub fn label(&self) -> String {
        match &self.source {
            ModSource::Dir(root) => root.join(&self.path).display().to_string(),
            ModSource::Archive(_) => format!("a packed mod: {}", self.path),
        }
    }
}

/// Merged Studio level data for one opened install.
#[derive(Clone, Default)]
pub struct LevelData {
    /// Merged `areas/<module>.toml` files, keyed by lowercase module name.
    pub areas: BTreeMap<String, AreaFile>,
    /// Merged `maps/<module>.toml` recipes, keyed by lowercase module name.
    pub maps: BTreeMap<String, MapFile>,
    /// Merged `ja/cuts/<stem>.toml` cut files, keyed by lowercase cut stem.
    pub cuts: BTreeMap<String, CutFile>,
    /// Merged `lighting/kinds.toml` entries in load order.
    pub kinds: Vec<LightKind>,
    /// Latest mod's kept bake for each module (`bakes/<module>/`), keyed by
    /// lowercase module name.
    pub bakes: BTreeMap<String, BakeSource>,
    /// Entries, maps, cuts or bakes replaced or removed across mods during
    /// merging.
    pub changes: Vec<Change>,
    /// World-space collision triangles of solid Jedi Academy props per module
    /// (lowercase), built once from the explicit Jedi Academy install.
    pub ja_prop_triangles: BTreeMap<String, Vec<[[f32; 3]; 3]>>,
    /// Per-module digest of solid Jedi Academy prop collision meshes, hashed
    /// into `areas_sim`.
    ja_prop_mesh_digests: BTreeMap<String, [u8; 32]>,
    /// Verified installed BLAKE3 digests of Jedi Academy `.bsp` levels
    /// referenced by `maps` (keyed by normalized level path).
    ja_level_digests: BTreeMap<String, String>,
    /// Lazy resource provider serving `maps` and `cuts` for this install,
    /// attached by `game::installs` when `maps` is non-empty.
    map_provider: Option<Arc<map_build::MapProvider>>,
    /// Diagnostics noted while reading solid Jedi Academy prop meshes.
    pub notes: Vec<String>,
    /// The latest mod folder that holds a flora file for each area
    /// (`flora/<area>.toml`, `flora::Flora::for_area`), keyed by lowercase
    /// area name. A flora file names its sheet of plant pictures by a path
    /// inside its mod, so only a mod folder on disk is read. A packed mod's
    /// flora is not read yet.
    pub flora_roots: BTreeMap<String, PathBuf>,
    /// The latest mod's light file for each area (`lights/<area>.toml`,
    /// `fitted_lights::remaster_lights`), as text, keyed by lowercase area
    /// name.
    pub light_files: BTreeMap<String, String>,
    /// The latest mod's replacement of each room and model
    /// (`rooms/<room>.glb`, `models/<model>.glb`, `replacement`), keyed by
    /// that path in lower case.
    pub replacement_files: BTreeMap<String, ModFileRef>,
    /// The latest mod's look file for each area (`looks/<area>.toml`,
    /// `look_file::Look`), keyed by lowercase area name.
    pub look_files: BTreeMap<String, ModFileRef>,
    /// The latest mod's picture of each area's surroundings
    /// (`env/<area>.png`, `surroundings`), keyed by lowercase area name.
    pub surroundings_files: BTreeMap<String, ModFileRef>,
    /// Explicit Jedi Academy install supplied when opening this install.
    ja_install: Option<vfs::Install>,
    /// Lazily opened `JaStack` for `ja_install`, cached for the install's
    /// lifetime so area loads never re-index Jedi Academy (finding 61).
    ja_stack: Arc<OnceLock<Result<Arc<vfs::ja::JaStack>, String>>>,
}

impl LevelData {
    /// Builds merged [`LevelData`] from the profile's solved mods in load
    /// order, reading every file through [`ModSource`]. `ja` is the explicit
    /// Jedi Academy install, never read from a global.
    ///
    /// Refuses the profile with a message naming the mod if any active mod
    /// declares `ja_assets` (or uses a Jedi Academy prop or effect) when `ja`
    /// is `None` (decision D25).
    pub fn from_profile(
        solved_mods: &[SolvedMod],
        sources: &ModSources,
        ja: Option<&vfs::Install>,
    ) -> Result<Self, String> {
        // Decision D25: refuse a mod declaring `ja_assets` when Jedi Academy
        // is missing, naming the mod clearly.
        crate::installs::check_ja_assets_requirement(solved_mods, ja.is_some())?;

        let mut area_layers: BTreeMap<String, Vec<(String, AreaFile)>> = BTreeMap::new();
        let mut map_layers: BTreeMap<String, Vec<(String, MapFile)>> = BTreeMap::new();
        let mut cut_layers: BTreeMap<String, Vec<(String, CutFile)>> = BTreeMap::new();
        let mut kind_layers: Vec<(String, KindsFile)> = Vec::new();
        let mut bake_layers: BTreeMap<String, Vec<(String, BakeSource)>> = BTreeMap::new();
        let mut flora_roots: BTreeMap<String, PathBuf> = BTreeMap::new();
        let mut light_files: BTreeMap<String, String> = BTreeMap::new();
        let mut replacement_files: BTreeMap<String, ModFileRef> = BTreeMap::new();
        let mut look_files: BTreeMap<String, ModFileRef> = BTreeMap::new();
        let mut surroundings_files: BTreeMap<String, ModFileRef> = BTreeMap::new();

        for solved in solved_mods {
            let mod_id = solved.manifest.id.clone();
            let source = sources.get(&solved.root)?;

            // `areas/<module>.toml`
            for (rel, text) in source.texts("areas", ".toml", false)? {
                let Some(path) = LevelPath::of(&rel) else {
                    continue;
                };
                let LevelPath::Area(module) = path? else {
                    continue;
                };
                let area = AreaFile::parse(&text)
                    .map_err(|err| format!("mod {mod_id:?}: {rel}: {err}"))?;
                if area.module != module {
                    return Err(format!(
                        "mod {mod_id:?}: {rel}: the file names {:?}, and its file name must then be {}.toml",
                        area.module, area.module
                    ));
                }
                area_layers
                    .entry(module)
                    .or_default()
                    .push((mod_id.clone(), area));
            }

            // `maps/<module>.toml`
            for (rel, text) in source.texts("maps", ".toml", false)? {
                let Some(path) = LevelPath::of(&rel) else {
                    continue;
                };
                let LevelPath::Map(module) = path? else {
                    continue;
                };
                let map =
                    MapFile::parse(&text).map_err(|err| format!("mod {mod_id:?}: {rel}: {err}"))?;
                if map.module != module {
                    return Err(format!(
                        "mod {mod_id:?}: {rel}: the file names {:?}, and its file name must then be {}.toml",
                        map.module, map.module
                    ));
                }
                map_layers
                    .entry(module)
                    .or_default()
                    .push((mod_id.clone(), map));
            }

            // `ja/cuts/<stem>.toml`
            for (rel, text) in source.texts("ja/cuts", ".toml", false)? {
                let Some(path) = LevelPath::of(&rel) else {
                    continue;
                };
                let LevelPath::Cut(stem) = path? else {
                    continue;
                };
                let cut =
                    CutFile::parse(&text).map_err(|err| format!("mod {mod_id:?}: {rel}: {err}"))?;
                let expected_stem = level_data::cut::file_stem(&cut.level);
                if expected_stem != stem {
                    return Err(format!(
                        "mod {mod_id:?}: {rel}: the file names {:?}, and its file name must then be {}.toml",
                        cut.level, expected_stem
                    ));
                }
                cut_layers
                    .entry(stem)
                    .or_default()
                    .push((mod_id.clone(), cut));
            }

            // `lighting/kinds.toml`
            for (rel, text) in source.texts("lighting", ".toml", false)? {
                if !rel.eq_ignore_ascii_case("lighting/kinds.toml") {
                    continue;
                }
                let kinds = KindsFile::parse(&text)
                    .map_err(|err| format!("mod {mod_id:?}: {rel}: {err}"))?;
                kind_layers.push((mod_id.clone(), kinds));
            }

            // `flora/<area>.toml`, and its test variants
            // `flora/<area>.<variant>.toml`. A later mod's file wins.
            if let ModSource::Dir(root) = &source {
                for rel in source.list_subdir("flora", "toml")? {
                    let Some(area) = rel
                        .strip_prefix("flora/")
                        .and_then(|name| name.split('.').next())
                        .filter(|area| !area.is_empty() && !area.contains('/'))
                    else {
                        continue;
                    };
                    flora_roots.insert(area.to_ascii_lowercase(), root.clone());
                }
            }

            // `lights/<area>.toml`. A later mod's file wins.
            for (rel, text) in source.texts("lights", ".toml", false)? {
                let Some(area) = rel
                    .strip_prefix("lights/")
                    .and_then(|name| name.strip_suffix(".toml"))
                    .filter(|area| !area.is_empty() && !area.contains(['/', '.']))
                else {
                    continue;
                };
                light_files.insert(area.to_ascii_lowercase(), text);
            }

            // `looks/<area>.toml` and `env/<area>.png`. A later mod's file
            // wins.
            for (folder, ext, files) in [
                ("looks", "toml", &mut look_files),
                ("env", "png", &mut surroundings_files),
            ] {
                for rel in source.list_subdir(folder, ext)? {
                    let Some(area) = rel
                        .strip_prefix(folder)
                        .and_then(|rest| rest.strip_prefix('/'))
                        .and_then(|name| name.strip_suffix(&format!(".{ext}")))
                        .filter(|area| !area.is_empty() && !area.contains(['/', '.']))
                    else {
                        continue;
                    };
                    files.insert(
                        area.to_ascii_lowercase(),
                        ModFileRef {
                            source: source.clone(),
                            path: rel.clone(),
                        },
                    );
                }
            }

            // `rooms/<room>.glb` and `models/<model>.glb`. A later mod's
            // file wins.
            for folder in ["rooms", "models"] {
                for rel in source.list_subdir(folder, "glb")? {
                    let key = rel.to_ascii_lowercase();
                    let Some(name) = key
                        .strip_prefix(folder)
                        .and_then(|rest| rest.strip_prefix('/'))
                        .and_then(|rest| rest.strip_suffix(".glb"))
                    else {
                        continue;
                    };
                    if name.is_empty() || name.contains('/') {
                        continue;
                    }
                    replacement_files.insert(
                        key.clone(),
                        ModFileRef {
                            source: source.clone(),
                            path: rel,
                        },
                    );
                }
            }

            // `bakes/<module>/`
            let mut bake_modules = BTreeSet::new();
            for rel in source.list_subdir("bakes", "")? {
                if let Some(Ok(LevelPath::Bake { module, .. })) = LevelPath::of(&rel) {
                    bake_modules.insert(module);
                }
            }
            for module in bake_modules {
                let bake = BakeSource::from_mod_source(&source, &module);
                if bake.has_lightmaps() {
                    bake_layers
                        .entry(module)
                        .or_default()
                        .push((mod_id.clone(), bake));
                }
            }
        }

        let mut changes = Vec::new();
        let mut areas = BTreeMap::new();
        for (module, layers) in &area_layers {
            if let Some(merged) =
                level_data::merge_areas(layers.iter().map(|(id, area)| (id.as_str(), area)))
            {
                changes.extend(merged.changes);
                areas.insert(module.clone(), merged.value);
            }
        }

        let mut maps = BTreeMap::new();
        let mut map_owners: BTreeMap<String, String> = BTreeMap::new();
        for (module, layers) in &map_layers {
            let file = format!("maps/{module}.toml");
            if let Some(merged) =
                level_data::merge_unit(&file, layers.iter().map(|(id, map)| (id.as_str(), map)))
            {
                changes.extend(merged.changes);
                if let Some((owner, _)) = layers.last() {
                    map_owners.insert(module.clone(), owner.clone());
                }
                maps.insert(module.clone(), merged.value);
            }
        }

        let mut cuts = BTreeMap::new();
        for (stem, layers) in &cut_layers {
            let file = format!("ja/cuts/{stem}.toml");
            if let Some(merged) =
                level_data::merge_unit(&file, layers.iter().map(|(id, cut)| (id.as_str(), cut)))
            {
                changes.extend(merged.changes);
                cuts.insert(stem.clone(), merged.value);
            }
        }

        // Decision D25: if any merged map references a Jedi Academy room or sky
        // and Jedi Academy is missing, refuse with a message naming the mod.
        if ja.is_none() {
            for (module, map) in &maps {
                let uses_ja = map.ja_sky.is_some()
                    || map
                        .rooms
                        .iter()
                        .any(|room| matches!(room.source, level_data::map::RoomSource::Ja { .. }));
                if uses_ja {
                    let owner = map_owners
                        .get(module)
                        .map(String::as_str)
                        .unwrap_or("unknown");
                    return Err(format!(
                        "Mod {owner:?} (map {module:?}) requires Jedi Academy, but Jedi Academy is not installed (set {}).",
                        Game::JediAcademy.env_var()
                    ));
                }
            }
        }

        let merged_kinds =
            level_data::merge_kinds(kind_layers.iter().map(|(id, kinds)| (id.as_str(), kinds)));
        changes.extend(merged_kinds.changes);
        let kinds = merged_kinds.value;

        let mut bakes = BTreeMap::new();
        for (module, layers) in bake_layers {
            let mut latest: Option<(String, BakeSource)> = None;
            let file = format!("bakes/{module}/");
            for (by, bake) in layers {
                if let Some((from, _)) = latest.replace((by.clone(), bake)) {
                    changes.push(Change {
                        file: file.clone(),
                        entry: String::new(),
                        from,
                        by,
                        removed: false,
                    });
                }
            }
            if let Some((_, bake)) = latest {
                bakes.insert(module, bake);
            }
        }

        let mut data = LevelData {
            areas,
            maps,
            cuts,
            kinds,
            bakes,
            changes,
            ja_prop_triangles: BTreeMap::new(),
            ja_prop_mesh_digests: BTreeMap::new(),
            ja_level_digests: BTreeMap::new(),
            map_provider: None,
            notes: Vec::new(),
            flora_roots,
            light_files,
            replacement_files,
            look_files,
            surroundings_files,
            ja_install: ja.cloned(),
            ja_stack: Arc::new(OnceLock::new()),
        };

        // Decision D25 & M2c task 7: verify every Jedi Academy `.bsp` level
        // referenced by merged maps against its cut digest at install open
        // time, refusing mismatches with a message naming the level.
        if !map_build::referenced_ja_levels(&data.maps).is_empty() {
            let stack = data.ja_stack()?;
            let files = map_build::ja_files::Files::with_store(&stack, None);
            data.ja_level_digests =
                map_build::collect_ja_level_digests(&files, &data.maps, &data.cuts)?;
        }

        // Finding 61: only open `JaStack` when at least one area actually has
        // a solid Jedi Academy prop, and deduplicate parsed MD3s by path.
        let has_solid_ja_props = data
            .areas
            .values()
            .any(|area| area.solid_ja_props().next().is_some());
        if has_solid_ja_props {
            data.build_solid_ja_prop_collision()?;
        }

        Ok(data)
    }

    /// Reads solid Jedi Academy prop collision triangles once, deduplicating
    /// MD3 parses by lowercase path and recording each module's prop mesh
    /// digest for `areas_sim`.
    fn build_solid_ja_prop_collision(&mut self) -> Result<(), String> {
        let stack = self.ja_stack()?;
        let base = stack.base();
        let mut parsed_md3: HashMap<String, Result<fmt_ja::md3::Md3, String>> = HashMap::new();

        for (module, area) in &self.areas {
            let mut module_tris = Vec::new();
            let mut mesh_hasher = blake3::Hasher::new();
            mesh_hasher.update(b"kjk-ja-prop-meshes-v1\n");
            let mut any_solid_ja = false;

            for prop in area.solid_ja_props() {
                any_solid_ja = true;
                let model_path = fmt_ja::game_path(&prop.model);
                let md3 = parsed_md3.entry(model_path.clone()).or_insert_with(|| {
                    let found = base
                        .get(model_path.as_str())
                        .ok_or_else(|| format!("{model_path}: not in Jedi Academy's archives"))?;
                    let bytes = stack.read(&model_path, found.source)?;
                    fmt_ja::md3::parse(&bytes).map_err(|err| format!("{model_path}: {err}"))
                });
                mesh_hasher.update(&(prop.name.len() as u64).to_le_bytes());
                mesh_hasher.update(prop.name.as_bytes());
                mesh_hasher.update(&(model_path.len() as u64).to_le_bytes());
                mesh_hasher.update(model_path.as_bytes());
                match md3 {
                    Ok(model) => {
                        let tris = prop_md3_triangles(prop, model);
                        mesh_hasher.update(&[1u8]);
                        mesh_hasher.update(&(tris.len() as u64).to_le_bytes());
                        for tri in &tris {
                            for corner in tri {
                                for coord in corner {
                                    let bits = if *coord == 0.0 {
                                        0.0f32.to_bits()
                                    } else {
                                        coord.to_bits()
                                    };
                                    mesh_hasher.update(&bits.to_le_bytes());
                                }
                            }
                        }
                        module_tris.extend(tris);
                    }
                    Err(why) => {
                        mesh_hasher.update(&[0u8]);
                        self.notes.push(format!("prop {}: {why}", prop.name));
                    }
                }
            }
            if any_solid_ja {
                self.ja_prop_mesh_digests
                    .insert(module.clone(), *mesh_hasher.finalize().as_bytes());
            }
            if !module_tris.is_empty() {
                self.ja_prop_triangles.insert(module.clone(), module_tris);
            }
        }
        Ok(())
    }

    /// Lazily opens and caches the Jedi Academy [`vfs::ja::JaStack`] from the
    /// explicit Jedi Academy install supplied to this [`LevelData`].
    pub fn ja_stack(&self) -> Result<Arc<vfs::ja::JaStack>, String> {
        self.ja_stack
            .get_or_init(|| {
                let install = self.ja_install.as_ref().ok_or_else(|| {
                    format!(
                        "Jedi Academy is not installed (set {})",
                        Game::JediAcademy.env_var()
                    )
                })?;
                let index = DirIndex::of_install(install).map_err(|err| err.to_string())?;
                Ok(Arc::new(vfs::ja::JaStack::open(&index)))
            })
            .clone()
    }

    /// Returns the cached Jedi Academy [`vfs::ja::JaStack`] if it was already
    /// opened, without triggering a new scan of the Jedi Academy install.
    pub fn ja_stack_if_loaded(&self) -> Option<Arc<vfs::ja::JaStack>> {
        self.ja_stack
            .get()
            .and_then(|res| res.as_ref().ok().cloned())
    }

    /// Attaches the lazy [`map_build::MapProvider`] created for this install's
    /// map recipes and cuts.
    pub fn set_map_provider(&mut self, provider: Arc<map_build::MapProvider>) {
        self.map_provider = Some(provider);
    }

    /// The lazy [`map_build::MapProvider`] serving this install's recipe maps,
    /// if the profile defines any `maps/<module>.toml`.
    pub fn map_provider(&self) -> Option<&Arc<map_build::MapProvider>> {
        self.map_provider.as_ref()
    }

    /// Merged area additions for `module` (looked up by lowercase module name).
    pub fn area(&self, module: &str) -> Option<&AreaFile> {
        self.areas.get(&module.to_ascii_lowercase())
    }

    /// Merged map recipe for `module` (looked up by lowercase module name).
    pub fn map(&self, module: &str) -> Option<&MapFile> {
        self.maps.get(&module.to_ascii_lowercase())
    }

    /// Merged Jedi Academy cut file for `stem` (looked up by lowercase file stem).
    pub fn cut(&self, stem: &str) -> Option<&CutFile> {
        self.cuts.get(&stem.to_ascii_lowercase())
    }

    /// Latest mod's kept bake for `module` (looked up by lowercase module name).
    pub fn bake(&self, module: &str) -> Option<&BakeSource> {
        self.bakes.get(&module.to_ascii_lowercase())
    }

    /// World-space collision triangles of solid Jedi Academy props for `module`.
    pub fn ja_prop_triangles(&self, module: &str) -> &[[[f32; 3]; 3]] {
        self.ja_prop_triangles
            .get(&module.to_ascii_lowercase())
            .map_or(&[], Vec::as_slice)
    }

    /// Digest of the simulation part of all merged maps (`maps_sim`, domain
    /// tag `kjk-maps-sim-v1`), covering every map recipe without its sky,
    /// every referenced Jedi Academy cut, and every installed Jedi Academy
    /// `.bsp` digest. Returns `None` when the profile defines no maps.
    pub fn maps_sim_digest(&self) -> Option<[u8; 32]> {
        map_build::maps_sim_digest(&self.maps, &self.cuts, &self.ja_level_digests)
    }

    /// Digest of visual map data (`ja_sky` and cut files) for
    /// `full_profile_digest`, so changing a map's sky invalidates local visual
    /// caches without affecting `sim_profile_digest`. Returns `None` when the
    /// profile has neither maps nor cuts.
    pub fn maps_visual_digest(&self) -> Option<[u8; 32]> {
        if self.maps.is_empty() && self.cuts.is_empty() {
            return None;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-maps-visual-v1\n");
        hasher.update(&(self.maps.len() as u64).to_le_bytes());
        for (module, map) in &self.maps {
            hasher.update(&(module.len() as u64).to_le_bytes());
            hasher.update(module.as_bytes());
            match &map.ja_sky {
                Some(sky) => {
                    hasher.update(&[1]);
                    hasher.update(&(sky.len() as u64).to_le_bytes());
                    hasher.update(sky.as_bytes());
                }
                None => {
                    hasher.update(&[0]);
                }
            }
        }
        hasher.update(&(self.cuts.len() as u64).to_le_bytes());
        for (stem, cut) in &self.cuts {
            hasher.update(&(stem.len() as u64).to_le_bytes());
            hasher.update(stem.as_bytes());
            hasher.update(&cut.sim_digest());
        }
        Some(*hasher.finalize().as_bytes())
    }

    /// Digest of the simulation part of all merged area files (`areas_sim`),
    /// including the collision meshes of solid Jedi Academy props as read from
    /// the player's Jedi Academy install. Returns `None` when no area has any
    /// simulation-affecting entries, so profiles without Studio sim data keep
    /// their existing `sim_profile_digest`.
    pub fn areas_sim_digest(&self) -> Option<[u8; 32]> {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-areas-sim-v1\n");
        let mut any = false;
        for (module, area) in &self.areas {
            let Some(area_sim) = area.sim_digest() else {
                continue;
            };
            any = true;
            hasher.update(&(module.len() as u64).to_le_bytes());
            hasher.update(module.as_bytes());
            hasher.update(&area_sim);
            if let Some(ja_mesh_digest) = self.ja_prop_mesh_digests.get(module) {
                hasher.update(b"ja_props\n");
                hasher.update(ja_mesh_digest);
            }
        }
        any.then(|| *hasher.finalize().as_bytes())
    }

    /// Digest of merged light kinds for the fitted-light cache key
    /// (`fitted-lights-v3`), or `None` when no mod changed any kind.
    pub fn kinds_digest(&self) -> Option<[u8; 32]> {
        (!self.kinds.is_empty()).then(|| level_data::kinds::kinds_digest(&self.kinds))
    }

    /// Digest of only the lighting fields of `module`'s merged area file, for
    /// `fitted-lights-v3`.
    pub fn area_lighting_digest(&self, module: &str) -> Option<[u8; 32]> {
        self.area(module).and_then(AreaFile::lighting_digest)
    }

    /// Whether `module` has any mod-placed lights or lamps, or `own_lights = true`
    /// (decision D23).
    pub fn has_mod_lights(&self, module: &str) -> bool {
        self.area(module).is_some_and(AreaFile::has_mod_lights)
    }
}

/// Transforms a solid Jedi Academy prop's MD3 surface triangles into world
/// space using portable trigonometry (`collision::trig::sin_cos_deg`) and
/// `collision::UNIT`. Surfaces named `tag_*` carry no geometry and are skipped.
/// Winding is flipped from Quake 3 clockwise to counter-clockwise so normals
/// face outward.
pub fn prop_md3_triangles(prop: &Prop, md3: &fmt_ja::md3::Md3) -> Vec<[[f32; 3]; 3]> {
    let (sin, cos) = collision::trig::sin_cos_deg(prop.yaw);
    let scale = collision::UNIT * prop.scale;
    let place = |point: [f32; 3]| -> [f32; 3] {
        let [x, y, z] = point.map(|value| value * scale);
        [
            prop.position[0] + x * cos - y * sin,
            prop.position[1] + x * sin + y * cos,
            prop.position[2] + z,
        ]
    };
    let mut out = Vec::new();
    for surface in &md3.surfaces {
        if surface.name.to_ascii_lowercase().starts_with("tag_") {
            continue;
        }
        for triangle in &surface.triangles {
            let corner = |at: u32| {
                surface
                    .positions
                    .get(at as usize)
                    .map(|point| place(*point))
            };
            if let (Some(a), Some(b), Some(c)) = (
                corner(triangle[0]),
                corner(triangle[1]),
                corner(triangle[2]),
            ) {
                out.push([a, c, b]);
            }
        }
    }
    out
}
