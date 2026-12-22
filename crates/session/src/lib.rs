//! Module installs as transactions: a `Plan` resolves everything a module
//! needs (its IR, its objects as the sim's facts, its collision, where a
//! player arrives) and fails with a typed `PlanError` before anything
//! running is touched; `Plan::commit` then swaps the sim's world in one
//! call and returns the `Announcement` a remote client installs the same
//! module from (I15 carries it). A client builds its own plan from the
//! announcement (`Request::of`), checks it matches (`Plan::check`), commits,
//! and checks it reached the host's state (`Announcement::check_after`).
//!
//! Files come through `asset_odyssey::module::Source` (the resolver opened
//! with the module), so this crate does no I/O of its own. The render
//! side (the scene, the loading screen) is the host's: it plans the scene
//! from `Plan::ir` alongside.
//!
//! See `docs/LIFECYCLE.md`.

pub mod area_additions;
pub mod classes;
pub mod codex;
pub mod combat_mode;
mod doors;
pub mod encounters;
pub mod imported;
mod items;
pub mod ja_anims;
pub mod journal;
mod library;
pub mod links;
pub mod lobby;
mod minigame;
pub mod mod_hooks;
pub mod odyssey_anim;
pub use minigame::probes as minigame_probes;
mod objects;
mod parallel;
mod pazaak;
pub mod portraits;
pub mod recording_source;
pub mod rows;
mod sheets;
mod sim_bounds;
pub mod view_rig;
pub mod workshop;

pub use collision_odyssey::Collision;
use fmt_odyssey::ResType;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use asset_odyssey::module::{AreaIr, ModuleIr, ModuleRefusal, Source};
use sim::motion::AnimTable;
use sim::{Announcement, InstallError, Level, Mismatch, SimWorld, WorldConfig};

pub use area_additions::AreaAdditions;
pub use doors::door_open_ms;
pub use items::item_catalog;
pub use library::{
    clear_static_libraries_cache, clip_names, clip_probes, dialog_animations, gather_probes,
    health_regeneration, mod_power_shapes, regeneration, voice_resolution_probes,
};
pub use objects::{lock as lock_facts, module_data};
use parallel::Recent;
pub use parallel::{load_map, par_map, par_slices};
pub use recording_source::{
    COLD_COLLISION_TXI_RESTYPES, RecordingSource, SIM_ALLOWED_RESTYPES, SourceOp, SourceRead,
    is_sim_allowed_restype,
};
pub use sheets::{
    BulkRow, blade_probes, bulk_census, bulk_probes, force_cost_probes, placeable_facts,
    speed_probes, talents,
};

/// What to install: a module of a game, arriving at a door or waypoint (or
/// the module's entry), for a world of `seats` players.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// `k1` or `tsl`.
    pub game: String,
    pub module: String,
    pub arrival: Option<String>,
    /// The players the world has: the plan checks there is room for all of
    /// them where they arrive.
    pub seats: u8,
    /// The players driving a body when the module is planned (I30 P21):
    /// what its encounters scale by. 1 unless set (`with_players`); a
    /// running world's plan takes `Snapshot::players_for`.
    pub players: u8,
    /// The collision the area is built with: the session's (`collision`)
    /// unless set (`with_collision`).
    pub collision: Collision,
}

/// The session's collision (`collision_odyssey::Collision::code`): the
/// player's choice when the session started, or the host's for a joined
/// player. Every request made from then on takes it.
static COLLISION: AtomicU8 = AtomicU8::new(Collision::Limited as u8);

/// The collision this process's sessions build their areas with.
pub fn collision() -> Collision {
    Collision::from_code(COLLISION.load(Ordering::Relaxed)).unwrap_or(Collision::Limited)
}

/// Sets the collision for every request made from now on (`collision`):
/// at a session's start, before its first plan.
pub fn set_collision(mode: Collision) {
    COLLISION.store(mode.code(), Ordering::Relaxed);
}

/// Whether Initiative 6's load-time and frame-pacing optimizations are enabled
/// (`KJK_LOAD_PACE_OPT`, default on; `0`/`off`/`false` disables for A/B testing).
pub fn load_pace_opt_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("KJK_LOAD_PACE_OPT").map_or(true, |value| {
            !matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "0" | "off" | "false"
            )
        })
    })
}

/// Install-static script-library extras (`global.jrl`, XP tables, class tables,
/// workshop tables) shared across area plans for the same install fingerprint.
struct StaticExtras {
    quests: sim::script::journal::Quests,
    experience: sim::script::xp::Experience,
    classes: sim::levels::Classes,
    workshop: sim::inventory::workshop::Workshop,
}

/// The extras of the last 4 installs and games planned, by the install's
/// fingerprint and the game.
static STATIC_EXTRAS: Recent<([u8; 32], String), StaticExtras> = Recent::new(4);

fn load_static_extras(
    source: &dyn Source,
    bakes: Option<&Bakes>,
    game: &str,
) -> Result<Arc<StaticExtras>, PlanError> {
    if rules::task_budget::is_tainted_or_cancelled() {
        return Err(PlanError::Cancelled);
    }
    let cacheable = bakes.is_some()
        && source.own_names(ResType::TWO_DA).is_empty()
        && source.own_names(ResType::JRL).is_empty();
    let key = cacheable.then(|| (bakes.expect("checked above").world, game.to_string()));
    let built = STATIC_EXTRAS.get_or_build(key, || {
        let (bg_workers, _permits) = if rules::task_budget::is_background() {
            rules::task_budget::acquire_workers(4)
        } else {
            (4, None)
        };
        let result = if bg_workers < 4 {
            StaticExtras {
                quests: journal::quests(source),
                experience: journal::experience(source),
                classes: classes::classes(source),
                workshop: workshop::workshop(source),
            }
        } else {
            let inherited = rules::task_budget::current();
            std::thread::scope(|scope| {
                let i1 = inherited.clone();
                let quests = scope.spawn(move || {
                    let _g = i1.as_ref().map(rules::task_budget::TaskBudget::enter);
                    journal::quests(source)
                });
                let i2 = inherited.clone();
                let experience = scope.spawn(move || {
                    let _g = i2.as_ref().map(rules::task_budget::TaskBudget::enter);
                    journal::experience(source)
                });
                let i3 = inherited.clone();
                let classes = scope.spawn(move || {
                    let _g = i3.as_ref().map(rules::task_budget::TaskBudget::enter);
                    classes::classes(source)
                });
                let workshop = workshop::workshop(source);
                StaticExtras {
                    quests: quests.join().expect("quests thread does not panic"),
                    experience: experience.join().expect("experience thread does not panic"),
                    classes: classes.join().expect("classes thread does not panic"),
                    workshop,
                }
            })
        };
        if rules::task_budget::is_tainted_or_cancelled() {
            None
        } else {
            Some(result)
        }
    });
    match built {
        Some(extras) => Ok(extras),
        None => Err(PlanError::Cancelled),
    }
}

/// Deterministic digest of cached `STATIC_EXTRAS` for `(source, bakes, game)`
/// (used by the B1 cancel-corruption spike to verify zero partial table leaks).
pub fn static_extras_digest(
    source: &dyn Source,
    bakes: Option<&Bakes>,
    game: &str,
) -> Option<[u8; 32]> {
    let extras = load_static_extras(source, bakes, game).ok()?;
    let mut h = blake3::Hasher::new();
    h.update(format!("{:?}", extras.quests).as_bytes());
    h.update(format!("{:?}", extras.experience).as_bytes());
    h.update(format!("{:?}", extras.classes).as_bytes());
    h.update(format!("{:?}", extras.workshop).as_bytes());
    Some(*h.finalize().as_bytes())
}

/// Clears process-wide static-table caches (`STATIC_EXTRAS`) for isolated
/// cancel-corruption testing.
pub fn clear_static_extras_cache() {
    STATIC_EXTRAS.clear();
}

impl Request {
    pub fn new(game: &str, module: &str, arrival: Option<&str>, seats: u8) -> Request {
        Request {
            game: game.to_ascii_lowercase(),
            module: module.to_ascii_lowercase(),
            arrival: arrival
                .filter(|tag| !tag.is_empty())
                .map(str::to_ascii_lowercase),
            seats,
            players: 1,
            collision: collision(),
        }
    }

    /// This request, built with `collision`.
    pub fn with_collision(self, collision: Collision) -> Request {
        Request { collision, ..self }
    }

    /// This request, planned for `players` (at least one).
    pub fn with_players(self, players: u8) -> Request {
        Request {
            players: players.max(1),
            ..self
        }
    }

    /// The install a host announced.
    pub fn of(announcement: &Announcement) -> Request {
        Request::new(
            &announcement.game,
            &announcement.module,
            announcement.arrival(),
            announcement.seats,
        )
        .with_players(announcement.players)
    }
}

