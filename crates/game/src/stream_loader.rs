//! Persistent, priority-queued, cooperatively cancellable background streaming
//! loader (`StreamLoader`) for Milestone 1.
//!
//! Architecture (steel-tested against `origin/main`):
//! - **Foreground `P0Critical` lane:** Preserves exact `origin/main` thread
//!   counts (`TaskBudget::foreground`), computes `loading_screen` + `HintAsk`
//!   fresh at transition time (so save hints are never stale), and runs normal
//!   `session::plan_with_additions_cancellable` hitting the warm `AreaCache`.
//! - **Background `P1..P3` lane:** Bounded persistent worker pool sized from
//!   `HardwareBudget::bg_workers` sharing a single [`WorkerSemaphore`] at
//!   normal OS priority (zero priority inversion). Warms `AreaCache` +
//!   `StaticExtras`, and on Standard/High (with `MemAvailable >= 1.5 GiB`)
//!   optionally pre-builds `LoadedScene` under `SpeculativeLocal` cache mode
//!   (non-reordering `peek()` on global LRUs, 0 evictions) stamped with a full
//!   [`SceneInputs`] fingerprint and 30 s TTL.
//! - **Non-blocking main-thread `Drop`:** `PlanTicket::drop` only sets the
//!   cancellation atomic; heavy `LoadedScene` / `Prepared` values are dropped
//!   on a dedicated `"kjk-stream-dropper"` thread.
//! - **Panic resilience:** Every worker wraps ticket work in `catch_unwind` so
//!   a panicking ticket reports an error cleanly without shrinking the pool.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use rules::task_budget::{TaskBudget, WorkerSemaphore};
use vfs::Game;

use crate::hardware_budget::HardwareBudget;
use crate::lifecycle::{Installer, Prepared};
use crate::viewer::LoadedScene;

/// TTL after which an unconsumed warm speculative `LoadedScene` expires and is
/// dropped off the main thread so standing near a door does not hold RAM
/// indefinitely.
pub const WARM_SCENE_TTL: Duration = Duration::from_secs(30);

/// Opaque, ASCII-lowercased catalog key identifying a non-module cell or space
/// system (e.g. a mod-authored `Record` cell or a star system name).
///
/// Kept deliberately separate from `record::RecordId` so `CellKey` carries no
/// cross-layer dependencies and normalizes case consistently on construction
/// (`Seam 8`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CatalogKey(String);

impl CatalogKey {
    pub fn new(raw: &str) -> Self {
        Self(raw.to_ascii_lowercase())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for CatalogKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Deterministic key identifying a streamable cell (`Seam 8`).
///
/// Generalized beyond Odyssey modules so Milestone 4+ mod-authored cells and
/// space blocks share the same `StreamLoader` / `ActiveScenes` / `CellUploadQueue`
/// identity vocabulary without touching any M1–M3 table keys.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CellKey {
    /// Classic KOTOR / TSL Odyssey module (`game` + lowercased module resref).
    Module { game: Game, module: String },
    /// Standalone mod-authored cell record (Milestone 4+).
    Record(CatalogKey),
    /// Space-sector block within a star system (Space phases).
    Space { system: CatalogKey, block: [i32; 3] },
}

impl CellKey {
    pub fn module(game: Game, module: &str) -> Self {
        Self::Module {
            game,
            module: module.to_ascii_lowercase(),
        }
    }

    pub fn record(id: &str) -> Self {
        Self::Record(CatalogKey::new(id))
    }

    pub fn space(system: &str, block: [i32; 3]) -> Self {
        Self::Space {
            system: CatalogKey::new(system),
            block,
        }
    }

    pub fn as_module(&self) -> Option<(Game, &str)> {
        match self {
            Self::Module { game, module } => Some((*game, module.as_str())),
            Self::Record(_) | Self::Space { .. } => None,
        }
    }

    pub fn module_name(&self) -> Option<&str> {
        match self {
            Self::Module { module, .. } => Some(module.as_str()),
            Self::Record(_) | Self::Space { .. } => None,
        }
    }

    pub fn is_module(&self) -> bool {
        matches!(self, Self::Module { .. })
    }

    pub fn thread_label(&self) -> String {
        match self {
            Self::Module { module, .. } => module.clone(),
            Self::Record(id) => format!("rec-{}", id.as_str()),
            Self::Space { system, block } => {
                format!(
                    "space-{}-{}-{}-{}",
                    system.as_str(),
                    block[0],
                    block[1],
                    block[2]
                )
            }
        }
    }
}

impl std::fmt::Display for CellKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Module { game, module } => write!(f, "{game:?}:{module}"),
            Self::Record(id) => write!(f, "record:{}", id.as_str()),
            Self::Space { system, block } => write!(
                f,
                "space:{}:{},{},{}",
                system.as_str(),
                block[0],
                block[1],
                block[2]
            ),
        }
    }
}

/// Queue priority for `StreamLoader` requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StreamPriority {
    /// Active foreground transition (`Job::spawn`): runs immediately with
    /// `origin/main` thread counts.
    P0Critical = 0,
    /// High-confidence imminent transition (e.g., co-op `ReadyCheck`).
    P1High = 1,
    /// Filtered proximity door/trigger preload.
    P2Normal = 2,
    /// Speculative low-priority cache warming.
    P3Speculative = 3,
}

