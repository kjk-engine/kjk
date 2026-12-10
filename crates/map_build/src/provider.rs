//! Lazy [`vfs::provider::ResourceProvider`] implementation (`MapProvider`)
//! and stock-install-only KOTOR room reader (`StockKotorSource`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use fmt_odyssey::ResType;
use level_data::cut::CutFile;
use level_data::map::{MapFile, MapRoom, RoomSource};
use store::Store;
use vfs::ja::JaStack;
use vfs::provider::{ModuleManifest, PartSpec, ProvidedResource, ResourceProvider};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game, Install};

use crate::BUILDER_VERSION;
use crate::cache;
use crate::ja::{self, BuiltSky};
use crate::ja_files::{Files, level_path, stack_from_install, stack_from_root};
use crate::kotor;

/// Resource prefixes that Jedi Academy room textures and lightmaps can use.
const JA_DYNAMIC_PREFIXES: &[&str] = &[
    "lm", "jl", "jb", "jt", "jsnw", "jsand", "jgravel", "jmud", "jwater", "j_met",
];

/// Where a [`MapProvider`] reads Jedi Academy archives from, opened lazily
/// only when a Jedi Academy room, sky or light grid is requested.
#[derive(Clone, Debug)]
pub enum JaInstall {
    /// A discovered Jedi Academy install on disk.
    Install(Install),
    /// A root folder holding Jedi Academy's `base/` (useful for tests).
    Root(PathBuf),
    /// An already-opened Jedi Academy archive stack.
    Stack(Arc<JaStack>),
}

impl JaInstall {
    fn open(&self) -> Result<Arc<JaStack>, String> {
        match self {
            JaInstall::Install(install) => stack_from_install(install).map(Arc::new),
            JaInstall::Root(root) => stack_from_root(root).map(Arc::new),
            JaInstall::Stack(stack) => Ok(Arc::clone(stack)),
        }
    }
}

/// Counters recording what a [`MapProvider`] actually built or loaded from
/// the content-addressed store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BuildStats {
    /// How many module metadata bundles (IFO/LYT/VIS) were generated.
    pub meta_built: u64,
    /// How many room requests were served from the store without rebuilding.
    pub cache_hits: u64,
    /// How many rooms missed the store and were built from stock/JA installs.
    pub cache_misses: u64,
}

impl BuildStats {
    /// Total room builds attempted (cache hits plus cache misses).
    pub fn rooms_loaded(self) -> u64 {
        self.cache_hits + self.cache_misses
    }
}

#[derive(Default)]
struct BuildStatsAtomic {
    meta_built: AtomicU64,
    cache_hits: AtomicU64,
    cache_misses: AtomicU64,
}

impl BuildStatsAtomic {
    fn snapshot(&self) -> BuildStats {
        BuildStats {
            meta_built: self.meta_built.load(Ordering::Relaxed),
            cache_hits: self.cache_hits.load(Ordering::Relaxed),
            cache_misses: self.cache_misses.load(Ordering::Relaxed),
        }
    }
}

/// Reads source KOTOR rooms (models, walkmeshes and lightmaps) from the stock
/// install alone: `chitin.key` and its BIF files, global RIM files,
/// `texturepacks/`, global lips, `patch.erf` and stock module files, with
/// `include_override = false`, `include_workshop = false` and no mod layers
/// (decision D1).
pub struct StockKotorSource {
    game: Game,
    stock_index: Arc<DirIndex>,
    quality: TextureQuality,
    base: OnceLock<Result<Resolver, String>>,
    modules: Mutex<BTreeMap<String, Option<Resolver>>>,
    /// Lazy index mapping `(model_resref, MDL)` to the stock module that
    /// holds it, populated only if a source room is not in `base` or the
    /// map's `base` module.
    model_owners: OnceLock<BTreeMap<String, String>>,
}

impl fmt::Debug for StockKotorSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StockKotorSource")
            .field("game", &self.game)
            .field("quality", &self.quality)
            .finish_non_exhaustive()
    }
}

impl StockKotorSource {
    /// Creates a stock-only source from `index`, stripping any Steam Workshop
    /// items immediately so neither base archives nor stock modules can ever
    /// read from Workshop, `override/` or mod layers.
    pub fn new(game: Game, index: &DirIndex, quality: TextureQuality) -> StockKotorSource {
        StockKotorSource {
            game,
            stock_index: Arc::new(index.without_workshop()),
            quality,
            base: OnceLock::new(),
            modules: Mutex::new(BTreeMap::new()),
            model_owners: OnceLock::new(),
        }
    }