/// Why a module cannot be installed. Nothing running was touched.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanError {
    /// The module's files do not make a module.
    Module(String, ModuleRefusal),
    /// It has no area.
    NoArea(String),
    /// `surfacemat.2da` does not resolve.
    NoSurfaces,
    /// A built-in clip or link file does not parse, or names what the
    /// module does not have.
    Data(String),
    /// Not every seat's player can stand where the module is entered (or
    /// the world would have more seats than it can hold).
    Arrival(InstallError),
    /// The plan was cooperatively cancelled before completion.
    Cancelled,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::Module(module, refusal) => write!(f, "{module}: {refusal:?}"),
            PlanError::NoArea(module) => write!(f, "{module}: no area"),
            PlanError::NoSurfaces => f.write_str("surfacemat.2da does not resolve"),
            PlanError::Data(error) => f.write_str(error),
            PlanError::Arrival(error) => write!(f, "arrival: {error}"),
            PlanError::Cancelled => f.write_str("plan cancelled"),
        }
    }
}

impl std::error::Error for PlanError {}

/// A module resolved and ready to commit.
pub struct Plan {
    pub request: Request,
    pub ir: ModuleIr,
    /// The entry area's index in `ir.areas`.
    pub area: usize,
    /// What the sim runs: the collision, the animation lengths and the
    /// module's objects.
    pub level: Level,
    pub facts: Facts,
}

/// What a plan found, for reports.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// Objects by kind.
    pub counts: Vec<(&'static str, usize)>,
    /// Doors and triggers leading to a module (their own included):
    /// (kind, tag, module, arrival).
    pub exits: Vec<(&'static str, String, String, String)>,
    /// Link overrides applied, and event scripts recorded (not run).
    pub overridden: usize,
    /// Creatures whose sheet was read (the rest fight as commoners).
    pub sheets: usize,
    /// The encounter overrides applied for the plan's players (I28).
    pub encounter: encounters::Applied,
    pub scripts: usize,
    /// Compiled scripts the level carries (`sim::script::Library`): those
    /// the hooks name and those they name in turn; and the time to read
    /// them (ms). None without the game's `nwscript.nss`.
    pub library: Option<usize>,
    pub script_ms: f64,
    /// Item templates scripts may make (`sim::inventory::Catalog`), and the
    /// time to read them (ms).
    pub items: usize,
    pub items_ms: f64,
    /// Creature templates the party and scripts may make.
    pub creatures: usize,
    pub brushes: usize,
    /// Milliseconds: the module IR and objects, the collision and its
    /// navigation mesh.
    pub read_ms: f64,
    pub collision_ms: f64,
    /// The collision and navigation mesh came from an `AreaCache`.
    pub cached: bool,
    /// The script library's gathering came from the store.
    pub gathered_stored: bool,
    /// The area's table-declared loading screen name from `loadscreens.2da`
    /// (`BmpResRef`), resolved without probing presentation `TPC` art (`Seam 10`).
    /// The render host (`Installer::loading_screen`) still checks `load_<module>.tpc` first.
    pub load_screen: Option<String>,
    /// The creature templates play may make in the module (`made_templates`).
    /// The render host reads these creatures behind the loading screen, so
    /// that it can compile the pipelines they draw with before play makes
    /// any of them (`made::Forecast`).
    pub made: Vec<String>,
}

/// Default byte budget for `AreaCache` when constructed via `Default`
/// (overridden from `HardwareBudget::area_cache_bytes` in runtime `Installer`).
pub const DEFAULT_AREA_CACHE_BYTES: usize = 256 * 1024 * 1024;

/// Minimum interval between `Store::cap` directory walks for a given bake kind
/// on the background maintenance thread.
const STORE_CAP_INTERVAL: Duration = Duration::from_secs(30);

struct BakeWork {
    store: store::Store,
    kind: String,
    key: store::Key,
    area: Area,
}

/// Bounded queue capacity so pending async bakes never pin unbounded `Area`
/// clones (and their `Remembered` memos) in RAM (M7).
const BAKE_QUEUE_CAP: usize = 4;

struct BakeWorkerState {
    tx: mpsc::SyncSender<BakeWork>,
    pending: Arc<(Mutex<usize>, Condvar)>,
}

static BAKE_WORKER: OnceLock<BakeWorkerState> = OnceLock::new();
static SYNC_STORE_CAP_COUNT: AtomicU64 = AtomicU64::new(0);

/// Number of synchronous `Store::cap` calls executed on the critical path
/// (always 0 once background maintenance is active; checked by Spike 4).
pub fn sync_store_cap_count() -> u64 {
    SYNC_STORE_CAP_COUNT.load(Ordering::Relaxed)
}

/// Waits up to `timeout` for any in-flight async `area-v7` disk bakes to finish
/// writing (called on CLI/loader shutdown so short runs still warm the store, M7).
pub fn flush_pending_bakes(timeout: Duration) {
    let Some(state) = BAKE_WORKER.get() else {
        return;
    };
    let (lock, cv) = &*state.pending;
    let deadline = Instant::now() + timeout;
    let mut guard = lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    while *guard > 0 {
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let (next, _) = cv
            .wait_timeout(guard, rem)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard = next;
    }
}

fn enqueue_bake(store: store::Store, kind: String, key: store::Key, area: Area) {
    // Never enqueue outputs from a tainted/cancelled task (B1).
    if rules::task_budget::is_tainted_or_cancelled() {
        return;
    }
    let state = BAKE_WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<BakeWork>(BAKE_QUEUE_CAP);
        let pending = Arc::new((Mutex::new(0usize), Condvar::new()));
        let pending_bg = Arc::clone(&pending);
        let _ = std::thread::Builder::new()
            .name("kjk-area-bake".into())
            .spawn(move || {
                let mut last_cap: HashMap<String, Instant> = HashMap::new();
                while let Ok(work) = rx.recv() {
                    let encoded = work.area.encode();
                    drop(work.area);
                    if work.store.put(&work.kind, &work.key, &encoded).is_ok() {
                        let now = Instant::now();
                        let should_cap = last_cap
                            .get(&work.kind)
                            .is_none_or(|prev| now.duration_since(*prev) >= STORE_CAP_INTERVAL);
                        if should_cap {
                            let _ = work.store.cap(&work.kind, AREA_BAKES_KEPT);
                            last_cap.insert(work.kind, now);
                        }
                    }
                    let (lock, cv) = &*pending_bg;
                    let mut guard = lock
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    *guard = guard.saturating_sub(1);
                    if *guard == 0 {
                        cv.notify_all();
                    }
                }
            });
        BakeWorkerState { tx, pending }
    });
    let (lock, _) = &*state.pending;
    {
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard += 1;
    }
    if state
        .tx
        .try_send(BakeWork {
            store,
            kind,
            key,
            area,
        })
        .is_err()
    {
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = guard.saturating_sub(1);
        if *guard == 0 {
            state.pending.1.notify_all();
        }
    }
}

enum InFlightState {
    Running,
    Done(Result<Area, PlanError>),
}

struct InFlightArea {
    is_background: bool,
    progress_pct: AtomicU32,
    cancel: Arc<AtomicBool>,
    state: Mutex<InFlightState>,
    cv: Condvar,
}

impl InFlightArea {
    fn new(is_background: bool, cancel: Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self {
            is_background,
            progress_pct: AtomicU32::new(0),
            cancel,
            state: Mutex::new(InFlightState::Running),
            cv: Condvar::new(),
        })
    }

    fn finish(&self, result: Result<Area, PlanError>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches!(*guard, InFlightState::Running) {
            *guard = InFlightState::Done(result);
            self.cv.notify_all();
        }
    }
}

struct CachedArea {
    key: AreaKey,
    area: Area,
    bytes: usize,
}

/// Areas built before: each one's collision and navigation mesh (the
/// costly part of a plan), by game, module, collision mode and optional
/// Studio `AreaAdditions` digest, bounded by a byte budget.
///
/// Active areas currently referenced by a live `SimWorld` (`Arc::strong_count > 1`)
/// are automatically pinned against eviction. Inactive cached areas have their
/// runtime `Remembered` trace memos cleared (`Level::forget_answers`) so they
/// retain 0 bytes of dead trace HashMaps.
pub struct AreaCache {
    /// The least recently used first.
    areas: Mutex<Vec<CachedArea>>,
    in_flight: Mutex<HashMap<AreaKey, Arc<InFlightArea>>>,
    max_bytes: AtomicUsize,
    evictions: AtomicU64,
    build_count: AtomicU64,
    imported: Option<Arc<imported::Imported>>,
    bakes: Option<Bakes>,
    sim_bounds: sim_bounds::SimBoundsCache,
}

impl Default for AreaCache {
    fn default() -> Self {
        Self::with_max_bytes(DEFAULT_AREA_CACHE_BYTES)
    }
}

/// Where areas' collision and navigation are kept between runs and across
/// worktrees: the store, and the install's world data they are built from
/// (`Fingerprint::world`'s digest) for their keys (`docs/IMPORT.md`).
pub struct Bakes {
    pub store: store::Store,
    pub world: [u8; 32],
}

/// Bump when what an area's bake holds changes (with the builders' own
/// hash, `collision_odyssey::BUILDER`, and the collision formats). It names
/// the bakes' folder too, so `kjk store gc` drops the older ones.
const AREA_FORMAT: &str = "area-v7";

