//! Thread-local cooperative cancellation, runnable-thread budgeting, and live
//! audio I/O deference shared across `vfs`, `collision`, `collision_odyssey`,
//! `session`, `game`, and `game_render`.
//!
//! When no `TaskBudget` is active on the current thread (the default for
//! foreground `P0Critical` loads and tests), all helpers are zero-overhead
//! pass-throughs that preserve exact `origin/main` thread counts.

use std::any::Any;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Counting permit pool capping total concurrent background runnable threads
/// (both active background worker threads and any inner scoped helper threads).
///
/// Each root [`TaskBudget::background`] holds 1 slot for its entire lifetime
/// (including while unwinding after cancellation), and inner parallel loops
/// (`par_map`, `NavMesh::mark`, `light_probes`, etc.) acquire from the
/// remaining slots. Thus total active background threads never exceed
/// `max_total`, even when multiple tickets run concurrently or overlap during
/// cancellation.
#[derive(Debug)]
pub struct WorkerSemaphore {
    avail: AtomicUsize,
    max_total: usize,
    waiters: AtomicUsize,
    wait_lock: Mutex<()>,
    wait_cv: Condvar,
}

impl WorkerSemaphore {
    pub fn new(max_total_threads: usize) -> Arc<Self> {
        let max_total = max_total_threads.max(1);
        Arc::new(Self {
            avail: AtomicUsize::new(max_total),
            max_total,
            waiters: AtomicUsize::new(0),
            wait_lock: Mutex::new(()),
            wait_cv: Condvar::new(),
        })
    }

    pub fn max_total(&self) -> usize {
        self.max_total
    }

    /// Remaining available runnable slots right now (for tests/telemetry).
    pub fn available(&self) -> usize {
        self.avail.load(Ordering::Acquire)
    }

    /// Tries to acquire up to `wanted` runnable-thread permits without
    /// blocking. Returns an RAII guard holding the granted count (`0..=wanted`).
    pub fn try_acquire(self: &Arc<Self>, wanted: usize) -> WorkerPermits {
        if wanted == 0 {
            return WorkerPermits {
                sem: Arc::clone(self),
                count: 0,
            };
        }
        loop {
            let cur = self.avail.load(Ordering::Acquire);
            let take = cur.min(wanted);
            if take == 0 {
                return WorkerPermits {
                    sem: Arc::clone(self),
                    count: 0,
                };
            }
            if self
                .avail
                .compare_exchange_weak(cur, cur - take, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return WorkerPermits {
                    sem: Arc::clone(self),
                    count: take,
                };
            }
        }
    }

    /// Acquires 1 runnable-thread permit, waiting briefly on a condvar if all
    /// permits are currently held by another active background job's helpers,
    /// or returning an empty permit immediately if `cancel` is signalled (N10).
    pub fn acquire_one_cancellable(self: &Arc<Self>, cancel: &AtomicBool) -> WorkerPermits {
        let fast = self.try_acquire(1);
        if fast.count == 1 || cancel.load(Ordering::Acquire) {
            return fast;
        }
        struct WaiterGuard<'a>(&'a AtomicUsize);
        impl Drop for WaiterGuard<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::AcqRel);
            }
        }
        self.waiters.fetch_add(1, Ordering::AcqRel);
        let _wg = WaiterGuard(&self.waiters);
        let mut guard = self
            .wait_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            let permit = self.try_acquire(1);
            if permit.count == 1 || cancel.load(Ordering::Acquire) {
                return permit;
            }
            let (next, _) = self
                .wait_cv
                .wait_timeout(guard, Duration::from_millis(10))
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard = next;
        }
    }
}

/// RAII guard returning acquired runnable-thread permits on drop.
#[derive(Debug)]
pub struct WorkerPermits {
    sem: Arc<WorkerSemaphore>,
    count: usize,
}

impl WorkerPermits {
    /// Number of extra helper threads granted (in addition to the caller).
    pub fn extra(&self) -> usize {
        self.count
    }

    /// Total runnable threads for this loop (caller + granted helpers).
    pub fn total_threads(&self) -> usize {
        1 + self.count
    }
}