    /// The stock base resolver (`chitin.key`, global RIMs, `texturepacks/`,
    /// global lips, `patch.erf`), opened lazily on first call.
    pub fn base(&self) -> Result<&Resolver, String> {
        self.base
            .get_or_init(|| {
                Resolver::stock(self.game, &self.stock_index, self.quality)
                    .map_err(|error| error.to_string())
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    fn module_resolver(&self, module: &str) -> Result<Option<Resolver>, String> {
        let key = module.to_ascii_lowercase();
        if let Some(cached) = self
            .modules
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key)
        {
            return Ok(cached.clone());
        }
        let base = self.base()?;
        let opened = base.with_module(&self.stock_index, &key).ok();
        self.modules
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key, opened.clone());
        Ok(opened)
    }

    fn owner_of_model(&self, model: &str) -> Option<String> {
        let owners = self.model_owners.get_or_init(|| {
            let Ok(base) = self.base() else {
                return BTreeMap::new();
            };
            base.module_owners(&self.stock_index, ResType::MDL)
        });
        owners.get(&model.to_ascii_lowercase()).cloned()
    }

    /// Finds the stock resolver holding `model`'s `.mdl` (base archives first,
    /// then `preferred_module`, then the stock module that owns `model`).
    fn resolver_for_room(
        &self,
        preferred_module: Option<&str>,
        model: &str,
    ) -> Result<Resolver, String> {
        let base = self.base()?;
        if base.find(model, ResType::MDL).is_some() {
            return Ok(base.clone());
        }
        if let Some(module) = preferred_module
            && let Some(resolver) = self.module_resolver(module)?
            && resolver.find(model, ResType::MDL).is_some()
        {
            return Ok(resolver);
        }
        if let Some(owner) = self.owner_of_model(model)
            && let Some(resolver) = self.module_resolver(&owner)?
        {
            return Ok(resolver);
        }
        Ok(base.clone())
    }

    /// Whether a KOTOR room model `model` exists in the stock install.
    pub fn has_room(&self, model: &str) -> Result<bool, String> {
        let resolver = self.resolver_for_room(None, model)?;
        Ok(resolver.find(model, ResType::MDL).is_some())
    }

    /// Reads one resource `(resref, restype)` for a stock KOTOR room, trying
    /// base stock archives first and `preferred_module` (if given) next.
    pub fn read_resource(
        &self,
        preferred_module: Option<&str>,
        resref: &str,
        restype: ResType,
    ) -> Result<Option<Vec<u8>>, String> {
        let base = self.base()?;
        if let Some(bytes) = base.read(resref, restype) {
            return Ok(Some(bytes));
        }
        if let Some(module) = preferred_module
            && let Some(resolver) = self.module_resolver(module)?
            && let Some(bytes) = resolver.read(resref, restype)
        {
            return Ok(Some(bytes));
        }
        Ok(None)
    }

    /// Computes a cheap, deterministic identity for a stock KOTOR room's
    /// source files (without reading their bytes) so the `store` cache
    /// invalidates if the stock install or texture quality changes.
    fn room_identity(&self, resolver: &Resolver, model: &str, own_light: bool) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(self.quality.pack().as_bytes());
        out.push(0);
        for restype in [ResType::MDL, ResType::MDX, ResType::WOK] {
            match resolver.find(model, restype) {
                Some(found) => {
                    out.push(1);
                    write_location_stamp(&mut out, found.location);
                }
                None => out.push(0),
            }
        }
        if own_light {
            // Lightmaps live in texturepacks, patch.erf, chitin.key or the
            // room's stock module; stamp those archive files' metadata so a
            // swapped texturepack or patch.erf invalidates cached relit rooms.
            for rel in [
                "chitin.key",
                "patch.erf",
                &format!("texturepacks/{}", self.quality.pack()),
            ] {
                if let Some(path) = self.stock_index.get(rel) {
                    write_path_stamp(&mut out, path);
                }
            }
        }
        out
    }
}

fn write_location_stamp(out: &mut Vec<u8>, location: &vfs::resolver::Location) {
    out.extend_from_slice(&location.offset.to_le_bytes());
    out.extend_from_slice(&location.size.to_le_bytes());
    if let Some(held) = &location.held {
        out.push(2);
        out.extend_from_slice(blake3::hash(held).as_bytes());
    } else {
        out.push(1);
        write_path_stamp(out, &location.path);
    }
}