/// Complete fingerprint of every runtime input that affects `LoadedScene`
/// construction (Opus H8). A warm speculative `LoadedScene` is only consumed on
/// commit when its `SceneInputs` matches the live `SceneInputs` bit-for-bit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneInputs {
    pub game: Game,
    pub module: String,
    pub enhanced_lightmaps: bool,
    pub classic_lighting: bool,
    pub rt_fitted_wanted: bool,
    pub chosen_lighting: Option<crate::light_mode::Mode>,
    pub bake_override: Option<PathBuf>,
    pub level_data_ptr: usize,
    pub forget_gen: u64,
    pub loose_override_stamp: u64,
    pub profile_stamp: u64,
    pub odyssey_only: bool,
}

impl SceneInputs {
    /// Captures the live `SceneInputs` for `installer` and `module`.
    pub fn capture(installer: &Installer, module: &str) -> Self {
        Self {
            game: installer.game,
            module: module.to_ascii_lowercase(),
            enhanced_lightmaps: crate::lighting_bakes::next_area(),
            classic_lighting: crate::light_mode::classic(),
            rt_fitted_wanted: crate::light_mode::rt_fitted_wanted(false),
            chosen_lighting: crate::light_mode::chosen(),
            bake_override: installer.bake_folder().map(PathBuf::from),
            level_data_ptr: installer.level_data_identity(),
            forget_gen: crate::viewer::forget_generation(),
            loose_override_stamp: installer.loose_override_stamp(),
            profile_stamp: installer.profile_stamp(),
            odyssey_only: installer.odyssey_only(),
        }
    }
}

/// Deterministic fault-injection phase for Spikes 3 & 8 (`KJK_STREAM_FAULT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultPhase {
    Open,
    Area,
    Plan,
    Scene,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultKind {
    Cancel,
    Panic,
    DelayMs(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaultSpec {
    pub kind: FaultKind,
    pub phase: FaultPhase,
}

static TEST_FAULT: Mutex<Option<FaultSpec>> = Mutex::new(None);
static ENV_FAULT: OnceLock<Option<FaultSpec>> = OnceLock::new();

fn parse_fault(raw: &str) -> Option<FaultSpec> {
    let (lhs, rhs) = raw.trim().split_once('@')?;
    let phase = match rhs.trim().to_ascii_lowercase().as_str() {
        "open" => FaultPhase::Open,
        "area" => FaultPhase::Area,
        "plan" => FaultPhase::Plan,
        "scene" => FaultPhase::Scene,
        _ => return None,
    };
    let lhs = lhs.trim().to_ascii_lowercase();
    let kind = if lhs == "cancel" {
        FaultKind::Cancel
    } else if lhs == "panic" {
        FaultKind::Panic
    } else {
        let ms = lhs.strip_prefix("delay:")?;
        FaultKind::DelayMs(ms.parse().ok()?)
    };
    Some(FaultSpec { kind, phase })
}

/// Sets or clears a one-shot/persistent test fault for Spike 3 & Spike 8.
pub fn set_test_fault(fault: Option<FaultSpec>) {
    *TEST_FAULT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = fault;
}

fn active_fault(phase: FaultPhase) -> Option<FaultKind> {
    if let Ok(guard) = TEST_FAULT.lock()
        && let Some(spec) = *guard
        && spec.phase == phase
    {
        return Some(spec.kind);
    }
    let env = *ENV_FAULT.get_or_init(|| {
        std::env::var("KJK_STREAM_FAULT")
            .ok()
            .and_then(|v| parse_fault(&v))
    });
    env.filter(|s| s.phase == phase).map(|s| s.kind)
}

/// Evaluates any configured fault injection for `phase`, returning `true` if
/// the fault requested cooperative cancellation.
pub(crate) fn check_fault(phase: FaultPhase, cancel: &AtomicBool) -> bool {
    match active_fault(phase) {
        Some(FaultKind::Cancel) => {
            cancel.store(true, Ordering::Release);
            true
        }
        Some(FaultKind::Panic) => {
            panic!("injected KJK_STREAM_FAULT panic at {phase:?}");
        }
        Some(FaultKind::DelayMs(ms)) => {
            let mut left = ms;
            while left > 0 {
                if cancel.load(Ordering::Acquire) {
                    return true;
                }
                let step = left.min(2);
                std::thread::sleep(Duration::from_millis(step));
                left -= step;
            }
            cancel.load(Ordering::Acquire)
        }
        None => cancel.load(Ordering::Acquire),
    }
}

/// Extracts a human-readable message from a `catch_unwind` panic payload.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_string()
    }
}

/// Drops heavy values (`LoadedScene`, `Prepared`, etc.) asynchronously on a
/// background thread so the Bevy main thread never stalls on `Drop`.
pub fn drop_off_thread<T: Send + 'static>(value: T) {
    static DROP_TX: OnceLock<mpsc::Sender<Box<dyn Send>>> = OnceLock::new();
    let tx = DROP_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Box<dyn Send>>();
        let _ = std::thread::Builder::new()
            .name("kjk-stream-dropper".into())
            .spawn(move || {
                while let Ok(item) = rx.recv() {
                    drop(item);
                }
            });
        tx
    });
    if tx.send(Box::new(value)).is_err() {
        // Channel closed only during process exit; drop normally.
    }
}

/// Warm pre-built render scene awaiting consumption by a matching `P0` commit.
pub struct WarmScene {
    /// Monotonic publication identifier (`H8`) used by `CellUploadQueue` to
    /// tag early-uploaded GPU texture handles and release them immediately on
    /// replacement, expiration, cancellation, or consumption.
    pub id: u64,
    pub key: CellKey,
    pub inputs: SceneInputs,
    pub scene: LoadedScene,
    pub scene_ms: f64,
    pub created: Instant,
    pub(crate) scratch: Arc<Mutex<crate::viewer::SpeculativeScratch>>,
}

