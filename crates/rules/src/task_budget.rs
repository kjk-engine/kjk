//! Thread-local cooperative cancellation, runnable-thread budgeting, and live
//! audio I/O deference shared across `vfs`, `collision`, `collision_odyssey`,
//! `session`, `game`, and `game_render`.
//!
//! When no `TaskBudget` is active on the current thread (the default for
//! foreground `P0Critical` loads and tests), all helpers are zero-overhead
//! pass-throughs that preserve exact `origin/main` thread counts.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Counting permit pool capping total concurrent background helper threads.
///
/// The background worker itself already occupies 1 runnable slot, so a pool
/// initialized with `max_total_threads = 1` (Potato) has `0` extra permits and
/// forces all inner `par_map` / `NavMesh::mark` / `light_probes` loops onto
/// the calling thread with zero extra OS threads spawned.
#[derive(Debug)]
pub struct WorkerSemaphore {
    extra_avail: AtomicUsize,
    max_total: usize,
}

impl WorkerSemaphore {
    pub fn new(max_total_threads: usize) -> Arc<Self> {
        let max_total = max_total_threads.max(1);
        Arc::new(Self {
            extra_avail: AtomicUsize::new(max_total.saturating_sub(1)),
            max_total,
        })
    }

    pub fn max_total(&self) -> usize {
        self.max_total
    }

    /// Tries to acquire up to `wanted` extra helper-thread permits without
    /// blocking. Returns an RAII guard holding the granted count (`0..=wanted`).
    pub fn try_acquire(self: &Arc<Self>, wanted: usize) -> WorkerPermits {
        if wanted == 0 || self.max_total <= 1 {
            return WorkerPermits {
                sem: Arc::clone(self),
                count: 0,
            };
        }
        loop {
            let cur = self.extra_avail.load(Ordering::Acquire);
            let take = cur.min(wanted);
            if take == 0 {
                return WorkerPermits {
                    sem: Arc::clone(self),
                    count: 0,
                };
            }
            if self
                .extra_avail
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
}

/// RAII guard returning acquired helper-thread permits on drop.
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
            self.sem
                .extra_avail
                .fetch_add(self.count, Ordering::Release);
            self.count = 0;
        }
    }
}

/// Per-ticket cooperative cancellation + thread budget propagated via TLS.
#[derive(Clone, Debug)]
pub struct TaskBudget {
    cancel: Arc<AtomicBool>,
    background: bool,
    semaphore: Option<Arc<WorkerSemaphore>>,
    /// Longest observed interval (microseconds) between cancel checks.
    max_stretch_us: Arc<AtomicU64>,
}

impl TaskBudget {
    /// Creates a foreground (`P0Critical`) budget: supports cooperative
    /// cancellation while leaving all thread counts identical to `origin/main`.
    pub fn foreground(cancel: Arc<AtomicBool>) -> Self {
        Self {
            cancel,
            background: false,
            semaphore: None,
            max_stretch_us: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Creates a background (`P1..P3`) budget with cooperative cancellation,
    /// chunked VFS audio-deference reads, and a hard runnable-thread cap.
    pub fn background(cancel: Arc<AtomicBool>, semaphore: Arc<WorkerSemaphore>) -> Self {
        Self {
            cancel,
            background: true,
            semaphore: Some(semaphore),
            max_stretch_us: Arc::new(AtomicU64::new(0)),
        }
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

    pub fn is_background_ticket(&self) -> bool {
        self.background
    }

    pub fn max_stretch_us(&self) -> u64 {
        self.max_stretch_us.load(Ordering::Relaxed)
    }

    /// Installs this budget on the current thread until the returned guard drops.
    pub fn enter(&self) -> BudgetGuard {
        let prev = CURRENT_BUDGET.with(|cell| {
            cell.borrow_mut().replace(ActiveBudget {
                budget: self.clone(),
                last_check: Instant::now(),
            })
        });
        BudgetGuard { prev }
    }
}

struct ActiveBudget {
    budget: TaskBudget,
    last_check: Instant,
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

/// Returns `true` if the current thread's `TaskBudget` has been cancelled, and
/// updates the ticket's max-interval telemetry.
pub fn is_cancelled() -> bool {
    CURRENT_BUDGET.with(|cell| {
        let mut slot = cell.borrow_mut();
        let Some(active) = slot.as_mut() else {
            return false;
        };
        let now = Instant::now();
        let dt_us = now.saturating_duration_since(active.last_check).as_micros() as u64;
        active.last_check = now;
        active
            .budget
            .max_stretch_us
            .fetch_max(dt_us, Ordering::Relaxed);
        active.budget.cancel.load(Ordering::Acquire)
    })
}

/// Returns `true` when executing inside a background (`P1..P3`) ticket.
pub fn is_background() -> bool {
    CURRENT_BUDGET.with(|cell| cell.borrow().as_ref().is_some_and(|a| a.budget.background))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn potato_semaphore_grants_zero_extra_threads() {
        let cancel = Arc::new(AtomicBool::new(false));
        let sem = WorkerSemaphore::new(1);
        let budget = TaskBudget::background(cancel, sem);
        let _g = budget.enter();
        let (workers, permits) = acquire_workers(12);
        assert_eq!(workers, 1);
        assert_eq!(permits.unwrap().extra(), 0);
        assert!(try_acquire_one_helper().is_none());
    }

    #[test]
    fn standard_semaphore_caps_nested_loops() {
        let cancel = Arc::new(AtomicBool::new(false));
        let sem = WorkerSemaphore::new(2);
        let budget = TaskBudget::background(cancel, sem);
        let _g = budget.enter();
        let (w1, _p1) = acquire_workers(8);
        assert_eq!(w1, 2);
        // Nested loop sees 0 remaining permits while outer holds the 1 extra permit.
        let (w2, _p2) = acquire_workers(8);
        assert_eq!(w2, 1);
    }

    #[test]
    fn foreground_preserves_exact_origin_main_worker_count() {
        let cancel = Arc::new(AtomicBool::new(false));
        let budget = TaskBudget::foreground(cancel.clone());
        let _g = budget.enter();
        let (w, permits) = acquire_workers(12);
        assert_eq!(w, 12);
        assert!(permits.is_none());
        assert!(!is_cancelled());
        cancel.store(true, Ordering::Release);
        assert!(is_cancelled());
    }
}