fn write_path_stamp(out: &mut Vec<u8>, path: &std::path::Path) {
    let text = path.to_string_lossy();
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    let meta = std::fs::metadata(path).ok();
    let len = meta.as_ref().map_or(0, std::fs::Metadata::len);
    let mtime = meta
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&mtime.to_le_bytes());
}

/// Lazy, cached resource provider for new maps (`maps/<module>.toml`) and
/// Jedi Academy room cuts (`ja/cuts/<level>.toml`).
///
/// Scoped to one `Install` (and therefore one [`Game`]), holding zero global
/// state (findings 25 and 79). Constructing a `MapProvider` builds zero
/// KOTOR or Jedi Academy rooms.
pub struct MapProvider {
    game: Game,
    stock: StockKotorSource,
    maps: BTreeMap<String, MapFile>,
    /// Cut files indexed by normalized lowercase level path (`maps/t1_sour.bsp`).
    cuts: BTreeMap<String, CutFile>,
    ja_install: Option<JaInstall>,
    ja_stack: OnceLock<Result<Arc<JaStack>, String>>,
    ja_level_digests: Mutex<BTreeMap<String, String>>,
    ja_light_grids: Mutex<BTreeMap<String, Arc<fmt_ja::bsp::LightGrid>>>,
    skies: Mutex<BTreeMap<String, Arc<BuiltSky>>>,
    store: Option<Store>,
    builder_version: u32,
    stats: BuildStatsAtomic,
}

impl fmt::Debug for MapProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MapProvider")
            .field("game", &self.game)
            .field("maps", &self.maps.keys().collect::<Vec<_>>())
            .field("cuts", &self.cuts.keys().collect::<Vec<_>>())
            .field("builder_version", &self.builder_version)
            .finish_non_exhaustive()
    }
}

impl MapProvider {
    /// Creates a lazy provider for `game`'s recipes `maps` and Jedi Academy
    /// `cuts`. Builds zero rooms on construction.
    ///
    /// `kotor_index` is stripped of any Steam Workshop items internally so
    /// source KOTOR rooms are read from the stock install alone (decision D1).
    pub fn new(
        game: Game,
        kotor_index: &DirIndex,
        quality: TextureQuality,
        maps: BTreeMap<String, MapFile>,
        cuts: BTreeMap<String, CutFile>,
        ja_install: Option<JaInstall>,
        store: Option<Store>,
    ) -> MapProvider {
        let normalized_maps = maps
            .into_iter()
            .map(|(key, map)| (key.to_ascii_lowercase(), map))
            .collect();
        let normalized_cuts = cuts
            .into_values()
            .map(|cut| (level_path(&cut.level), cut))
            .collect();
        MapProvider {
            game,
            stock: StockKotorSource::new(game, kotor_index, quality),
            maps: normalized_maps,
            cuts: normalized_cuts,
            ja_install,
            ja_stack: OnceLock::new(),
            ja_level_digests: Mutex::new(BTreeMap::new()),
            ja_light_grids: Mutex::new(BTreeMap::new()),
            skies: Mutex::new(BTreeMap::new()),
            store,
            builder_version: BUILDER_VERSION,
            stats: BuildStatsAtomic::default(),
        }
    }

    /// Overrides the builder version used in store cache keys (defaults to
    /// [`BUILDER_VERSION`]). Intended for tests verifying cache invalidation.
    pub fn with_builder_version(mut self, version: u32) -> MapProvider {
        self.builder_version = version;
        self
    }

    /// The game this provider targets (`k1` or `tsl`).
    pub fn game(&self) -> Game {
        self.game
    }

    /// The stock-install-only KOTOR source used to read source rooms.
    pub fn stock(&self) -> &StockKotorSource {
        &self.stock
    }

    /// Snapshot of how many rooms were built vs served from the store.
    pub fn stats(&self) -> BuildStats {
        self.stats.snapshot()
    }

    /// The map recipe for `module`, if this provider serves it.
    pub fn map(&self, module: &str) -> Option<&MapFile> {
        self.maps.get(&module.to_ascii_lowercase())
    }

    /// Whether `module` has any room cut from a Jedi Academy level.
    pub fn has_ja_rooms(&self, module: &str) -> bool {
        self.map(module).is_some_and(|map| {
            map.rooms
                .iter()
                .any(|room| matches!(room.source, RoomSource::Ja { .. }))
        })
    }