/// Global monotonic counter for [`WarmScene::id`].
static NEXT_WARM_SCENE_ID: AtomicU64 = AtomicU64::new(1);

fn next_warm_scene_id() -> u64 {
    NEXT_WARM_SCENE_ID.fetch_add(1, Ordering::Relaxed)
}

/// Result delivered on a background warm-up ticket (`plan_ahead`).
#[derive(Debug, Clone)]
pub enum WarmOutcome {
    /// Area collision/nav cache warmed (and optional `PreparedRender` staged).
    Ready {
        key: CellKey,
        area_was_cached: bool,
        scene_warmed: bool,
        elapsed_ms: f64,
        max_cancel_stretch_us: u64,
    },
    /// Cooperatively cancelled before completion.
    Cancelled {
        key: CellKey,
        elapsed_ms: f64,
        max_cancel_stretch_us: u64,
    },
    /// Failed or panicked (never written into `Authority::declined`).
    Failed { key: CellKey, error: String },
}

/// Target for `StreamLoader::plan_ahead`.
#[derive(Clone)]
pub struct PlanTarget {
    pub installer: Arc<Installer>,
    pub key: CellKey,
    pub want_scene: bool,
}

/// Handle to a background cache-warming job. Dropping it immediately signals
/// cooperative cancellation without blocking the calling thread.
pub struct PlanTicket {
    pub key: CellKey,
    pub priority: StreamPriority,
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    rx: Mutex<mpsc::Receiver<WarmOutcome>>,
    started: Instant,
}

impl PlanTicket {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Non-blocking poll for ticket completion.
    pub fn try_recv(&self) -> Option<WarmOutcome> {
        self.rx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .try_recv()
            .ok()
    }

    /// Blocking wait for tests/probes.
    pub fn wait(&self, timeout: Duration) -> Option<WarmOutcome> {
        self.rx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .recv_timeout(timeout)
            .ok()
    }
}

impl Drop for PlanTicket {
    fn drop(&mut self) {
        // Non-blocking: only flip the cancellation flag. Any large WarmScene
        // already produced lives in `StreamLoader::warm_scene` (dropped off
        // thread when expired/replaced/cancelled).
        self.cancel.store(true, Ordering::Release);
    }
}

/// Work that a background worker does for one caller
/// (`StreamLoader::run_ahead`). The flag is up when nobody needs it any more.
pub type AheadWork = Box<dyn FnOnce(&AtomicBool) + Send>;

struct BgJob {
    id: u64,
    target: PlanTarget,
    /// What the worker does instead of warming the caches.
    work: Option<AheadWork>,
    priority: StreamPriority,
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    tx: mpsc::Sender<WarmOutcome>,
    enqueued: Instant,
}

struct BgQueue {
    jobs: VecDeque<BgJob>,
    active: Vec<(u64, CellKey, bool, Arc<AtomicBool>)>,
    shutdown: bool,
}

/// Telemetry counters for Spikes 2, 3, 6, 8.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoaderStats {
    pub bg_submitted: u64,
    pub bg_completed: u64,
    pub bg_cancelled: u64,
    pub bg_panicked: u64,
    pub warm_scene_hits: u64,
    pub warm_scene_stale: u64,
    pub fg_submitted: u64,
}

/// Persistent streaming loader shared across the process (and constructible
/// independently in tests/probes with custom `bg_workers`).
pub struct StreamLoader {
    bg_workers: usize,
    queue: Arc<(Mutex<BgQueue>, Condvar)>,
    warm_scene: Arc<Mutex<VecDeque<WarmScene>>>,
    /// Monotonic counter bumped on every `spawn_foreground` so an in-flight
    /// background scene build can never race-publish a stale `WarmScene` after
    /// a P0 transition has already begun (H2).
    fg_epoch: Arc<AtomicU64>,
    next_id: AtomicU64,
    bg_submitted: AtomicU64,
    bg_completed: Arc<AtomicU64>,
    bg_cancelled: Arc<AtomicU64>,
    bg_panicked: Arc<AtomicU64>,
    warm_scene_hits: AtomicU64,
    warm_scene_stale: AtomicU64,
    fg_submitted: AtomicU64,
    handles: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

static GLOBAL_STREAM_LOADER: OnceLock<Arc<StreamLoader>> = OnceLock::new();

impl StreamLoader {
    /// Returns the process-wide `StreamLoader` sized from `HardwareBudget`.
    pub fn global() -> &'static Arc<StreamLoader> {
        GLOBAL_STREAM_LOADER.get_or_init(|| {
            let budget = HardwareBudget::current();
            Self::new(budget.bg_workers)
        })
    }