impl Drop for WorkerPermits {
    fn drop(&mut self) {
        if self.count > 0 {
            self.sem.avail.fetch_add(self.count, Ordering::Release);
            self.count = 0;
            if self.sem.waiters.load(Ordering::Acquire) > 0 {
                let _g = self
                    .sem
                    .wait_lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                self.sem.wait_cv.notify_all();
            }
        }
    }
}

/// Per-ticket cooperative cancellation, taint tracking, speculative scratch
/// propagation, and thread budget propagated via TLS across all scoped helper
/// threads.
#[derive(Clone)]
pub struct TaskBudget {
    cancel: Arc<AtomicBool>,
    /// Sticky taint flag: set as soon as any cancelled read or early-out
    /// happens under this budget. Refuses `Store::put` and process-wide cache
    /// inserts so partial/corrupt data can never be persisted (B1).
    tainted: Arc<AtomicBool>,
    background: bool,
    /// Only measure inter-check `Instant::now()` stretches on background
    /// tickets or when explicitly enabled for probes (M8: zero P0 overhead).
    measure_stretch: bool,
    semaphore: Option<Arc<WorkerSemaphore>>,
    /// Holds 1 runnable slot in `semaphore` for the entire lifetime of a root
    /// background ticket (including while unwinding after cancel, M2).
    _root_slot: Option<Arc<WorkerPermits>>,
    /// Shared per-ticket speculative scratch cache propagated to all scoped
    /// `par_map` helper threads so they never poison global viewer LRUs (H1).
    speculative_scratch: Option<Arc<dyn Any + Send + Sync>>,
    /// Longest observed interval (microseconds) between cancel checks.
    max_stretch_us: Arc<AtomicU64>,
}

impl std::fmt::Debug for TaskBudget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskBudget")
            .field("background", &self.background)
            .field("cancelled", &self.cancel.load(Ordering::Relaxed))
            .field("tainted", &self.tainted.load(Ordering::Relaxed))
            .field("speculative", &self.speculative_scratch.is_some())
            .finish()
    }
}