    /// Whether room copy `room_copy_name` (for example `my_map_02`) in
    /// `module` was built from a Jedi Academy level.
    pub fn is_ja_room(&self, module: &str, room_copy_name: &str) -> bool {
        let Some(map) = self.map(module) else {
            return false;
        };
        map.rooms.iter().enumerate().any(|(index, room)| {
            matches!(room.source, RoomSource::Ja { .. })
                && kotor::room_name(&map.module, index).eq_ignore_ascii_case(room_copy_name)
        })
    }

    fn ja_stack(&self) -> Result<&Arc<JaStack>, String> {
        self.ja_stack
            .get_or_init(|| match &self.ja_install {
                Some(install) => install.open(),
                None => Err("Jedi Academy is not installed".to_string()),
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    fn ja_files(&self) -> Result<Files<'_>, String> {
        let stack = self.ja_stack()?;
        Ok(Files::with_store(stack, self.store.clone()))
    }

    /// Reads and caches the BLAKE3 digest of the installed Jedi Academy level
    /// `level` (normalized path such as `maps/t1_sour.bsp`).
    fn actual_ja_digest(&self, path: &str) -> Result<String, String> {
        if let Some(digest) = self
            .ja_level_digests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(path)
            .cloned()
        {
            return Ok(digest);
        }
        let files = self.ja_files()?;
        let digest = crate::ja_level_digest(&files, path)?;
        self.ja_level_digests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(path.to_string(), digest.clone());
        Ok(digest)
    }

    /// Checks every Jedi Academy cut referenced by this provider's maps
    /// against the installed Jedi Academy level files. Returns one error
    /// message per missing or mismatched level (naming the level).
    pub fn check_ja_digests(&self) -> Vec<String> {
        let referenced = crate::referenced_ja_levels(&self.maps);
        if referenced.is_empty() {
            return Vec::new();
        }
        let files = match self.ja_files() {
            Ok(files) => files,
            Err(error) => return vec![error],
        };
        let mut errors = Vec::new();
        for level in referenced {
            let Some(cut) = self.cuts.get(&level) else {
                errors.push(format!(
                    "{level}: no cut file found in ja/cuts/ for this level"
                ));
                continue;
            };
            if let Err(error) = crate::check_ja_cut_digest(&files, cut) {
                errors.push(error);
            }
        }
        errors
    }

    /// The Jedi Academy sky box for `module`, lazily built and cached on this
    /// provider instance (scoped to this provider's [`Game`], finding 79).
    pub fn sky_of(&self, module: &str) -> Result<Option<Arc<BuiltSky>>, String> {
        let module = module.to_ascii_lowercase();
        let Some(farbox) = self.maps.get(&module).and_then(|map| map.ja_sky.as_deref()) else {
            return Ok(None);
        };
        if let Some(cached) = self
            .skies
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&module)
            .cloned()
        {
            return Ok(Some(cached));
        }
        let files = self.ja_files()?;
        let built = Arc::new(ja::build_sky(&files, &module, farbox)?);
        self.skies
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(module, Arc::clone(&built));
        Ok(Some(built))
    }

    /// Samples Jedi Academy's light grid at `at` (metres) for a prop standing
    /// in `room_copy_name` of `module`, when that room came from a Jedi
    /// Academy level. Scoped to this provider (zero globals, finding 79).
    pub fn grid_light(
        &self,
        module: &str,
        room_copy_name: &str,
        at: [f32; 3],
    ) -> Option<(asset_ja::light_grid::ModelLight, f32)> {
        let map = self.map(module)?;
        let (room, level) = map.rooms.iter().enumerate().find_map(|(index, room)| {
            let RoomSource::Ja { level, .. } = &room.source else {
                return None;
            };
            kotor::room_name(&map.module, index)
                .eq_ignore_ascii_case(room_copy_name)
                .then_some((room, level_path(level)))
        })?;
        let grid = self.light_grid_for(&level)?;
        Some(ja::sample_grid_light(
            &grid,
            room.from,
            room.position,
            room.yaw,
            at,
        ))
    }

    fn light_grid_for(&self, path: &str) -> Option<Arc<fmt_ja::bsp::LightGrid>> {
        if let Some(grid) = self
            .ja_light_grids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(path)
            .cloned()
        {
            return Some(grid);
        }
        let files = self.ja_files().ok()?;
        let bytes = files.read(path)?;
        let bsp = fmt_ja::bsp::parse(&bytes).ok()?;
        let grid = Arc::new(bsp.light_grid);
        self.ja_light_grids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(path.to_string(), Arc::clone(&grid));
        Some(grid)
    }

    /// Builds (or reads from `store`) room `room_index` of `module`.
    pub fn build_room(
        &self,
        module: &str,
        room_index: usize,
    ) -> Result<Vec<ProvidedResource>, String> {
        let module_key = module.to_ascii_lowercase();
        let map = self
            .maps
            .get(&module_key)
            .ok_or_else(|| format!("no map recipe for module {module_key}"))?;
        let room = map
            .rooms
            .get(room_index)
            .ok_or_else(|| format!("module {module_key} has no room index {room_index}"))?;
        let copy_name = kotor::room_name(&map.module, room_index);
        let own_light = kotor::own_light(map, room_index);
        match &room.source {
            RoomSource::Kotor { model } => {
                self.build_kotor_room(map, room, room_index, &copy_name, own_light, model)
            }
            RoomSource::Ja {
                level,
                room: ja_room,
            } => self.build_ja_room(map, room, room_index, &copy_name, own_light, level, ja_room),
        }
    }

    fn build_kotor_room(
        &self,
        map: &MapFile,
        room: &MapRoom,
        room_index: usize,
        copy_name: &str,
        own_light: bool,
        model: &str,
    ) -> Result<Vec<ProvidedResource>, String> {
        let resolver = self.stock.resolver_for_room(Some(&map.base), model)?;
        let identity = self.stock.room_identity(&resolver, model, own_light);
        let store_kind = cache::store_kind(self.game, self.builder_version);
        let key = cache::room_key(
            self.builder_version,
            self.game,
            &map.module,
            room_index,
            own_light,
            room,
            None,
            &identity,
        );
        if let Some(store) = &self.store
            && let Some(cached) = cache::get_bundle(store, &store_kind, &key)
        {
            self.stats.cache_hits.fetch_add(1, Ordering::Relaxed);
            return Ok(cached);
        }
        let read = |resref: &str, restype: ResType| resolver.read(resref, restype);
        let built = kotor::room_copy(room, copy_name, own_light, &read)?;
        let resources: Vec<ProvidedResource> = built
            .into_iter()
            .map(|(resref, restype, bytes)| ProvidedResource {
                resref,
                restype,
                bytes: bytes.into(),
            })
            .collect();
        self.stats.cache_misses.fetch_add(1, Ordering::Relaxed);
        if let Some(store) = &self.store {
            cache::put_bundle(store, &store_kind, &key, &resources);
        }
        Ok(resources)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_ja_room(
        &self,
        map: &MapFile,
        room: &MapRoom,
        room_index: usize,
        copy_name: &str,
        own_light: bool,
        level: &str,
        ja_room: &str,
    ) -> Result<Vec<ProvidedResource>, String> {
        let path = level_path(level);
        let cut = self.cuts.get(&path).ok_or_else(|| {
            format!(
                "the map {} uses Jedi Academy level {path}, which has no cut file in ja/cuts/",
                map.module
            )
        })?;
        // Verify the installed JA level matches the cut's digest BEFORE
        // consulting the cache so a changed/wrong JA install is always refused.
        let actual_digest = self.actual_ja_digest(&path)?;
        if !cut.digest.eq_ignore_ascii_case(&actual_digest) {
            return Err(format!(
                "The installed {path} is not the file its rooms were cut from (installed digest {actual_digest}, cut expects {}).",
                cut.digest
            ));
        }

        let store_kind = cache::store_kind(self.game, self.builder_version);
        let key = cache::room_key(
            self.builder_version,
            self.game,
            &map.module,
            room_index,
            own_light,
            room,
            Some(cut),
            actual_digest.as_bytes(),
        );
        if let Some(store) = &self.store
            && let Some(cached) = cache::get_bundle(store, &store_kind, &key)
        {
            self.stats.cache_hits.fetch_add(1, Ordering::Relaxed);
            return Ok(cached);
        }

        let files = self.ja_files()?;
        let mut wanted = BTreeSet::new();
        wanted.insert(ja_room.to_string());
        let built_level = ja::build_ja_rooms(&files, cut, Some(&wanted))?;
        self.ja_light_grids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(path.clone(), Arc::clone(&built_level.light_grid));

        let built_room = built_level
            .rooms
            .into_iter()
            .find(|built| built.room == ja_room)
            .ok_or_else(|| format!("{path}: cut has no room {ja_room:?}"))?;

        let raw_map: BTreeMap<(String, ResType), Vec<u8>> = built_room
            .files
            .into_iter()
            .map(|(resref, restype, bytes)| ((resref.to_ascii_lowercase(), restype), bytes))
            .collect();
        let read = |resref: &str, restype: ResType| {
            raw_map
                .get(&(resref.to_ascii_lowercase(), restype))
                .cloned()
        };
        let copy_files = kotor::room_copy(room, copy_name, own_light, &read)?;

        let mut resources: Vec<ProvidedResource> = Vec::new();
        let mut seen: BTreeSet<(String, ResType)> = BTreeSet::new();
        for (resref, restype, bytes) in copy_files {
            let lower = resref.to_ascii_lowercase();
            if seen.insert((lower.clone(), restype)) {
                resources.push(ProvidedResource {
                    resref: lower,
                    restype,
                    bytes: bytes.into(),
                });
            }
        }
        // Carry over the JA room's textures (`jt...`, `jsnw...`, etc. TGA/TXI)
        // and lightmaps (`jl...`, `jb...` TGA) alongside the placed room copy.
        let source_resref = built_room.resref.to_ascii_lowercase();
        for ((resref, restype), bytes) in raw_map {
            let is_unplaced_source = resref == source_resref
                && matches!(restype, ResType::MDL | ResType::MDX | ResType::WOK);
            let is_replaced_lightmap = own_light
                && restype == ResType::TGA
                && (resref.starts_with("jl") || resref.starts_with("jb"));
            if is_unplaced_source || is_replaced_lightmap {
                continue;
            }
            if seen.insert((resref.clone(), restype)) {
                resources.push(ProvidedResource {
                    resref,
                    restype,
                    bytes: bytes.into(),
                });
            }
        }

        self.stats.cache_misses.fetch_add(1, Ordering::Relaxed);
        if let Some(store) = &self.store {
            cache::put_bundle(store, &store_kind, &key, &resources);
        }
        Ok(resources)
    }
}

impl ResourceProvider for MapProvider {
    fn modules(&self) -> Vec<String> {
        self.maps.keys().cloned().collect()
    }

    fn has_module(&self, module: &str) -> bool {
        self.maps.contains_key(&module.to_ascii_lowercase())
    }

    fn describe(&self, module: &str) -> Option<ModuleManifest> {
        let map = self.maps.get(&module.to_ascii_lowercase())?;
        let module = map.module.to_ascii_lowercase();
        let meta_keys = vec![
            ("module".to_string(), ResType::IFO),
            (module.clone(), ResType::LYT),
            (module.clone(), ResType::VIS),
        ];
        let parts = map
            .rooms
            .iter()
            .enumerate()
            .map(|(index, room)| {
                let name = kotor::room_name(&module, index);
                let own_light = kotor::own_light(map, index);
                let known_keys = vec![
                    (name.clone(), ResType::MDL),
                    (name.clone(), ResType::MDX),
                    (name, ResType::WOK),
                ];
                let (dynamic_types, dynamic_prefixes) = match room.source {
                    RoomSource::Ja { .. } => (
                        vec![ResType::TGA, ResType::TXI],
                        JA_DYNAMIC_PREFIXES
                            .iter()
                            .map(|prefix| (*prefix).to_string())
                            .collect(),
                    ),
                    RoomSource::Kotor { .. } if own_light => (
                        vec![ResType::TPC, ResType::TGA, ResType::TXI],
                        vec!["lm".to_string()],
                    ),
                    RoomSource::Kotor { .. } => (Vec::new(), Vec::new()),
                };
                PartSpec {
                    known_keys,
                    dynamic_types,
                    dynamic_prefixes,
                }
            })
            .collect();
        Some(ModuleManifest {
            module,
            meta_keys,
            parts,
        })
    }

    fn build_meta(&self, module: &str) -> Result<Vec<ProvidedResource>, String> {
        let map = self
            .maps
            .get(&module.to_ascii_lowercase())
            .ok_or_else(|| format!("no map recipe for module {module}"))?;
        let area = map.module.to_ascii_lowercase();
        self.stats.meta_built.fetch_add(1, Ordering::Relaxed);
        Ok(vec![
            ProvidedResource {
                resref: "module".to_string(),
                restype: ResType::IFO,
                bytes: kotor::ifo(map).write().into(),
            },
            ProvidedResource {
                resref: area.clone(),
                restype: ResType::LYT,
                bytes: kotor::layout(map).write().into(),
            },
            ProvidedResource {
                resref: area,
                restype: ResType::VIS,
                bytes: kotor::visibility(map).write().into(),
            },
        ])
    }

    fn build_part(&self, module: &str, part: usize) -> Result<Vec<ProvidedResource>, String> {
        self.build_room(module, part)
    }
}