    /// Returns the process-wide `StreamLoader` if it has already been
    /// initialized, without lazily spawning worker threads.
    pub fn try_global() -> Option<&'static Arc<StreamLoader>> {
        GLOBAL_STREAM_LOADER.get()
    }

    /// Shuts down the process-wide `StreamLoader` if it was initialized,
    /// without lazily spawning it during CLI exit (N1).
    pub fn shutdown_global_if_initialized() {
        if let Some(loader) = GLOBAL_STREAM_LOADER.get() {
            loader.shutdown();
        }
    }

    /// Creates a new `StreamLoader` with `bg_workers` persistent background
    /// threads sharing one `WorkerSemaphore`.
    pub fn new(bg_workers: usize) -> Arc<Self> {
        let bg_workers = bg_workers.max(1);
        let bg_sem = WorkerSemaphore::new(bg_workers);
        let queue = Arc::new((
            Mutex::new(BgQueue {
                jobs: VecDeque::new(),
                active: Vec::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let warm_scene: Arc<Mutex<VecDeque<WarmScene>>> = Arc::new(Mutex::new(
            VecDeque::with_capacity(crate::preload::MAX_STANDBY_CELLS),
        ));
        let fg_epoch = Arc::new(AtomicU64::new(0));
        let bg_completed = Arc::new(AtomicU64::new(0));
        let bg_cancelled = Arc::new(AtomicU64::new(0));
        let bg_panicked = Arc::new(AtomicU64::new(0));

        let mut handles = Vec::with_capacity(bg_workers);
        for worker_idx in 0..bg_workers {
            let queue = Arc::clone(&queue);
            let bg_sem = Arc::clone(&bg_sem);
            let warm_scene = Arc::clone(&warm_scene);
            let fg_epoch = Arc::clone(&fg_epoch);
            let bg_completed = Arc::clone(&bg_completed);
            let bg_cancelled = Arc::clone(&bg_cancelled);
            let bg_panicked = Arc::clone(&bg_panicked);
            if let Ok(handle) = std::thread::Builder::new()
                .name(format!("kjk-stream-bg-{worker_idx}"))
                .spawn(move || {
                    bg_worker_loop(
                        queue,
                        bg_sem,
                        warm_scene,
                        fg_epoch,
                        bg_completed,
                        bg_cancelled,
                        bg_panicked,
                    );
                })
            {
                handles.push(handle);
            }
        }

        Arc::new(Self {
            bg_workers,
            queue,
            warm_scene,
            fg_epoch,
            next_id: AtomicU64::new(1),
            bg_submitted: AtomicU64::new(0),
            bg_completed,
            bg_cancelled,
            bg_panicked,
            warm_scene_hits: AtomicU64::new(0),
            warm_scene_stale: AtomicU64::new(0),
            fg_submitted: AtomicU64::new(0),
            handles: Mutex::new(handles),
        })
    }

    pub fn bg_workers(&self) -> usize {
        self.bg_workers
    }

    pub fn stats(&self) -> LoaderStats {
        LoaderStats {
            bg_submitted: self.bg_submitted.load(Ordering::Relaxed),
            bg_completed: self.bg_completed.load(Ordering::Relaxed),
            bg_cancelled: self.bg_cancelled.load(Ordering::Relaxed),
            bg_panicked: self.bg_panicked.load(Ordering::Relaxed),
            warm_scene_hits: self.warm_scene_hits.load(Ordering::Relaxed),
            warm_scene_stale: self.warm_scene_stale.load(Ordering::Relaxed),
            fg_submitted: self.fg_submitted.load(Ordering::Relaxed),
        }
    }

    /// Enqueues a background cache-warming ticket (`P1..P3`).
    ///
    /// Deduplicates queued jobs by `CellKey` (promoting priority if a higher
    /// priority request arrives) and respects priority ordering (`P1` before
    /// `P2` before `P3`).
    pub fn plan_ahead(&self, target: PlanTarget, priority: StreamPriority) -> PlanTicket {
        self.enqueue(target, priority, None)
    }

    /// Lets a background worker do `work` for `target`, in the order of the
    /// priorities. The ticket says `Ready` when the work ended, `Cancelled`
    /// when a foreground load, a reset or the caller cancelled it, and `Failed`
    /// when it panicked. Work for one caller never replaces another job for the
    /// same module.
    pub fn run_ahead(
        &self,
        target: PlanTarget,
        priority: StreamPriority,
        work: AheadWork,
    ) -> PlanTicket {
        self.enqueue(target, priority, Some(work))
    }

    fn enqueue(
        &self,
        target: PlanTarget,
        priority: StreamPriority,
        work: Option<AheadWork>,
    ) -> PlanTicket {
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let key = target.key.clone();
        // Seam 8: Refuse unsupported non-module keys immediately before touching
        // the worker queue, fault hooks, or memory-headroom guards (`Low #13`).
        if !key.is_module() {
            done.store(true, Ordering::Release);
            let _ = tx.send(WarmOutcome::Failed {
                key: key.clone(),
                error: format!("unsupported non-module CellKey for Odyssey loader: {key}"),
            });
            return PlanTicket {
                key,
                priority,
                cancel,
                done,
                rx: Mutex::new(rx),
                started: Instant::now(),
            };
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.bg_submitted.fetch_add(1, Ordering::Relaxed);

        let (lock, cv) = &*self.queue;
        {
            let mut q = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if q.shutdown {
                done.store(true, Ordering::Release);
                let _ = tx.send(WarmOutcome::Cancelled {
                    key: key.clone(),
                    elapsed_ms: 0.0,
                    max_cancel_stretch_us: 0,
                });
            } else {
                // Cancel any lower-priority queued duplicate for the same key.
                let warms = work.is_none();
                q.jobs.retain(|existing| {
                    if warms && existing.work.is_none() && existing.target.key == key {
                        existing.cancel.store(true, Ordering::Release);
                        existing.done.store(true, Ordering::Release);
                        let _ = existing.tx.send(WarmOutcome::Cancelled {
                            key: existing.target.key.clone(),
                            elapsed_ms: existing.enqueued.elapsed().as_secs_f64() * 1000.0,
                            max_cancel_stretch_us: 0,
                        });
                        false
                    } else {
                        true
                    }
                });
                let job = BgJob {
                    id,
                    target,
                    work,
                    priority,
                    cancel: Arc::clone(&cancel),
                    done: Arc::clone(&done),
                    tx,
                    enqueued: Instant::now(),
                };
                // Insert sorted by priority (lowest enum discriminant first).
                let pos = q
                    .jobs
                    .iter()
                    .position(|existing| priority < existing.priority)
                    .unwrap_or(q.jobs.len());
                q.jobs.insert(pos, job);
                cv.notify_one();
            }
        }

        PlanTicket {
            key,
            priority,
            cancel,
            done,
            rx: Mutex::new(rx),
            started: Instant::now(),
        }
    }

    /// Runs a foreground `P0Critical` load on its own dedicated thread (leaving
    /// `origin/main` thread counts untouched and supporting `not_before` delay
    /// without blocking other `P0` jobs).
    ///
    /// Automatically cancels unrelated background speculative jobs so `P0` gets
    /// full I/O and CPU, and consumes a matching warm `LoadedScene` when its
    /// [`SceneInputs`] matches live state bit-for-bit.
    pub fn spawn_foreground<F>(
        &self,
        key: CellKey,
        delay: Duration,
        cancel: Arc<AtomicBool>,
        work: F,
    ) where
        F: FnOnce(Option<WarmScene>, TaskBudget) + Send + 'static,
    {
        if !key.is_module() {
            bevy::log::warn!(
                target: "stream",
                key = %key,
                "refusing foreground spawn for unsupported non-module CellKey"
            );
            return;
        }
        self.fg_submitted.fetch_add(1, Ordering::Relaxed);
        // H2 + N5: Serialize fg_epoch bump and warm_scene take under the same
        // warm_scene mutex as run_bg_warm's publish check, making a
        // check-then-publish leak impossible.
        let warm_slot = Arc::clone(&self.warm_scene);
        let warm = {
            let mut slots = warm_slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.fg_epoch.fetch_add(1, Ordering::AcqRel);
            // M1 (Opus review): drain EVERY non-matching warm scene immediately
            // during a foreground module load so Standard/High never holds unused
            // decoded scenes in RAM through the peak-memory loading window.
            let mut matched = None;
            while let Some(entry) = slots.pop_front() {
                if entry.created.elapsed() <= WARM_SCENE_TTL
                    && entry.key == key
                    && matched.is_none()
                {
                    matched = Some(entry);
                } else {
                    drop_off_thread(entry);
                }
            }
            matched
        };
        // N4: Cancel all queued jobs and all active background jobs EXCEPT an
        // already-running sim-only (`!want_scene`) area build for this exact
        // key so AreaCache's 80% hand-off can reuse nearly-finished work.
        self.cancel_background_for_foreground(&key);

        let bg_panicked = Arc::clone(&self.bg_panicked);
        let key_for_log = key.clone();
        std::thread::Builder::new()
            .name(format!("kjk-p0-{}", key.thread_label()))
            .spawn(move || {
                if !delay.is_zero() {
                    let deadline = Instant::now() + delay;
                    while Instant::now() < deadline {
                        if cancel.load(Ordering::Acquire) {
                            if let Some(w) = warm {
                                drop_off_thread(w);
                            }
                            return;
                        }
                        let rem = deadline.saturating_duration_since(Instant::now());
                        std::thread::sleep(rem.min(Duration::from_millis(5)));
                    }
                }
                let budget = TaskBudget::foreground(Arc::clone(&cancel));
                let _guard = budget.enter();
                let res = catch_unwind(AssertUnwindSafe(move || {
                    work(warm, budget);
                }));
                if let Err(payload) = res {
                    bg_panicked.fetch_add(1, Ordering::Relaxed);
                    bevy::log::error!(
                        target: "stream",
                        key = %key_for_log,
                        panic = %panic_message(payload.as_ref()),
                        "foreground load thread panicked"
                    );
                }
            })
            .expect("failed to spawn P0 foreground load thread");
    }

    /// Validates a candidate `WarmScene` against live `SceneInputs`, promoting
    /// its decoded assets into global viewer caches on hit (M6) or dropping
    /// stale scenes off-thread.
    pub fn validate_warm_scene(
        &self,
        warm: Option<WarmScene>,
        live_inputs: &SceneInputs,
    ) -> Option<(LoadedScene, f64)> {
        let entry = warm?;
        if entry.inputs == *live_inputs && entry.created.elapsed() <= WARM_SCENE_TTL {
            self.warm_scene_hits.fetch_add(1, Ordering::Relaxed);
            crate::viewer::promote_speculative_scratch(&entry.scratch);
            Some((entry.scene, entry.scene_ms))
        } else {
            self.warm_scene_stale.fetch_add(1, Ordering::Relaxed);
            drop_off_thread(entry);
            None
        }
    }

    /// Drops any staged warm scene off-thread immediately (M3: called on low
    /// memory, combat suppression, or controller reset).
    pub fn clear_warm_scene(&self) {
        let drained: Vec<WarmScene> = self
            .warm_scene
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain(..)
            .collect();
        for old in drained {
            drop_off_thread(old);
        }
    }

    /// Returns the number of currently parked non-expired standby warm scenes
    /// (bounded by `MAX_STANDBY_CELLS = 2` — `B4` / `H13`).
    pub fn warm_scene_count(&self) -> usize {
        self.expire_stale_warm_scene();
        self.warm_scene
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// Returns all currently parked non-expired warm scene keys (`B4`).
    pub fn warm_scene_keys(&self) -> Vec<CellKey> {
        self.expire_stale_warm_scene();
        self.warm_scene
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(|e| e.key.clone())
            .collect()
    }

    /// Returns metadata `(warm_id, key, created)` of the most recently parked
    /// non-expired `WarmScene` without taking or mutating it (`H8`).
    /// Drops expired warm scenes off-thread automatically.
    pub fn warm_scene_info(&self) -> Option<(u64, CellKey, Instant)> {
        self.expire_stale_warm_scene();
        let slots = self
            .warm_scene
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slots
            .back()
            .map(|entry| (entry.id, entry.key.clone(), entry.created))
    }

    /// Read-only borrow of the parked `WarmScene` whose `id` matches
    /// `expected_id` and has not expired (`H8`, `B1`). Never removes the
    /// scene (preserving M1's P0 warm hit) and never mutates its pixels.
    pub fn with_warm_scene_ref<R>(
        &self,
        expected_id: u64,
        f: impl FnOnce(&LoadedScene, &SceneInputs) -> R,
    ) -> Option<R> {
        self.expire_stale_warm_scene();
        let slots = self
            .warm_scene
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = slots.iter().find(|e| e.id == expected_id)?;
        Some(f(&entry.scene, &entry.inputs))
    }

    /// Publishes a synthetic or prebuilt `LoadedScene` directly into the
    /// keyed multi-slot standby cache (`MAX_STANDBY_CELLS = 2`), returning its
    /// monotonic `warm_id`.
    #[cfg(feature = "probes")]
    pub fn publish_warm_scene_for_probe(
        &self,
        key: CellKey,
        inputs: SceneInputs,
        scene: LoadedScene,
        created: Instant,
    ) -> u64 {
        let id = next_warm_scene_id();
        let evicted = {
            let mut slots = self
                .warm_scene
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut evicted = Vec::new();
            let mut i = 0;
            while i < slots.len() {
                if slots[i].key == key {
                    if let Some(old) = slots.remove(i) {
                        evicted.push(old);
                    }
                } else {
                    i += 1;
                }
            }
            while slots.len() >= crate::preload::MAX_STANDBY_CELLS {
                if let Some(old) = slots.pop_front() {
                    evicted.push(old);
                }
            }
            slots.push_back(WarmScene {
                id,
                key,
                inputs,
                scene,
                scene_ms: 0.0,
                created,
                scratch: Arc::new(Mutex::new(crate::viewer::SpeculativeScratch::default())),
            });
            evicted
        };
        for old in evicted {
            drop_off_thread(old);
        }
        id
    }

    /// Returns whether a valid (non-expired) warm scene is currently staged for
    /// `key`.
    pub fn has_warm_scene(&self, key: &CellKey) -> bool {
        self.expire_stale_warm_scene();
        let slots = self
            .warm_scene
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slots.iter().any(|entry| entry.key == *key)
    }

    /// Returns the texture bytes retained in the most recently parked `WarmScene`'s
    /// `SpeculativeScratch` (invariant: `Some(0)` after N6).
    #[cfg(feature = "probes")]
    pub fn warm_scene_scratch_texture_bytes(&self) -> Option<usize> {
        let slots = self
            .warm_scene
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slots.back().map(|entry| {
            entry
                .scratch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .texture_bytes()
        })
    }

    /// Drops any expired warm scenes off the main thread.
    pub fn expire_stale_warm_scene(&self) {
        let expired: Vec<WarmScene> = {
            let mut slots = self
                .warm_scene
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut out = Vec::new();
            let mut i = 0;
            while i < slots.len() {
                if slots[i].created.elapsed() > WARM_SCENE_TTL {
                    if let Some(old) = slots.remove(i) {
                        out.push(old);
                    }
                } else {
                    i += 1;
                }
            }
            out
        };
        for old in expired {
            drop_off_thread(old);
        }
    }

    /// Cancels all queued and active background tickets except those matching
    /// `keep_key`.
    pub fn cancel_background_except(&self, keep_key: Option<&CellKey>) {
        let (lock, cv) = &*self.queue;
        {
            let mut q = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            q.jobs.retain(|job| {
                if keep_key.is_some_and(|k| k == &job.target.key) {
                    true
                } else {
                    job.cancel.store(true, Ordering::Release);
                    job.done.store(true, Ordering::Release);
                    let _ = job.tx.send(WarmOutcome::Cancelled {
                        key: job.target.key.clone(),
                        elapsed_ms: job.enqueued.elapsed().as_secs_f64() * 1000.0,
                        max_cancel_stretch_us: 0,
                    });
                    false
                }
            });
            for (_, key, _, cancel) in &q.active {
                if keep_key.is_none_or(|k| k != key) {
                    cancel.store(true, Ordering::Release);
                }
            }
            cv.notify_all();
        }
        if keep_key.is_none() {
            self.clear_warm_scene();
        }
    }

    /// Cancels all queued jobs and all active background jobs except a running
    /// sim-only (`!want_scene`) job for `fg_key` so `AreaCache`'s 80% hand-off
    /// can finish instead of throwing away nearly-complete collision/nav work
    /// (N4), while still cancelling matching scene builds so P0 never duplicates
    /// Stage 2 CPU/RAM (H2).
    fn cancel_background_for_foreground(&self, fg_key: &CellKey) {
        let (lock, cv) = &*self.queue;
        let mut q = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        q.jobs.retain(|job| {
            job.cancel.store(true, Ordering::Release);
            job.done.store(true, Ordering::Release);
            let _ = job.tx.send(WarmOutcome::Cancelled {
                key: job.target.key.clone(),
                elapsed_ms: job.enqueued.elapsed().as_secs_f64() * 1000.0,
                max_cancel_stretch_us: 0,
            });
            false
        });
        for (_, key, want_scene, cancel) in &q.active {
            if key != fg_key || *want_scene {
                cancel.store(true, Ordering::Release);
            }
        }
        cv.notify_all();
    }

    /// Cancels ALL background tickets and drops any staged warm scene off-thread
    /// (called on return-to-menu, save load, disconnect/`NeedLevel`, Studio
    /// toggle, or profile switch).
    pub fn cancel_all(&self) {
        self.cancel_background_except(None);
    }

    /// Cancels all pending/active background tickets and cleanly joins the
    /// worker pool (never blocking on `Store::cap`).
    pub fn shutdown(&self) {
        self.cancel_all();
        let (lock, cv) = &*self.queue;
        {
            let mut q = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            q.shutdown = true;
            cv.notify_all();
        }
        let handles: Vec<_> = {
            let mut guard = self
                .handles
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *guard)
        };
        for handle in handles {
            let _ = handle.join();
        }
        // M7: Briefly flush pending async `area-v7` bakes on clean shutdown so
        // short CLI runs still warm the on-disk store.
        session::flush_pending_bakes(Duration::from_millis(500));
    }
}

fn bg_worker_loop(
    queue: Arc<(Mutex<BgQueue>, Condvar)>,
    bg_sem: Arc<WorkerSemaphore>,
    warm_scene: Arc<Mutex<VecDeque<WarmScene>>>,
    fg_epoch: Arc<AtomicU64>,
    bg_completed: Arc<AtomicU64>,
    bg_cancelled: Arc<AtomicU64>,
    bg_panicked: Arc<AtomicU64>,
) {
    let (lock, cv) = &*queue;
    loop {
        let job = {
            let mut q = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            loop {
                if let Some(job) = q.jobs.pop_front() {
                    if job.cancel.load(Ordering::Acquire) {
                        job.done.store(true, Ordering::Release);
                        bg_cancelled.fetch_add(1, Ordering::Relaxed);
                        let _ = job.tx.send(WarmOutcome::Cancelled {
                            key: job.target.key.clone(),
                            elapsed_ms: job.enqueued.elapsed().as_secs_f64() * 1000.0,
                            max_cancel_stretch_us: 0,
                        });
                        continue;
                    }
                    q.active.push((
                        job.id,
                        job.target.key.clone(),
                        job.target.want_scene,
                        Arc::clone(&job.cancel),
                    ));
                    break Some(job);
                }
                if q.shutdown {
                    break None;
                }
                q = cv
                    .wait(q)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        };
        let Some(mut job) = job else {
            return;
        };

        let work = job.work.take();
        let started = Instant::now();
        let start_fg_epoch = fg_epoch.load(Ordering::Acquire);
        let budget = TaskBudget::background(Arc::clone(&job.cancel), Arc::clone(&bg_sem));
        let key = job.target.key.clone();
        let outcome = match catch_unwind(AssertUnwindSafe(|| {
            let _guard = budget.enter();
            if let Some(work) = work {
                return run_ahead_work(&job, work, &budget);
            }
            run_bg_warm(
                &job.target,
                &job.cancel,
                &budget,
                &warm_scene,
                &fg_epoch,
                start_fg_epoch,
            )
        })) {
            Ok(outcome) => outcome,
            Err(payload) => {
                let message = panic_message(payload.as_ref());
                bg_panicked.fetch_add(1, Ordering::Relaxed);
                bevy::log::error!(
                    target: "stream",
                    key = %key,
                    panic = %message,
                    "background stream worker panicked"
                );
                WarmOutcome::Failed {
                    key: key.clone(),
                    error: format!("background stream worker panicked: {message}"),
                }
            }
        };

        match &outcome {
            WarmOutcome::Ready { .. } => {
                bg_completed.fetch_add(1, Ordering::Relaxed);
            }
            WarmOutcome::Cancelled { .. } => {
                bg_cancelled.fetch_add(1, Ordering::Relaxed);
            }
            WarmOutcome::Failed { .. } => {}
        }

        // Remove from active list.
        {
            let mut q = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            q.active.retain(|(id, ..)| *id != job.id);
        }
        job.done.store(true, Ordering::Release);
        let _ = job.tx.send(outcome);
        let _ = started;
    }
}

/// Does the work of one caller (`StreamLoader::run_ahead`).
fn run_ahead_work(job: &BgJob, work: AheadWork, budget: &TaskBudget) -> WarmOutcome {
    let started = Instant::now();
    if !check_fault(FaultPhase::Open, &job.cancel) {
        work(&job.cancel);
    }
    let key = job.target.key.clone();
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let max_cancel_stretch_us = budget.max_stretch_us();
    if job.cancel.load(Ordering::Acquire) {
        return WarmOutcome::Cancelled {
            key,
            elapsed_ms,
            max_cancel_stretch_us,
        };
    }
    WarmOutcome::Ready {
        key,
        area_was_cached: false,
        scene_warmed: false,
        elapsed_ms,
        max_cancel_stretch_us,
    }
}

fn run_bg_warm(
    target: &PlanTarget,
    cancel: &AtomicBool,
    budget: &TaskBudget,
    warm_scene: &Arc<Mutex<VecDeque<WarmScene>>>,
    fg_epoch: &AtomicU64,
    start_fg_epoch: u64,
) -> WarmOutcome {
    let started = Instant::now();
    let key = target.key.clone();
    let Some((_, module_name)) = key.as_module() else {
        return WarmOutcome::Failed {
            key: key.clone(),
            error: format!("unsupported non-module CellKey for Odyssey loader: {key}"),
        };
    };
    if check_fault(FaultPhase::Open, cancel) {
        return WarmOutcome::Cancelled {
            key,
            elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
            max_cancel_stretch_us: budget.max_stretch_us(),
        };
    }

    // Low-memory guard (Opus Medium): never start speculative work if live
    // MemAvailable is below the safety floor.
    if !HardwareBudget::current().has_memory_headroom() {
        return WarmOutcome::Cancelled {
            key,
            elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
            max_cancel_stretch_us: budget.max_stretch_us(),
        };
    }

    // Stage 1: Warm AreaCache (collision + nav) + StaticExtras + ModuleIr.
    // Never creates a Resolver shared across tickets (Opus H4).
    let (resolver, ir, area_idx, area_was_cached) =
        match target.installer.warm_area_with_resolver(module_name) {
            Ok(v) => v,
            Err(session::PlanError::Cancelled) => {
                return WarmOutcome::Cancelled {
                    key,
                    elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
                    max_cancel_stretch_us: budget.max_stretch_us(),
                };
            }
            Err(err) => {
                return WarmOutcome::Failed {
                    key,
                    error: err.to_string(),
                };
            }
        };

    if check_fault(FaultPhase::Area, cancel) {
        return WarmOutcome::Cancelled {
            key,
            elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
            max_cancel_stretch_us: budget.max_stretch_us(),
        };
    }

    // Stage 2: Optional speculative LoadedScene (only on Standard/High and when
    // requested + live MemAvailable has headroom + no P0 transition began).
    let mut scene_warmed = false;
    if target.want_scene
        && fg_epoch.load(Ordering::Acquire) == start_fg_epoch
        && HardwareBudget::current().has_memory_headroom()
    {
        if check_fault(FaultPhase::Scene, cancel) {
            return WarmOutcome::Cancelled {
                key,
                elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
                max_cancel_stretch_us: budget.max_stretch_us(),
            };
        }
        let inputs = SceneInputs::capture(&target.installer, module_name);
        let (_spec_guard, scratch) = crate::viewer::enter_speculative_cache();
        match target
            .installer
            .build_scene_from_ir(&resolver, &ir, area_idx)
        {
            Ok((scene, scene_ms)) => {
                // N6: Release scratch textures now that LoadedScene owns its
                // copy so a parked WarmScene never doubles texture RAM; keep
                // parsed_models / model_irs / model_fx for M6 promotion.
                scratch
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .drop_textures();
                // B1 + H2 + N5: Repeat cancel, taint and fg_epoch checks while
                // holding the warm_scene mutex (the same lock spawn_foreground
                // holds when bumping fg_epoch and taking warm_scene).
                let evicted = {
                    let mut slots = warm_scene
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if cancel.load(Ordering::Acquire)
                        || rules::task_budget::is_tainted_or_cancelled()
                        || fg_epoch.load(Ordering::Acquire) != start_fg_epoch
                    {
                        drop(slots);
                        drop_off_thread(scene);
                        drop_off_thread(scratch);
                        return WarmOutcome::Cancelled {
                            key,
                            elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
                            max_cancel_stretch_us: budget.max_stretch_us(),
                        };
                    }
                    let mut evicted = Vec::new();
                    let mut i = 0;
                    while i < slots.len() {
                        if slots[i].key == key {
                            if let Some(old) = slots.remove(i) {
                                evicted.push(old);
                            }
                        } else {
                            i += 1;
                        }
                    }
                    while slots.len() >= crate::preload::MAX_STANDBY_CELLS {
                        if let Some(old) = slots.pop_front() {
                            evicted.push(old);
                        }
                    }
                    slots.push_back(WarmScene {
                        id: next_warm_scene_id(),
                        key: key.clone(),
                        inputs,
                        scene,
                        scene_ms,
                        created: Instant::now(),
                        scratch,
                    });
                    evicted
                };
                for old in evicted {
                    drop_off_thread(old);
                }
                scene_warmed = true;
            }
            Err(_) if cancel.load(Ordering::Acquire) => {
                drop_off_thread(scratch);
                return WarmOutcome::Cancelled {
                    key,
                    elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
                    max_cancel_stretch_us: budget.max_stretch_us(),
                };
            }
            Err(error) => {
                drop_off_thread(scratch);
                return WarmOutcome::Failed { key, error };
            }
        }
    }

    WarmOutcome::Ready {
        key,
        area_was_cached,
        scene_warmed,
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
        max_cancel_stretch_us: budget.max_stretch_us(),
    }
}

/// Convenience helper for preparing a `Prepared` inside `StreamLoader`'s
/// foreground `P0Critical` path (reusing a validated warm scene when present).
pub(crate) fn prepare_foreground(
    loader: &StreamLoader,
    installer: &Installer,
    request: &session::Request,
    want_scene: bool,
    warm: Option<WarmScene>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<Prepared, String> {
    if check_fault(FaultPhase::Plan, cancel) {
        if let Some(w) = warm {
            drop_off_thread(w);
        }
        return Err("plan cancelled".into());
    }
    // B2: Only capture `SceneInputs` when a candidate `WarmScene` actually
    // exists (zero filesystem/override work when warm is `None` or preload=0).
    let validated_scene = if want_scene && warm.is_some() {
        let live_inputs = SceneInputs::capture(installer, &request.module);
        loader.validate_warm_scene(warm, &live_inputs)
    } else {
        if let Some(w) = warm {
            drop_off_thread(w);
        }
        None
    };
    installer.prepare_with_warm_scene(request, want_scene, validated_scene, progress)
}