impl TaskBudget {
    /// Creates a foreground (`P0Critical`) budget: supports cooperative
    /// cancellation while leaving all thread counts identical to `origin/main`
    /// and avoiding per-check `Instant::now()` overhead in release builds.
    pub fn foreground(cancel: Arc<AtomicBool>) -> Self {
        Self {
            cancel,
            tainted: Arc::new(AtomicBool::new(false)),
            background: false,
            measure_stretch: false,
            semaphore: None,
            _root_slot: None,
            speculative_scratch: None,
            max_stretch_us: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Creates a background (`P1..P3`) budget with cooperative cancellation,
    /// chunked VFS audio-deference reads, and a strict runnable-thread cap.
    ///
    /// Automatically reserves 1 root slot from `semaphore` for the lifetime of
    /// this ticket (and its clones).
    pub fn background(cancel: Arc<AtomicBool>, semaphore: Arc<WorkerSemaphore>) -> Self {
        let root_slot = Arc::new(semaphore.acquire_one_cancellable(&cancel));
        Self {
            cancel,
            tainted: Arc::new(AtomicBool::new(false)),
            background: true,
            measure_stretch: true,
            semaphore: Some(semaphore),
            _root_slot: Some(root_slot),
            speculative_scratch: None,
            max_stretch_us: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Attaches a shared speculative scratch cache to a clone of this budget
    /// so all scoped helper threads inherit speculative cache isolation (H1).
    pub fn with_speculative_scratch(&self, scratch: Arc<dyn Any + Send + Sync>) -> Self {
        let mut next = self.clone();
        next.speculative_scratch = Some(scratch);
        next
    }

    pub fn cancel_flag(&self) -> &Arc<AtomicBool> {
        &self.cancel
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub fn is_cancelled_flag(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub fn mark_tainted_flag(&self) {
        self.tainted.store(true, Ordering::Release);
    }

    pub fn is_tainted_flag(&self) -> bool {
        self.tainted.load(Ordering::Acquire)
    }

    pub fn is_background_ticket(&self) -> bool {
        self.background
    }

    pub fn max_stretch_us(&self) -> u64 {
        self.max_stretch_us.load(Ordering::Relaxed)
    }

    /// Installs this budget on the current thread until the returned guard drops.
    pub fn enter(&self) -> BudgetGuard {
        let prev = CURRENT_BUDGET.with(|cell| {
            let last_check = if self.measure_stretch {
                Some(Instant::now())
            } else {
                None
            };
            cell.borrow_mut().replace(ActiveBudget {
                budget: self.clone(),
                last_check,
            })
        });
        BudgetGuard { prev }
    }
}

struct ActiveBudget {
    budget: TaskBudget,
    last_check: Option<Instant>,
}

thread_local! {
    static CURRENT_BUDGET: RefCell<Option<ActiveBudget>> = const { RefCell::new(None) };
}

/// RAII guard restoring the previous thread-local `TaskBudget` on drop.
pub struct BudgetGuard {
    prev: Option<ActiveBudget>,
}

impl Drop for BudgetGuard {
    fn drop(&mut self) {
        CURRENT_BUDGET.with(|cell| {
            *cell.borrow_mut() = self.prev.take();
        });
    }
}

/// Returns a clone of the current thread's `TaskBudget` (if any) so scoped
/// worker threads can inherit it via `budget.enter()`.
pub fn current() -> Option<TaskBudget> {
    CURRENT_BUDGET.with(|cell| cell.borrow().as_ref().map(|a| a.budget.clone()))
}

/// Returns `true` if the current thread's `TaskBudget` has been cancelled.
///
/// When `true`, also marks the budget's sticky `tainted` flag so no downstream
/// caller can persist partial results to `Store` or process-wide caches (B1).
/// Only samples `Instant::now()` on background tickets (M8).
pub fn is_cancelled() -> bool {
    CURRENT_BUDGET.with(|cell| {
        let mut slot = cell.borrow_mut();
        let Some(active) = slot.as_mut() else {
            return false;
        };
        if let Some(prev) = active.last_check.as_mut() {
            let now = Instant::now();
            let dt_us = now.saturating_duration_since(*prev).as_micros() as u64;
            *prev = now;
            active
                .budget
                .max_stretch_us
                .fetch_max(dt_us, Ordering::Relaxed);
        }
        if active.budget.cancel.load(Ordering::Acquire) {
            active.budget.tainted.store(true, Ordering::Release);
            true
        } else {
            false
        }
    })
}

/// Explicitly marks the current thread's `TaskBudget` as tainted (B1).
pub fn mark_tainted() {
    CURRENT_BUDGET.with(|cell| {
        if let Some(active) = cell.borrow().as_ref() {
            active.budget.tainted.store(true, Ordering::Release);
        }
    });
}

/// Returns `true` if the current thread's `TaskBudget` is cancelled OR has
/// previously observed a cancelled read / early-out (sticky across all scoped
/// helper threads of the job).
pub fn is_tainted_or_cancelled() -> bool {
    CURRENT_BUDGET.with(|cell| {
        let slot = cell.borrow();
        let Some(active) = slot.as_ref() else {
            return false;
        };
        if active.budget.tainted.load(Ordering::Acquire) {
            return true;
        }
        if active.budget.cancel.load(Ordering::Acquire) {
            active.budget.tainted.store(true, Ordering::Release);
            return true;
        }
        false
    })
}

/// Returns `true` when executing inside a background (`P1..P3`) ticket.
pub fn is_background() -> bool {
    CURRENT_BUDGET.with(|cell| cell.borrow().as_ref().is_some_and(|a| a.budget.background))
}

/// Returns `true` when executing inside a speculative cache-isolated ticket
/// (propagated automatically to all scoped helper threads, H1).
pub fn is_speculative() -> bool {
    CURRENT_BUDGET.with(|cell| {
        cell.borrow()
            .as_ref()
            .is_some_and(|a| a.budget.speculative_scratch.is_some())
    })
}

/// Returns the shared speculative scratch object attached to the current
/// thread's `TaskBudget`, if any (H1).
pub fn speculative_scratch<T: Send + Sync + 'static>() -> Option<Arc<T>> {
    CURRENT_BUDGET.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|a| a.budget.speculative_scratch.as_ref())
            .and_then(|any| Arc::clone(any).downcast::<T>().ok())
    })
}

/// Enters speculative scratch isolation on the current thread (cloning the
/// active `TaskBudget` if any, or creating an ephemeral background-free budget
/// carrying `scratch`), so any scoped helper threads spawned inside the guard
/// inherit `scratch` via `TaskBudget::current()` (H1).
pub fn enter_speculative_scratch(scratch: Arc<dyn Any + Send + Sync>) -> BudgetGuard {
    let budget = match current() {
        Some(existing) => existing.with_speculative_scratch(scratch),
        None => TaskBudget::foreground(Arc::new(AtomicBool::new(false)))
            .with_speculative_scratch(scratch),
    };
    budget.enter()
}

/// Resolves how many threads a parallel loop may use given `default_workers`.
///
/// - Outside a background budget (including `P0Critical`): returns
///   `(default_workers, None)` — 100% identical to `origin/main`.
/// - Inside a background budget: acquires non-blocking permits from the
///   ticket's [`WorkerSemaphore`] so total runnable threads never exceed the
///   hardware tier's background cap.
pub fn acquire_workers(default_workers: usize) -> (usize, Option<WorkerPermits>) {
    let default_workers = default_workers.max(1);
    let sem = CURRENT_BUDGET.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|a| a.budget.semaphore.clone())
    });
    let Some(sem) = sem else {
        return (default_workers, None);
    };
    let permits = sem.try_acquire(default_workers.saturating_sub(1));
    let total = permits.total_threads().min(default_workers);
    (total, Some(permits))
}