/// The bytes a game's area bakes may take, the least recently used going
/// past it: every rulebook edition and data change bakes a whole new set
/// (about 2 GB for K1 or TSL) and nothing else removes the old ones, which
/// once grew to 59 GB. Three sets and more fit, for worktrees on different
/// editions.
const AREA_BAKES_KEPT: u64 = 8 << 30;

/// The scripts the game's own screens run, not named by any object: the
/// galaxy map's travel (`sim::script` runs it for the traveller).
const SCREEN_SCRIPTS: [&str; 1] = [sim::script::TRAVEL_SCRIPT];

/// What an area kept in memory is built for: a game's module under a
/// collision mode and optional `AreaAdditions` digest.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct AreaKey {
    game: String,
    module: String,
    collision: Collision,
    additions: Option<[u8; 32]>,
}

impl AreaKey {
    fn of(request: &Request, additions: Option<&AreaAdditions>) -> AreaKey {
        AreaKey {
            game: request.game.clone(),
            module: request.module.clone(),
            collision: request.collision,
            additions: additions.and_then(AreaAdditions::digest),
        }
    }
}

#[derive(Clone)]
struct Area {
    collision: Arc<collision::Level>,
    nav: Arc<collision::nav::NavMesh>,
}

impl Area {
    fn memory_bytes(&self, include_memo: bool) -> usize {
        self.collision.memory_bytes(include_memo) + self.nav.memory_bytes()
    }

    /// The collision's bytes, then the mesh's, each with its length, in
    /// LZ4 (about 60% of the size; a few milliseconds to read back, where
    /// deflate took 50 and more for a large area, against a build's hundred
    /// and more).
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for part in [self.collision.encode(), self.nav.encode()] {
            out.extend((part.len() as u64).to_le_bytes());
            out.extend(part);
        }
        lz4_flex::compress_prepend_size(&out)
    }

    /// An area `encode` wrote; `None` if it does not read (it is built
    /// again).
    fn decode(bytes: &[u8]) -> Option<Area> {
        // LZ4 expands at most 255 times: a larger size is refused before
        // anything is allocated.
        let (size, _) = bytes.split_first_chunk::<4>()?;
        if u32::from_le_bytes(*size) as usize > bytes.len().saturating_mul(255) {
            return None;
        }
        let bytes = lz4_flex::decompress_size_prepended(bytes).ok()?;
        let (len, rest) = bytes.split_first_chunk::<8>()?;
        let (collision, rest) =
            rest.split_at_checked(usize::try_from(u64::from_le_bytes(*len)).ok()?)?;
        let (len, rest) = rest.split_first_chunk::<8>()?;
        let (nav, rest) = rest.split_at_checked(usize::try_from(u64::from_le_bytes(*len)).ok()?)?;
        if !rest.is_empty() {
            return None;
        }
        Some(Area {
            collision: Arc::new(collision::Level::decode(collision).ok()?),
            nav: Arc::new(collision::nav::NavMesh::decode(nav).ok()?),
        })
    }
}

impl AreaCache {
    /// Creates an empty cache with a specific byte budget.
    pub fn with_max_bytes(max_bytes: usize) -> AreaCache {
        AreaCache {
            areas: Mutex::new(Vec::new()),
            in_flight: Mutex::new(HashMap::new()),
            max_bytes: AtomicUsize::new(max_bytes.max(1)),
            evictions: AtomicU64::new(0),
            build_count: AtomicU64::new(0),
            imported: None,
            bakes: None,
            sim_bounds: sim_bounds::SimBoundsCache::default(),
        }
    }

    /// Sets the byte budget for this cache (evicting unpinned LRU entries if
    /// currently over the new cap).
    pub fn set_max_bytes(&self, max_bytes: usize) {
        let cap = max_bytes.max(1);
        self.max_bytes.store(cap, Ordering::Release);
        if let Ok(mut areas) = self.areas.lock() {
            self.sweep_and_evict(&mut areas, None);
        }
    }

    pub fn max_bytes(&self) -> usize {
        self.max_bytes.load(Ordering::Acquire)
    }

    /// Current estimated RAM bytes held by cached areas (never locks active
    /// levels' `Remembered` memos).
    pub fn current_bytes(&self) -> usize {
        self.areas
            .lock()
            .map_or(0, |areas| areas.iter().map(|c| c.bytes).sum())
    }

    /// Total number of LRU evictions performed by this cache.
    pub fn evictions(&self) -> u64 {
        self.evictions.load(Ordering::Relaxed)
    }

    /// Total number of cold `build_area` invocations executed through this cache
    /// (used by Spike 3 single-flight tests).
    pub fn build_count(&self) -> u64 {
        self.build_count.load(Ordering::Relaxed)
    }

    /// Sum of `Remembered` memo answers across all *inactive* (`strong_count == 1`)
    /// cached levels (should always be 0 after sweep; checked by Spike 1).
    pub fn inactive_remembered_answers(&self) -> usize {
        self.areas.lock().map_or(0, |areas| {
            areas
                .iter()
                .filter(|c| Arc::strong_count(&c.area.collision) == 1)
                .map(|c| c.area.collision.remembered_answers_count())
                .sum()
        })
    }

    /// Removes all unpinned cached areas (e.g., on mod profile or game switch).
    pub fn clear(&self) {
        if let Ok(mut areas) = self.areas.lock() {
            areas.retain(|c| Arc::strong_count(&c.area.collision) > 1);
        }
        self.sim_bounds.clear();
    }

    /// A cache whose plans take `imported` (the import step's products for
    /// the install they read).
    pub fn with_imported(imported: Arc<imported::Imported>) -> AreaCache {
        AreaCache {
            imported: Some(imported),
            ..AreaCache::default()
        }
    }

    /// This cache keeping the areas it builds in `bakes` too, and taking
    /// them from there.
    pub fn with_bakes(self, bakes: Bakes) -> AreaCache {
        AreaCache {
            bakes: Some(bakes),
            ..self
        }
    }

    /// Whether it keeps areas in the store.
    pub fn bakes(&self) -> bool {
        self.bakes.is_some()
    }

    /// `request`'s area from the store, if baked there (the bake's kind and
    /// key with it, to put one built).
    fn baked(
        &self,
        request: &Request,
        additions_digest: Option<[u8; 32]>,
    ) -> (Option<Area>, Option<(String, store::Key)>) {
        let Some(bakes) = &self.bakes else {
            return (None, None);
        };
        let delay_ms = rules::task_budget::store_read_delay_ms();
        if delay_ms > 0 {
            let mut left = delay_ms;
            while left > 0 {
                if rules::task_budget::is_cancelled() {
                    return (None, None);
                }
                let step = left.min(2);
                std::thread::sleep(Duration::from_millis(step));
                left -= step;
            }
        }
        let clearance = sim::walk::CLEARANCE.to_bits().to_le_bytes();
        // The rulebook's edition: the bodies' box, step and walkable slope
        // the area is built for, and its table changes, are the book's.
        let edition = rules::EDITION.to_le_bytes();
        let collision = [request.collision.code()];
        let format = format!("{AREA_FORMAT}/{}", collision_odyssey::BUILDER);
        // Only append the additions digest when non-empty so stock module bake
        // keys stay 100% identical.
        let key = match additions_digest {
            Some(digest) => store::Key::of(
                &format,
                &[
                    &bakes.world,
                    request.game.as_bytes(),
                    request.module.as_bytes(),
                    &clearance,
                    &edition,
                    &collision,
                    &digest,
                ],
            ),
            None => store::Key::of(
                &format,
                &[
                    &bakes.world,
                    request.game.as_bytes(),
                    request.module.as_bytes(),
                    &clearance,
                    &edition,
                    &collision,
                ],
            ),
        };
        let kind = format!("bake/{}/{AREA_FORMAT}", request.game);
        let area = bakes
            .store
            .get(&kind, &key)
            .and_then(|bytes| Area::decode(&bytes));
        (area, Some((kind, key)))
    }

    fn bake_async(&self, place: Option<(String, store::Key)>, area: &Area) {
        if let (Some(bakes), Some((kind, key))) = (&self.bakes, place) {
            enqueue_bake(bakes.store.clone(), kind, key, area.clone());
        }
    }

    /// The import step's products it carries, if any.
    pub fn imported(&self) -> Option<&imported::Imported> {
        self.imported.as_deref()
    }