/// Returns `true` if a parallel section (`std::thread::scope` spawning 1 extra
/// thread beside the caller) may spawn a helper thread, returning the permit
/// guard when allowed.
pub fn try_acquire_one_helper() -> Option<WorkerPermits> {
    let sem = CURRENT_BUDGET.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|a| a.budget.semaphore.clone())
    })?;
    let permits = sem.try_acquire(1);
    if permits.extra() > 0 {
        Some(permits)
    } else {
        None
    }
}

/// Global counter of active live dialogue/ambience audio VFS reads.
static AUDIO_IO_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// RAII guard marking a live dialogue or ambience VFS read in progress so
/// background speculative archive reads yield between chunks.
pub struct AudioIoGuard;

impl Drop for AudioIoGuard {
    fn drop(&mut self) {
        AUDIO_IO_IN_FLIGHT.fetch_sub(1, Ordering::Release);
    }
}

pub fn enter_audio_io() -> AudioIoGuard {
    AUDIO_IO_IN_FLIGHT.fetch_add(1, Ordering::Acquire);
    AudioIoGuard
}

pub fn audio_io_active() -> bool {
    AUDIO_IO_IN_FLIGHT.load(Ordering::Acquire) > 0
}

/// Yields briefly if a background ticket is reading while live audio I/O is
/// active, returning `true` if cancelled while waiting.
pub fn yield_for_audio_io() -> bool {
    if !is_background() {
        return is_cancelled();
    }
    let mut spins = 0u8;
    while audio_io_active() && spins < 8 {
        if is_cancelled() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
        spins += 1;
    }
    is_cancelled()
}

// --- Deterministic fault / HDD latency injection hooks (Spikes 3, 4, 8) ---

static VFS_READ_DELAY_MS: AtomicU64 = AtomicU64::new(u64::MAX);
static STORE_READ_DELAY_MS: AtomicU64 = AtomicU64::new(u64::MAX);

fn env_u64(name: &str) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

pub fn set_vfs_read_delay_ms(ms: u64) {
    VFS_READ_DELAY_MS.store(ms, Ordering::Relaxed);
}

pub fn vfs_read_delay_ms() -> u64 {
    let v = VFS_READ_DELAY_MS.load(Ordering::Relaxed);
    if v != u64::MAX {
        return v;
    }
    static INIT: OnceLock<u64> = OnceLock::new();
    *INIT.get_or_init(|| env_u64("KJK_VFS_READ_DELAY_MS"))
}

pub fn set_store_read_delay_ms(ms: u64) {
    STORE_READ_DELAY_MS.store(ms, Ordering::Relaxed);
}