    /// How many areas it holds.
    pub fn len(&self) -> usize {
        self.areas.lock().map_or(0, |areas| areas.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn sweep_and_evict(&self, areas: &mut Vec<CachedArea>, protect: Option<&AreaKey>) {
        // Release dead Remembered memos on any inactive cached level so they
        // never hoard ~25 MiB per visited area.
        for entry in areas.iter_mut() {
            if Arc::strong_count(&entry.area.collision) == 1 {
                entry.area.collision.forget_answers();
                entry.bytes = entry.area.memory_bytes(false);
            }
        }
        let cap = self.max_bytes.load(Ordering::Acquire);
        let mut total: usize = areas.iter().map(|c| c.bytes).sum();
        while total > cap {
            // Find the oldest unpinned (strong_count == 1) entry that is not
            // the entry we just inserted.
            let Some(victim) = areas.iter().position(|c| {
                Arc::strong_count(&c.area.collision) == 1 && protect.is_none_or(|p| &c.key != p)
            }) else {
                break;
            };
            let removed = areas.remove(victim);
            total = total.saturating_sub(removed.bytes);
            self.evictions.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn get(&self, key: &AreaKey) -> Option<Area> {
        let mut areas = self.areas.lock().ok()?;
        // Sweep inactive memos opportunistically on cache access.
        for entry in areas.iter_mut() {
            if Arc::strong_count(&entry.area.collision) == 1 {
                entry.area.collision.forget_answers();
            }
        }
        let at = areas.iter().position(|kept| kept.key == *key)?;
        let used = areas.remove(at);
        let area = used.area.clone();
        areas.push(used);
        Some(area)
    }

    fn put(&self, key: AreaKey, area: Area) {
        if let Ok(mut areas) = self.areas.lock() {
            areas.retain(|kept| kept.key != key);
            let bytes = area.memory_bytes(false);
            areas.push(CachedArea {
                key: key.clone(),
                area,
                bytes,
            });
            self.sweep_and_evict(&mut areas, Some(&key));
        }
    }

    /// Single-flight area lookup/build with P0 preemption of slow background
    /// builds (`< 80%` complete) and off-critical-path async baking.
    fn get_or_build(
        &self,
        source: &dyn Source,
        request: &Request,
        area_ir: &AreaIr,
        additions: Option<&AreaAdditions>,
        progress: &dyn Fn(f32),
    ) -> Result<(Area, bool), PlanError> {
        let key = AreaKey::of(request, additions);
        let caller_is_bg = rules::task_budget::is_background();

        loop {
            if rules::task_budget::is_cancelled() {
                return Err(PlanError::Cancelled);
            }
            if let Some(area) = self.get(&key) {
                return Ok((area, true));
            }

            // Decide whether we build or join an existing in-flight build.
            enum Role {
                Build(Arc<InFlightArea>),
                Wait(Arc<InFlightArea>),
            }

            let role = {
                let mut map = self
                    .in_flight
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(existing) = map.get(&key).cloned() {
                    // M1: Never wait on a flight that is already marked cancelled
                    // (e.g., a replaced P0 for the same module) — supersede it immediately.
                    // B6/H3: If a foreground P0 arrives while a slow background build
                    // is < 80% complete, cancel the slow background build and start a
                    // full-speed P0 build immediately.
                    let existing_dying = existing.cancel.load(Ordering::Acquire);
                    let overtake_bg = !caller_is_bg
                        && existing.is_background
                        && existing.progress_pct.load(Ordering::Acquire) < 80;
                    if existing_dying || overtake_bg {
                        existing.cancel.store(true, Ordering::Release);
                        let fresh_cancel = rules::task_budget::current()
                            .map(|b| Arc::clone(b.cancel_flag()))
                            .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
                        let flight = InFlightArea::new(caller_is_bg, fresh_cancel);
                        map.insert(key.clone(), Arc::clone(&flight));
                        Role::Build(flight)
                    } else {
                        Role::Wait(existing)
                    }
                } else {
                    let cancel = rules::task_budget::current()
                        .map(|b| Arc::clone(b.cancel_flag()))
                        .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
                    let flight = InFlightArea::new(caller_is_bg, cancel);
                    map.insert(key.clone(), Arc::clone(&flight));
                    Role::Build(flight)
                }
            };

            match role {
                Role::Wait(existing) => {
                    let mut last_pct = 0u32;
                    let mut guard = existing
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    loop {
                        match &*guard {
                            InFlightState::Done(Ok(area)) => return Ok((area.clone(), true)),
                            InFlightState::Done(Err(PlanError::Cancelled)) => {
                                if rules::task_budget::is_cancelled() {
                                    return Err(PlanError::Cancelled);
                                }
                                // The previous builder was cancelled (e.g., superseded);
                                // retry once from the top.
                                break;
                            }
                            InFlightState::Done(Err(err)) => return Err(err.clone()),
                            InFlightState::Running => {
                                if rules::task_budget::is_cancelled() {
                                    return Err(PlanError::Cancelled);
                                }
                                let pct = existing.progress_pct.load(Ordering::Relaxed);
                                if pct > last_pct {
                                    last_pct = pct;
                                    progress((pct as f32 / 100.0).clamp(0.0, PLAN_BUILT));
                                }
                                let (next_guard, _) = existing
                                    .cv
                                    .wait_timeout(guard, Duration::from_millis(10))
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                guard = next_guard;
                            }
                        }
                    }
                }
                Role::Build(flight) => {
                    // RAII cleanup ensures waiters never hang if build panics.
                    struct FlightCleanup<'a> {
                        cache: &'a AreaCache,
                        key: AreaKey,
                        flight: Arc<InFlightArea>,
                        finished: bool,
                    }
                    impl Drop for FlightCleanup<'_> {
                        fn drop(&mut self) {
                            if !self.finished {
                                if let Ok(mut map) = self.cache.in_flight.lock()
                                    && map
                                        .get(&self.key)
                                        .is_some_and(|cur| Arc::ptr_eq(cur, &self.flight))
                                {
                                    map.remove(&self.key);
                                }
                                self.flight
                                    .finish(Err(PlanError::Data("area build panicked".into())));
                            }
                        }
                    }

                    let mut cleanup = FlightCleanup {
                        cache: self,
                        key: key.clone(),
                        flight: Arc::clone(&flight),
                        finished: false,
                    };

                    type BakePlace = (String, store::Key);
                    type BuildOutcome = Result<(Area, bool, Option<BakePlace>), PlanError>;
                    let result = (|| -> BuildOutcome {
                        if rules::task_budget::is_cancelled()
                            || flight.cancel.load(Ordering::Acquire)
                        {
                            return Err(PlanError::Cancelled);
                        }
                        let (baked, place) = self.baked(request, key.additions);
                        if rules::task_budget::is_cancelled()
                            || flight.cancel.load(Ordering::Acquire)
                        {
                            return Err(PlanError::Cancelled);
                        }
                        match baked {
                            Some(baked) => {
                                flight.progress_pct.store(90, Ordering::Release);
                                Ok((baked, true, place))
                            }
                            None => {
                                self.build_count.fetch_add(1, Ordering::Relaxed);
                                let built =
                                    build_area(source, request, area_ir, additions, &|p| {
                                        let pct = (p * 100.0).clamp(0.0, 100.0) as u32;
                                        flight.progress_pct.store(pct, Ordering::Release);
                                        progress(p);
                                    })?;
                                if rules::task_budget::is_cancelled()
                                    || flight.cancel.load(Ordering::Acquire)
                                {
                                    return Err(PlanError::Cancelled);
                                }
                                flight.progress_pct.store(100, Ordering::Release);
                                Ok((built, false, place))
                            }
                        }
                    })();

                    // Opus H6: put into cache and wake waiters BEFORE async bake!
                    let final_result = match result {
                        Ok((area, from_store, place)) => {
                            if rules::task_budget::is_tainted_or_cancelled() {
                                if let Ok(mut map) = self.in_flight.lock()
                                    && map.get(&key).is_some_and(|cur| Arc::ptr_eq(cur, &flight))
                                {
                                    map.remove(&key);
                                }
                                flight.finish(Err(PlanError::Cancelled));
                                cleanup.finished = true;
                                Err(PlanError::Cancelled)
                            } else {
                                self.put(key.clone(), area.clone());
                                if let Ok(mut map) = self.in_flight.lock()
                                    && map.get(&key).is_some_and(|cur| Arc::ptr_eq(cur, &flight))
                                {
                                    map.remove(&key);
                                }
                                flight.finish(Ok(area.clone()));
                                cleanup.finished = true;
                                if !from_store {
                                    self.bake_async(place, &area);
                                }
                                Ok((area, from_store))
                            }
                        }
                        Err(err) => {
                            if let Ok(mut map) = self.in_flight.lock()
                                && map.get(&key).is_some_and(|cur| Arc::ptr_eq(cur, &flight))
                            {
                                map.remove(&key);
                            }
                            flight.finish(Err(err.clone()));
                            cleanup.finished = true;
                            Err(err)
                        }
                    };
                    return final_result;
                }
            }
        }
    }

    /// Warms `AreaCache` (collision + nav) and `StaticExtras` for `request`
    /// without constructing a full `Plan` or touching request-specific scripts
    /// or loading-screen hints. Returns `Ok(true)` if the area was already warm.
    pub fn warm_area(
        &self,
        source: &dyn Source,
        request: &Request,
        additions: Option<&AreaAdditions>,
    ) -> Result<(ModuleIr, usize, bool), PlanError> {
        if rules::task_budget::is_cancelled() {
            return Err(PlanError::Cancelled);
        }
        let module = request.module.as_str();
        let ir = ModuleIr::build_for_sim(module, source)
            .map_err(|refusal| PlanError::Module(module.to_string(), refusal))?;
        if rules::task_budget::is_cancelled() {
            return Err(PlanError::Cancelled);
        }
        let area = entry_area(&ir, module)?;
        let (_, cached) =
            self.get_or_build(source, request, &ir.areas[area], additions, &|_| {})?;
        if rules::task_budget::is_cancelled() {
            return Err(PlanError::Cancelled);
        }
        if load_pace_opt_enabled() {
            let _ = load_static_extras(source, self.bakes.as_ref(), &request.game)?;
        }
        Ok((ir, area, cached))
    }

    /// Encodes the cached area for `(request, additions)` into deterministic
    /// LZ4 bytes (used by Spike 3.5 thread-count invariance checks).
    pub fn encoded_area_bytes(
        &self,
        request: &Request,
        additions: Option<&AreaAdditions>,
    ) -> Option<Vec<u8>> {
        let key = AreaKey::of(request, additions);
        self.get(&key).map(|a| a.encode())
    }
}

/// The item template `name` as `source` has it, the facts a catalog holds;
/// none when it does not read.
pub fn item_facts(source: &dyn Source, name: &str) -> Option<sim::inventory::ItemFacts> {
    items::facts(&mut sheets::Tables::new(source), name)
}

/// The creature template `name` as `source` has it, with its sheet; none
/// when it does not read.
pub fn creature_facts(source: &dyn Source, name: &str) -> Option<sim::module::ObjectData> {
    sheets::creature_template(&mut sheets::Tables::new(source), name)
}

/// The global variables `source`'s `globalcat.2da` declares, by lowercase
/// name, as a plan gives them to the scripts
/// (`sim::module::ModuleData::globals`).
pub fn global_catalog(source: &dyn Source) -> BTreeMap<String, sim::module::Global> {
    sheets::globals(&mut sheets::Tables::new(source))
}

/// The item templates of the module `source` was opened with that lie in
/// the module's own archives, each named for its module
/// (`sim::inventory::own_template`), as a plan names them.
pub fn module_item_catalog(source: &dyn Source, module: &str) -> sim::inventory::Catalog {
    let mut tables = sheets::Tables::new(source);
    items::own_catalog(&mut tables, source.own_names(ResType::UTI), module)
}

/// The factions' table, `repute.2da`, as a plan gives it to the scripts.
pub fn faction_table(source: &dyn Source) -> sim::module::Repute {
    sheets::repute(&mut sheets::Tables::new(source))
}

/// Pazaak's opponent decks, and the card each of `items`' templates is, as
/// a plan gives them to the scripts.
pub fn pazaak_decks(source: &dyn Source, items: &sim::inventory::Catalog) -> sim::pazaak::Decks {
    pazaak::decks(&mut sheets::Tables::new(source), items)
}

/// The placements of `request`'s module, in the order a plan of it numbers
/// them (`Level::placed`), without the area's collision, its scripts or its
/// creatures' sheets. A plan's area takes a second or more to build, and
/// this list takes a few milliseconds. The list comes from the same steps
/// as the plan's own: the entry area's instances in GIT order
/// (`module_data`), the encounters' templates, and kjk's encounter
/// overrides, which can add a placement at the end or turn a creature into
/// a waypoint. The link overrides of playtests change no placement's place
/// and are left out, as play leaves them out.
///
/// The number returned with the list says how many of its placements come
/// from the module's own data. kjk's encounter overrides add the rest
/// after them, so the original games never had those.
pub fn placements(
    source: &dyn Source,
    request: &Request,
) -> Result<(sim::module::ModuleData, usize), PlanError> {
    let module = request.module.as_str();
    let ir = ModuleIr::build_for_sim(module, source)
        .map_err(|refusal| PlanError::Module(module.to_string(), refusal))?;
    let area = entry_area(&ir, module)?;
    let talk = source.talk();
    let (mut data, _) = objects::module_data(&request.game, &ir, area, &[], talk.as_deref())
        .map_err(PlanError::Data)?;
    objects::encounters(&mut data, &ir.areas[area]);
    let own = data.placements.len();
    let changes = encounters::built_in(&request.game, module).map_err(PlanError::Data)?;
    encounters::apply(&mut data, &changes, request.players);
    Ok((data, own))
}

/// The index of `ir`'s entry area, else its first.
fn entry_area(ir: &ModuleIr, module: &str) -> Result<usize, PlanError> {
    ir.areas
        .iter()
        .position(|area| area.resref == ir.entry_area)
        .or((!ir.areas.is_empty()).then_some(0))
        .ok_or(PlanError::NoArea(module.to_string()))
}

/// The shared and module-local NPC templates in a resolver.
pub fn sandbox_creatures(
    source: &dyn Source,
    module: Option<&str>,
    report: impl Fn(&str),
) -> std::collections::BTreeMap<String, Arc<sim::module::ObjectData>> {
    let mut tables = sheets::Tables::new(source);
    let names = match module {
        Some(_) => source.own_names(ResType::UTC),
        None => source.names(ResType::UTC),
    };
    names
        .into_iter()
        .filter_map(|name| {
            let Some(mut facts) = sheets::creature_template(&mut tables, &name) else {
                report(&name);
                return None;
            };
            if facts.will_not_render {
                return None;
            }
            // Spawned NPCs use the Sandbox roster rather than advancing their source story.
            facts.scripts.clear();
            facts.conversation.clear();
            if let Some(module) = module {
                facts.template = fmt_odyssey::own_template(&name, module);
            }
            Some((facts.template.clone(), Arc::new(facts)))
        })
        .collect()
}

/// Resolves `request` through `source` (a resolver opened with the
/// module), with the player skeleton's animation lengths.
pub fn plan(
    source: &dyn Source,
    request: &Request,
    anims: Arc<AnimTable>,
) -> Result<Plan, PlanError> {
    plan_with(source, request, anims, Overrides::PLAY, None, &|_| {})
}

/// Which of our own data files a plan applies over the module's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overrides {
    /// The module's encounter overrides (`data/encounters`): off only for
    /// comparing with the module as the game has it, never to play, as
    /// every machine must install the same.
    pub encounters: bool,
    /// The link overrides (`data/links`): ways the game keeps sealed,
    /// opened for playtests that go back through them. Off in play; every
    /// machine of a session must agree.
    pub playtest_links: bool,
}

impl Overrides {
    /// What play installs.
    pub const PLAY: Overrides = Overrides {
        encounters: true,
        playtest_links: false,
    };
}

/// `plan`, with `overrides`, its area taken from `cache` when built before
/// (and kept there when not). `progress` is told how far the plan has got
/// (0 to 1, never less than before) as it goes.
pub fn plan_with(
    source: &dyn Source,
    request: &Request,
    anims: Arc<AnimTable>,
    overrides: Overrides,
    cache: Option<&AreaCache>,
    progress: &dyn Fn(f32),
) -> Result<Plan, PlanError> {
    plan_with_additions(source, request, anims, overrides, cache, None, progress)
}

/// Like [`plan_with_additions`], running under an optional cooperative
/// cancellation and runnable-thread [`rules::task_budget::TaskBudget`].
#[allow(clippy::too_many_arguments)]
pub fn plan_with_additions_cancellable(
    source: &dyn Source,
    request: &Request,
    anims: Arc<AnimTable>,
    overrides: Overrides,
    cache: Option<&AreaCache>,
    additions: Option<&AreaAdditions>,
    budget: Option<&rules::task_budget::TaskBudget>,
    progress: &dyn Fn(f32),
) -> Result<Plan, PlanError> {
    let _guard = budget.map(rules::task_budget::TaskBudget::enter);
    plan_with_additions(
        source, request, anims, overrides, cache, additions, progress,
    )
}

/// Like [`plan_with`], applying optional Studio [`AreaAdditions`] (boxes,
/// solid props and panels, and solid Jedi Academy prop triangles) from the
/// install's `LevelData` when building collision and navigation faces.
pub fn plan_with_additions(
    source: &dyn Source,
    request: &Request,
    anims: Arc<AnimTable>,
    overrides: Overrides,
    cache: Option<&AreaCache>,
    additions: Option<&AreaAdditions>,
    progress: &dyn Fn(f32),
) -> Result<Plan, PlanError> {
    if rules::task_budget::is_cancelled() {
        return Err(PlanError::Cancelled);
    }
    let started = Instant::now();
    let module = request.module.as_str();
    let ir = ModuleIr::build_for_sim(module, source)
        .map_err(|refusal| PlanError::Module(module.to_string(), refusal))?;
    if rules::task_budget::is_cancelled() {
        return Err(PlanError::Cancelled);
    }
    let area = entry_area(&ir, module)?;
    let links = if overrides.playtest_links {
        links::built_in(&request.game, module).map_err(PlanError::Data)?
    } else {
        Vec::new()
    };
    let talk = source.talk();
    let (mut data, overridden) =
        objects::module_data(&request.game, &ir, area, &links, talk.as_deref())
            .map_err(PlanError::Data)?;
    let bounds_ctx = cache.map(|c| sim_bounds::SimBoundsCtx {
        cache: &c.sim_bounds,
        bakes: c.bakes.as_ref(),
        game: request.game.as_str(),
        module,
    });
    doors::fill(source, &mut data, &ir.areas[area], bounds_ctx);
    let mut tables = sheets::Tables::with_bounds(source, bounds_ctx);
    // The creature templates the module's creatures and the party and
    // scripts are made from. With the import step's products only the
    // module's own templates are read, and those that name an item the
    // module gives its own copy of; else every one the install lists.
    let started_templates = Instant::now();
    let imported = cache.and_then(AreaCache::imported);
    let own = |kind| source.own_names(kind);
    let creatures = match imported {
        Some(imported) => {
            let mut creatures = imported.templates.creatures.clone();
            let items: BTreeSet<String> = own(fmt_odyssey::ResType::UTI).into_iter().collect();
            let dressed = imported
                .templates
                .named_items
                .iter()
                .filter(|(_, named)| named.iter().any(|item| items.contains(item)))
                .map(|(name, _)| name.clone());
            let names: BTreeSet<String> = own(fmt_odyssey::ResType::UTC)
                .into_iter()
                .chain(dressed)
                .collect();
            for name in names {
                if let Some(facts) = sheets::creature_template(&mut tables, &name) {
                    creatures.insert(name, Arc::new(facts));
                }
            }
            creatures
        }
        None => sheets::creature_catalog(&mut tables, std::iter::empty()),
    };
    let templates_ms = started_templates.elapsed().as_secs_f64() * 1000.0;
    let sheets = sheets::fill(&mut tables, &mut data, &creatures);
    data.force.rooms = force_rooms(source, &ir.areas[area]);
    objects::encounters(&mut data, &ir.areas[area]);
    data.bags = sheets::bags(&mut tables, talk.as_deref());
    let changes = if overrides.encounters {
        encounters::built_in(&request.game, module).map_err(PlanError::Data)?
    } else {
        Vec::new()
    };
    let encounter = encounters::apply(&mut data, &changes, request.players);
    let read_ms = started.elapsed().as_secs_f64() * 1000.0 - templates_ms;

    progress(PLAN_READ);
    let exits = data
        .objects()
        .filter_map(|object| {
            let link = object.exit()?;
            Some((
                object.kind.name(),
                object.tag.clone(),
                link.module.clone(),
                link.tag.clone(),
            ))
        })
        .collect();
    let scripts = data.objects().map(|object| object.scripts.len()).sum();
    let bakes = cache.and_then(|cache| cache.bakes.as_ref());
    let voices = imported.and_then(|imported| imported.voices.as_ref());
    let area_ir = &ir.areas[area];
    // Collision/nav build and script/dialogue gathering touch disjoint state,
    // so run them side by side when either is cold.
    let opt = load_pace_opt_enabled();
    if rules::task_budget::is_cancelled() {
        return Err(PlanError::Cancelled);
    }
    let run_scripts = || {
        let started = Instant::now();
        let mut tables = sheets::Tables::with_bounds(source, bounds_ctx);
        // The placeable templates scripts may make: the module's own
        // (a party's backpack, Kashyyyk's lift basket); the install's
        // shared ones its scripts name join once the library says which.
        let placeables: BTreeMap<String, Arc<sim::module::ObjectData>> = source
            .own_names(fmt_odyssey::ResType::UTP)
            .into_iter()
            .filter_map(|name| {
                let facts = sheets::placeable_template(&mut tables, &name)?;
                Some((name, Arc::new(facts)))
            })
            .collect();
        if rules::task_budget::is_cancelled() {
            return (
                placeables,
                None,
                None,
                started.elapsed().as_secs_f64() * 1000.0,
            );
        }
        // Their hooks and conversations join the library as the
        // creatures' do; and the scripts the game's own screens run
        // (the galaxy map's travel), and the area's minigame's hooks.
        let minigame = area_ir.minigame.as_ref().map(|game| {
            let per_player_hp = encounters::per_player_hp(&changes);
            match bounds_ctx {
                Some(ctx) => ctx.minigame(module, per_player_hp.to_bits(), || {
                    minigame::rules(source, game, per_player_hp)
                }),
                None => minigame::rules(source, game, per_player_hp),
            }
        });
        let made = || creatures.iter().chain(placeables.iter());
        let hooked: Vec<String> = made()
            .flat_map(|(_, facts)| &facts.scripts)
            .map(|(_, script)| script.clone())
            .chain(SCREEN_SCRIPTS.iter().map(|script| script.to_string()))
            .chain(
                minigame
                    .iter()
                    .flat_map(|rules| rules.scripts().map(str::to_string)),
            )
            .collect();
        let spoken: BTreeMap<String, String> = made()
            .filter(|(_, facts)| !facts.conversation.is_empty())
            .map(|(name, facts)| (name.clone(), facts.conversation.clone()))
            .collect();
        // The conversations of the creature templates the module
        // carries in its own archives: a script may make any of them
        // under a name it puts together as it runs, which no string of
        // it holds whole (the Manaan pazaak tournament of K1 Restoration
        // makes "k1r_pazprelim_2" + "a").
        let carried: Vec<String> = source
            .own_names(fmt_odyssey::ResType::UTC)
            .into_iter()
            .filter_map(|name| spoken.get(&name).cloned())
            .collect();
        let gather = |hooked: Vec<String>| {
            library::script_library(
                source,
                &data,
                hooked,
                (&spoken, &carried),
                voices,
                bakes.map(|bakes| (bakes, request)),
                bounds_ctx,
            )
        };
        let mut library = gather(hooked.clone());
        // The install's shared placeable templates the gathered scripts
        // name (`CreateObject` takes a template its script holds) may
        // have hooks of their own: a Force power's aura that drains on
        // its heartbeat. When the library lacks one of those scripts,
        // it is gathered again with them.
        if let Some(first) = &library {
            let missing: BTreeSet<String> = first
                .strings
                .iter()
                .filter(|name| !placeables.contains_key(*name) && source.exists(name, ResType::UTP))
                .filter_map(|name| sheets::placeable_template(&mut tables, name))
                .flat_map(|facts| facts.scripts.into_iter().map(|(_, script)| script))
                .filter(|script| !script.is_empty() && first.library.program(script).is_none())
                .collect();
            if !missing.is_empty() && !rules::task_budget::is_cancelled() {
                library = gather(hooked.into_iter().chain(missing).collect());
            }
        }
        let script_ms = started.elapsed().as_secs_f64() * 1000.0;
        (placeables, minigame, library, script_ms)
    };
    let run_area = || -> Result<(Area, bool, f64), PlanError> {
        let started = Instant::now();
        let (built, cached) = match cache {
            Some(cache) => cache.get_or_build(source, request, area_ir, additions, progress)?,
            None => (
                build_area(source, request, area_ir, additions, progress)?,
                false,
            ),
        };
        let collision_ms = started.elapsed().as_secs_f64() * 1000.0;
        Ok((built, cached, collision_ms))
    };

    let (bg_workers, _bg_permits) = if rules::task_budget::is_background() {
        rules::task_budget::acquire_workers(3)
    } else {
        (3, None)
    };
    let ((built, cached, collision_ms), (placeables, minigame, library, script_ms), static_extras) =
        if bg_workers <= 1 {
            let area_out = run_area()?;
            if rules::task_budget::is_tainted_or_cancelled() {
                return Err(PlanError::Cancelled);
            }
            let scripts_out = run_scripts();
            if rules::task_budget::is_tainted_or_cancelled() {
                return Err(PlanError::Cancelled);
            }
            let extras_out = if opt {
                Some(load_static_extras(source, bakes, &request.game)?)
            } else {
                None
            };
            (area_out, scripts_out, extras_out)
        } else if bg_workers == 2 {
            // M2: Strictly 2 total runnable threads (caller + 1 helper).
            let inherited = rules::task_budget::current();
            std::thread::scope(|scope| {
                let i2 = inherited.clone();
                let gathered_scripts = scope.spawn(move || {
                    let _g = i2.as_ref().map(rules::task_budget::TaskBudget::enter);
                    run_scripts()
                });
                let area_result = run_area();
                let scripts_out = gathered_scripts
                    .join()
                    .expect("the script library thread does not panic");
                let area_out = area_result?;
                let static_extras = if opt {
                    Some(load_static_extras(source, bakes, &request.game)?)
                } else {
                    None
                };
                Ok::<_, PlanError>((area_out, scripts_out, static_extras))
            })?
        } else {
            let inherited = rules::task_budget::current();
            std::thread::scope(|scope| {
                let i1 = inherited.clone();
                let static_extras_handle = opt.then(|| {
                    scope.spawn(move || {
                        let _g = i1.as_ref().map(rules::task_budget::TaskBudget::enter);
                        load_static_extras(source, bakes, &request.game)
                    })
                });
                let i2 = inherited.clone();
                let gathered_scripts = scope.spawn(move || {
                    let _g = i2.as_ref().map(rules::task_budget::TaskBudget::enter);
                    run_scripts()
                });
                let area_result = run_area();
                let scripts_out = gathered_scripts
                    .join()
                    .expect("the script library thread does not panic");
                let static_extras = match static_extras_handle {
                    Some(handle) => Some(
                        handle
                            .join()
                            .expect("the static extras thread does not panic")?,
                    ),
                    None => None,
                };
                let area_out = area_result?;
                Ok::<_, PlanError>((area_out, scripts_out, static_extras))
            })?
        };
    if rules::task_budget::is_tainted_or_cancelled() {
        return Err(PlanError::Cancelled);
    }
    progress(PLAN_BUILT);
    let brushes = built.collision.brush_count();

    // The creatures the party and scripts may make: their hooks' scripts
    // join the library (a companion's party AI).
    let started = Instant::now();
    let gathered_stored = library.as_ref().is_some_and(|library| library.stored);
    // The creature templates that the gathered scripts and conversations
    // name, for `Facts::made`.
    let mut named_creatures: Vec<String> = Vec::new();
    let library = library.map(
        |library::Library {
             library,
             strings: named,
             ..
         }| {
            named_creatures = named
                .iter()
                .filter(|name| source.exists(name, ResType::UTC))
                .cloned()
                .collect();
            let items = match imported {
                Some(imported) => {
                    let mine =
                        items::own_catalog(&mut tables, own(fmt_odyssey::ResType::UTI), module);
                    imported.templates.items.clone().with(mine)
                }
                None => items::catalog(
                    &mut tables,
                    (module, &data),
                    named.iter().map(String::as_str),
                ),
            };
            // The install's shared placeable templates its scripts name join
            // the module's own (`CreateObject` takes a template its script
            // holds); their hooks joined the library above.
            let shared: Vec<String> = named
                .iter()
                .filter(|name| !placeables.contains_key(*name) && source.exists(name, ResType::UTP))
                .cloned()
                .collect::<std::collections::BTreeSet<String>>()
                .into_iter()
                .collect();
            let mut placeables = placeables;
            for name in shared {
                if let Some(facts) = sheets::placeable_template(&mut tables, &name) {
                    placeables.insert(name, Arc::new(facts));
                }
            }
            // The waypoint and store templates scripts may make: the
            // module's own and the install's shared ones its scripts name
            // (TSLRCM's `tr_re_zb2` lies in the override folder; a mod's
            // merchant makes its store from a UTM in its module).
            let mut templates = |kind: ResType,
                                 read: fn(
                &mut sheets::Tables,
                &str,
            ) -> Option<sim::module::ObjectData>| {
                own(kind)
                    .into_iter()
                    .chain(
                        named
                            .iter()
                            .filter(|name| source.exists(name, kind))
                            .cloned(),
                    )
                    .collect::<std::collections::BTreeSet<String>>()
                    .into_iter()
                    .filter_map(|name| {
                        let facts = read(&mut tables, &name)?;
                        Some((name, Arc::new(facts)))
                    })
                    .collect::<BTreeMap<String, Arc<sim::module::ObjectData>>>()
            };
            let waypoints = templates(ResType::UTW, sheets::waypoint_template);
            let stores = templates(ResType::UTM, sheets::store_template);
            let decks = pazaak::decks(&mut tables, &items);
            let library = library
                .with_pazaak(decks)
                .with_items(items)
                .with_creatures(creatures)
                .with_placeables(placeables)
                .with_waypoints(waypoints)
                .with_stores(stores);
            let library = match static_extras {
                Some(extras) => library
                    .with_quests(extras.quests.clone())
                    .with_experience(extras.experience.clone())
                    .with_classes(extras.classes.clone())
                    .with_workshop(extras.workshop.clone()),
                None => library
                    .with_quests(journal::quests(source))
                    .with_experience(journal::experience(source))
                    .with_classes(classes::classes(source))
                    .with_workshop(workshop::workshop(source)),
            };
            match talk {
                Some(talk) => library.with_talk(talk),
                None => library,
            }
        },
    );
    let items_ms = templates_ms + started.elapsed().as_secs_f64() * 1000.0;
    let facts = Facts {
        counts: sim::counts(&data),
        exits,
        overridden,
        sheets,
        encounter,
        scripts,
        library: library.as_ref().map(|library| library.names().count()),
        script_ms,
        items: library.as_ref().map_or(0, |library| library.items().len()),
        creatures: library
            .as_ref()
            .map_or(0, |library| library.creature_count()),
        items_ms,
        brushes,
        read_ms,
        collision_ms,
        cached,
        gathered_stored,
        load_screen: load_screen(source, ir.areas[area].load_screen),
        made: made_templates(&data, named_creatures, own(ResType::UTC)),
    };
    let mut level = Level::new(&request.module, built.collision, anims)
        .with_module(data)
        .with_nav(built.nav);
    if let Some(library) = library {
        level = level.with_scripts(library);
    }
    if let Some(rules) = minigame {
        level = level.with_minigame(rules);
    }
    // Every seat's player must be able to stand where the module is
    // entered: tried on a world of as many, before anything running is
    // touched.
    let config = WorldConfig {
        seed: 0,
        seats: request.seats,
        wanderers: 0,
        spawn: [0.0; 3],
        yaw: 0.0,
        sheet: sim::combat::Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
    };
    SimWorld::new(config, Level::arena())
        .and_then(|mut trial| trial.install(level.clone(), request.arrival.as_deref()))
        .map_err(PlanError::Arrival)?;
    Ok(Plan {
        request: request.clone(),
        ir,
        area,
        level,
        facts,
    })
}

/// The creature templates play may make in `data`'s module (`Facts::made`),
/// in the order the render host reads them. The templates that the module's
/// encounters make come first. The templates that its scripts and
/// conversations name (`named`) come next, and the module's own templates
/// (`own`) come last. Each template is listed once, in lower case. A
/// template of a creature that the area places from the start is left out,
/// because the scene draws that creature already.
fn made_templates(
    data: &sim::module::ModuleData,
    named: Vec<String>,
    own: Vec<String>,
) -> Vec<String> {
    let mut seen: BTreeSet<String> = data
        .objects()
        .filter(|object| object.kind == sim::module::ObjectKind::Creature)
        .map(|object| object.template.to_ascii_lowercase())
        .collect();
    let encountered: Vec<String> = data
        .objects()
        .filter_map(|object| object.encounter.clone())
        .flat_map(|encounter| encounter.creatures)
        .map(|creature| creature.template)
        .collect();
    encountered
        .into_iter()
        .chain(named)
        .chain(own)
        .map(|name| name.to_ascii_lowercase())
        .filter(|name| !name.is_empty() && seen.insert(name.clone()))
        .collect()
}

/// The creature templates a plan lists for the render host to foresee
/// (`made_templates`). The proving ground gets a placed creature
/// `probe_foe` and an encounter that makes `enc_a` and `enc_b`. The
/// scripts name `P_Mira`, `probe_foe` and `enc_b`, and the module carries
/// `own_c`, `Enc_A` and `p_mira`. The list must be `enc_a`, `enc_b`,
/// `p_mira`, `own_c`: the encounter's templates first, each template once,
/// in lower case, and without the placed creature. For `kjk sim probes`.
pub fn made_probes() -> Vec<(&'static str, Result<String, String>)> {
    use sim::module::{ObjectData, ObjectKind, Placement};
    use sim::spawner::{Creature, Encounter};
    let ground = sim::determinism::proving_ground();
    let Some(module) = ground.module() else {
        return vec![("made templates", Err("the ground has no module".into()))];
    };
    let mut data = (**module).clone();
    let at = data.entry.position;
    let foe = ObjectData::creature(
        "probe_foe",
        "probe_foe",
        at,
        sim::combat::Sheet::dev_soldier(),
    );
    let creature = |template: &str| Creature {
        template: template.to_string(),
        cr: 1.0,
        single: false,
        guaranteed: 0,
    };
    let mut encounter = foe.clone();
    encounter.kind = ObjectKind::Encounter;
    encounter.template = "probe_encounter".into();
    encounter.encounter = Some(Box::new(Encounter {
        active: true,
        reset: false,
        reset_time_s: 60,
        respawns: 0,
        spawn_option: 1,
        max_creatures: 2,
        rec_creatures: 2,
        player_only: true,
        difficulty: 0,
        creatures: vec![creature("enc_a"), creature("enc_b")],
        points: Vec::new(),
    }));
    data.placements.push(Placement::Own(foe));
    data.placements.push(Placement::Own(encounter));
    let names = |names: [&str; 3]| names.map(str::to_string).to_vec();
    let made = made_templates(
        &data,
        names(["P_Mira", "probe_foe", "enc_b"]),
        names(["own_c", "Enc_A", "p_mira"]),
    );
    let what = format!("{made:?}");
    let ok = made == ["enc_a", "enc_b", "p_mira", "own_c"];
    vec![("made templates", if ok { Ok(what) } else { Err(what) })]
}

/// How far a plan has got (0 to 1) when it has read the module's objects
/// and tables, built the area's collision, and built the navigation mesh.
/// An area that needs no building skips the last two. The shares follow
/// what each step costs on a first visit, so the loading screen's bar
/// does not wait long between two of them.
const PLAN_READ: f32 = 0.05;
const PLAN_COLLISION: f32 = 0.45;
const PLAN_NAV: f32 = 0.65;
const PLAN_MARK: f32 = 0.88;
/// How far it has got once the area is built and kept.
const PLAN_BUILT: f32 = 0.92;

/// An area's collision (with the module's built-in clip and any Studio
/// [`AreaAdditions`]) and its navigation mesh.
fn build_area(
    source: &dyn Source,
    request: &Request,
    area: &AreaIr,
    additions: Option<&AreaAdditions>,
    progress: &dyn Fn(f32),
) -> Result<Area, PlanError> {
    let clip = collision_odyssey::built_in_clip(&request.game, &request.module)
        .map_err(PlanError::Data)?;
    let clip = area_additions::apply_clip(clip, additions);
    let surfaces = collision_odyssey::Surfaces::read(source).ok_or(PlanError::NoSurfaces)?;
    let loader = collision_odyssey::Loader { source };
    let built = collision_odyssey::build_area(
        &loader,
        area,
        &surfaces,
        clip.as_ref(),
        &request.collision.options(),
        &|built| progress(PLAN_READ + (PLAN_COLLISION - PLAN_READ) * built),
    );
    if rules::task_budget::is_tainted_or_cancelled() {
        return Err(PlanError::Cancelled);
    }
    progress(PLAN_COLLISION);
    let walkable = area_additions::edit_nav_faces(built.nav_faces(), additions);
    let mut nav = collision::nav::NavMesh::build_unmeasured(
        &walkable,
        sim::walk::CLEARANCE * collision::UNIT,
        rules::walking::walkmesh::RADIUS_M,
        collision::nav::SEAM_RISE,
    );
    if rules::task_budget::is_tainted_or_cancelled() {
        return Err(PlanError::Cancelled);
    }
    progress(PLAN_NAV);
    nav.mark_measured(&built.level, collision::nav::SEAM_RISE, &|idx| {
        area.instances
            .get(idx as usize)
            .is_some_and(|inst| inst.kind == asset_odyssey::module::Kind::Placeable)
    });
    if rules::task_budget::is_tainted_or_cancelled() {
        return Err(PlanError::Cancelled);
    }
    progress(PLAN_MARK);
    nav.add_obstacles(&built.unwalkable_faces(&surfaces));
    if rules::task_budget::is_tainted_or_cancelled() {
        return Err(PlanError::Cancelled);
    }
    area_additions::apply_nav_links(&mut nav, &built.level, additions);
    if rules::task_budget::is_tainted_or_cancelled() {
        return Err(PlanError::Cancelled);
    }
    progress(PLAN_BUILT);
    Ok(Area {
        collision: Arc::new(built.level),
        nav: Arc::new(nav),
    })
}

/// TSL's rooms with their Force ratings (`sim::module::ForceRoom`), where
/// any room of `area` has one: each room in the area's order up to the
/// last rated, its walkable floor seen from above. None elsewhere (every
/// K1 area, most of TSL's).
fn force_rooms(source: &dyn Source, area: &AreaIr) -> Vec<sim::module::ForceRoom> {
    let Some(last) = area.rooms.iter().rposition(|room| room.force_rating != 0) else {
        return Vec::new();
    };
    let Some(surfaces) = collision_odyssey::Surfaces::read(source) else {
        return Vec::new();
    };
    let loader = collision_odyssey::Loader { source };
    let floors = collision_odyssey::room_floors(&loader, area, &surfaces);
    area.rooms[..=last]
        .iter()
        .zip(floors)
        .map(|(room, faces)| {
            let faces = faces
                .iter()
                .map(|face| face.map(|corner| [corner[0], corner[1]]))
                .collect();
            sim::module::ForceRoom::new(room.force_rating, faces)
        })
        .collect()
}

/// Resolves the area's table-declared loading screen name from `loadscreens.2da`
/// (`BmpResRef`) without probing presentation `TPC` art (`Seam 10`). The render
/// host (`Installer::loading_screen`) still checks `load_<module>.tpc` first.
fn load_screen(source: &dyn Source, row: Option<u32>) -> Option<String> {
    let table = source.read("loadscreens", fmt_odyssey::ResType::TWO_DA)?;
    let table = fmt_odyssey::twoda::TwoDa::parse(&table).ok()?;
    let column = table.column("bmpresref")?;
    table.named(row.unwrap_or(0) as usize, column)
}

impl Plan {
    /// The install's commit: `world` moves into the module in one call (it
    /// is unchanged on an error), and the announcement says what happened.
    pub fn commit(&self, world: &mut SimWorld) -> Result<Announcement, InstallError> {
        let after = world.install(self.level.clone(), self.request.arrival.as_deref())?;
        Ok(
            Announcement::new(&self.level, self.request.arrival.as_deref(), &after)
                .expect("a plan's level has its module"),
        )
    }

    /// Adopts the host's authoritative voice lengths into this plan's level
    /// when the scripts match and the local voice lengths differ.
    pub fn adopt_voices(&mut self, announcement: &Announcement) {
        self.level = announcement.adopt_voices(self.level.clone());
    }

    /// Whether this plan (made here from `announcement`) is the host's.
    pub fn check(&self, announcement: &Announcement) -> Result<(), Mismatch> {
        announcement.check(&self.level)
    }
}

/// Self-check of byte-budgeted `AreaCache`, auto-pinning, inactive `Remembered`
/// memo sweeping, and `AreaAdditions` key separation (invoked by M1 probes).
#[doc(hidden)]
pub fn verify_area_cache_invariants() -> Result<(), String> {
    use collision::CollisionWorld;

    fn dummy_area(extra_boxes: usize) -> Area {
        let mut builder = collision::LevelBuilder::new();
        for i in 0..=extra_boxes {
            let x = (i as f32) * 3.0;
            builder.aabb(
                [x, 0.0, 0.0],
                [x + 1.0, 1.0, 1.0],
                collision::Tag::level(collision::Contents::SOLID, 0),
            );
        }
        let level = builder.build();
        let tris = vec![[[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0]]];
        let nav = collision::nav::NavMesh::build(&tris, 0.35);
        Area {
            collision: Arc::new(level),
            nav: Arc::new(nav),
        }
    }

    // 1. Byte budget evicts oldest unpinned and preserves pinned.
    {
        let a1 = dummy_area(20);
        let size1 = a1.memory_bytes(false);
        if size1 == 0 {
            return Err("area memory_bytes returned 0".into());
        }
        let cache = AreaCache::with_max_bytes(size1 + size1 / 2);
        let k1 = AreaKey::of(&Request::new("k1", "m1", None, 1), None);
        let k2 = AreaKey::of(&Request::new("k1", "m2", None, 1), None);
        let k3 = AreaKey::of(&Request::new("k1", "m3", None, 1), None);
        let pinned_handle = Arc::clone(&a1.collision);
        cache.put(k1.clone(), a1);
        cache.put(k2.clone(), dummy_area(20));
        cache.put(k3.clone(), dummy_area(20));
        if cache.get(&k1).is_none()
            || cache.get(&k2).is_some()
            || cache.get(&k3).is_none()
            || cache.evictions() == 0
        {
            return Err("pinned/unpinned LRU eviction invariant failed".into());
        }
        drop(pinned_handle);
        let k4 = AreaKey::of(&Request::new("k1", "m4", None, 1), None);
        cache.put(k4.clone(), dummy_area(20));
        if cache.get(&k1).is_some() || cache.get(&k4).is_none() {
            return Err("unpinned area did not evict after drop".into());
        }
    }

    // 2. Inactive cached levels clear Remembered memos.
    {
        let a1 = dummy_area(5);
        let extents = collision::Extents {
            mins: [0.0; 3],
            maxs: [0.0; 3],
        };
        for i in 0..32 {
            let y = i as f32 * 0.1;
            let _ = a1.collision.trace(
                [-2.0, y, 0.5],
                [5.0, y, 0.5],
                &extents,
                collision::Contents::SOLID,
            );
        }
        if a1.collision.remembered_answers_count() == 0 {
            return Err("expected remembered answers before put".into());
        }
        let cache = AreaCache::with_max_bytes(64 * 1024 * 1024);
        let k1 = AreaKey::of(&Request::new("k1", "m1", None, 1), None);
        cache.put(k1, a1);
        if cache.inactive_remembered_answers() != 0 {
            return Err("inactive remembered answers not swept to 0".into());
        }
    }

    // 3. AreaKey separates different AreaAdditions while preserving stock keys.
    {
        let req = Request::new("k1", "tar_m02aa", None, 1);
        let empty = AreaAdditions::default();
        let add_a = AreaAdditions {
            area: None,
            ja_prop_triangles: vec![[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]],
        };
        let add_b = AreaAdditions {
            area: None,
            ja_prop_triangles: vec![[[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]]],
        };
        if AreaKey::of(&req, None) != AreaKey::of(&req, Some(&empty))
            || AreaKey::of(&req, None) == AreaKey::of(&req, Some(&add_a))
            || AreaKey::of(&req, Some(&add_a)) == AreaKey::of(&req, Some(&add_b))
        {
            return Err("AreaKey additions separation invariant failed".into());
        }
    }
    Ok(())
}