pub fn store_read_delay_ms() -> u64 {
    let v = STORE_READ_DELAY_MS.load(Ordering::Relaxed);
    if v != u64::MAX {
        return v;
    }
    static INIT: OnceLock<u64> = OnceLock::new();
    *INIT.get_or_init(|| env_u64("KJK_STORE_READ_DELAY_MS"))
}

/// Self-check of `WorkerSemaphore` and `TaskBudget` invariants invoked by
/// `world streaming m1` probes (all tests stay inside probes / `approved_tests`).
#[doc(hidden)]
pub fn verify_invariants() -> Result<(), String> {
    // 1. Potato semaphore grants 0 extra helper threads.
    {
        let cancel = Arc::new(AtomicBool::new(false));
        let sem = WorkerSemaphore::new(1);
        let budget = TaskBudget::background(cancel, sem);
        let _g = budget.enter();
        let (workers, permits) = acquire_workers(12);
        if workers != 1
            || permits.is_none_or(|p| p.extra() != 0)
            || try_acquire_one_helper().is_some()
        {
            return Err("potato semaphore granted extra threads".into());
        }
    }
    // 2. Standard semaphore caps nested loops.
    {
        let cancel = Arc::new(AtomicBool::new(false));
        let sem = WorkerSemaphore::new(2);
        let budget = TaskBudget::background(cancel, sem);
        let _g = budget.enter();
        let (w1, _p1) = acquire_workers(8);
        let (w2, _p2) = acquire_workers(8);
        if w1 != 2 || w2 != 1 {
            return Err(format!("standard nested cap mismatch: w1={w1}, w2={w2}"));
        }
    }
    // 3. Foreground preserves exact origin/main worker count & sets sticky taint on cancel.
    {
        let cancel = Arc::new(AtomicBool::new(false));
        let budget = TaskBudget::foreground(cancel.clone());
        let _g = budget.enter();
        let (w, permits) = acquire_workers(12);
        if w != 12 || permits.is_some() || is_cancelled() {
            return Err("foreground budget modified worker count or started cancelled".into());
        }
        cancel.store(true, Ordering::Release);
        if !is_cancelled() || !is_tainted_or_cancelled() {
            return Err("foreground cancel did not set sticky taint".into());
        }
    }
    // 4. Concurrent background tickets strictly share total slots (M2).
    {
        let sem = WorkerSemaphore::new(2);
        let b1 = TaskBudget::background(Arc::new(AtomicBool::new(false)), Arc::clone(&sem));
        let b2 = TaskBudget::background(Arc::new(AtomicBool::new(false)), Arc::clone(&sem));
        if sem.available() != 0 {
            return Err("expected 0 remaining slots with 2 active tickets on cap=2".into());
        }
        {
            let _g1 = b1.enter();
            let (w1, _p1) = acquire_workers(8);
            if w1 != 1 {
                return Err(format!(
                    "expected 1 worker while second ticket holds slot, got {w1}"
                ));
            }
        }
        drop(b2);
        if sem.available() != 1 {
            return Err("expected 1 freed slot after second ticket dropped".into());
        }
        let _g1 = b1.enter();
        let (w2, _p2) = acquire_workers(8);
        if w2 != 2 {
            return Err(format!(
                "expected 2 workers after second ticket dropped, got {w2}"
            ));
        }
    }
    // 5. Second background ticket blocks on 1-slot semaphore until released (N10).
    {
        let sem = WorkerSemaphore::new(1);
        let b1 = TaskBudget::background(Arc::new(AtomicBool::new(false)), Arc::clone(&sem));
        let acquired = Arc::new(AtomicBool::new(false));
        let acquired_c = Arc::clone(&acquired);
        let sem_c = Arc::clone(&sem);
        let handle = std::thread::spawn(move || {
            let _b2 = TaskBudget::background(Arc::new(AtomicBool::new(false)), sem_c);
            acquired_c.store(true, Ordering::Release);
        });
        std::thread::sleep(Duration::from_millis(15));
        if acquired.load(Ordering::Acquire) {
            return Err("second background ticket bypassed 1-slot semaphore".into());
        }
        drop(b1);
        let _ = handle.join();
        if !acquired.load(Ordering::Acquire) || sem.available() != 1 {
            return Err("second background ticket did not acquire/release slot".into());
        }
    }
    Ok(())
}
