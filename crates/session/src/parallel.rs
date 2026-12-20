//! Helpers that make loading an area faster. `par_map` reads or decodes a
//! list of files on several threads. `par_slices` works a long list in
//! slices on several threads. `load_map` does what `par_map` does, only
//! while the load-time switch (`load_pace_opt_enabled`) is on. `Recent` keeps
//! tables that are the same for every area of an install, so that the next
//! area's plan does not read them again.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The most threads that work at once in one `par_map` or one
/// `par_slices`.
const MAX_WORKERS: usize = 12;

/// Maps `f` over `items` on several threads and returns the results in the
/// order of `items`. It starts one thread fewer than the machine has, and
/// at most 12, so that the render thread keeps a core to itself while an
/// area loads. A list of one item, or a machine with two threads or fewer,
/// is mapped on the calling thread.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let default_workers = workers().min(items.len());
    let (workers, _permits) = rules::task_budget::acquire_workers(default_workers);
    let workers = workers.min(items.len());
    if workers <= 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let mut out: Vec<Option<R>> = std::iter::repeat_with(|| None).take(items.len()).collect();
    let inherited = rules::task_budget::current();
    std::thread::scope(|scope| {
        let f = &f;
        let next = &next;
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                let inherited = inherited.clone();
                scope.spawn(move || {
                    let _guard = inherited
                        .as_ref()
                        .map(rules::task_budget::TaskBudget::enter);
                    let mut local = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= items.len() {
                            break;
                        }
                        local.push((i, f(&items[i])));
                    }
                    local
                })
            })
            .collect();
        for handle in handles {
            for (i, value) in handle.join().expect("par_map worker panicked") {
                out[i] = Some(value);
            }
        }
    });
    out.into_iter()
        .map(|slot| slot.expect("par_map filled every slot"))
        .collect()
}

/// How many threads one `par_map` or `par_slices` may start: one fewer than
/// the machine has, and at most 12.
fn workers() -> usize {
    std::thread::available_parallelism()
        .map_or(4, std::num::NonZeroUsize::get)
        .saturating_sub(1)
        .min(MAX_WORKERS)
}

/// Cuts `items` in slices, runs `work` on each slice, and returns the
/// slices' results joined in the order of the slices. It cuts the items
/// evenly into as many slices as `par_map` would start threads, but no more
/// than `items.len() / min`, so every slice holds at least `min` items. The
/// calling thread works the first slice while a new thread works each of the
/// others, so no more threads work than `par_map` would start. A list of
/// fewer than `2 * min` items is worked on the calling thread, before the
/// machine's thread count is asked. `work` must give each item's results
/// from that item alone, so that the cut changes nothing in the joined
/// results. The cut is made once, so it suits work that costs about the same
/// for every item. Work whose items cost very different amounts stays on
/// `par_map`, whose threads each take the next item as they finish one. A
/// panic in a worker goes on in the calling thread with the worker's own
/// message.
pub fn par_slices<T: Sync, R: Send>(
    items: &[T],
    min: usize,
    work: impl Fn(&[T]) -> Vec<R> + Sync,
) -> Vec<R> {
    let min = min.max(1);
    if items.len() / min < 2 {
        return work(items);
    }
    let default_threads = workers().min(items.len() / min);
    let (threads, _permits) = rules::task_budget::acquire_workers(default_threads);
    let threads = threads.min(items.len() / min);
    if threads <= 1 {
        return work(items);
    }
    let (size, longer) = (items.len() / threads, items.len() % threads);
    let mut slices = Vec::with_capacity(threads);
    let mut rest = items;
    for index in 0..threads {
        let (slice, tail) = rest.split_at(size + usize::from(index < longer));
        slices.push(slice);
        rest = tail;
    }
    let work = &work;
    let inherited = rules::task_budget::current();
    std::thread::scope(|scope| {
        let running: Vec<_> = (slices[1..].iter())
            .map(|&slice| {
                let inherited = inherited.clone();
                scope.spawn(move || {
                    let _guard = inherited
                        .as_ref()
                        .map(rules::task_budget::TaskBudget::enter);
                    work(slice)
                })
            })
            .collect();
        let mut out = work(slices[0]);
        let others: Vec<Vec<R>> = (running.into_iter())
            .map(|thread| {
                thread
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect();
        out.reserve(others.iter().map(Vec::len).sum());
        for results in others {
            out.extend(results);
        }
        out
    })
}

/// Maps `f` over `items` with `par_map` while the load-time switch
/// (`load_pace_opt_enabled`) is on, and on the calling thread while it is
/// off.
pub fn load_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if crate::load_pace_opt_enabled() {
        par_map(items, f)
    } else {
        items.iter().map(f).collect()
    }
}

/// Values built once per key and kept for later plans. It keeps at most
/// `cap` values, and the oldest one goes when a new one would pass `cap`.
pub(crate) struct Recent<K, V> {
    entries: Mutex<Vec<(K, Arc<V>)>>,
    cap: usize,
}

impl<K: PartialEq, V> Recent<K, V> {
    pub(crate) const fn new(cap: usize) -> Self {
        Recent {
            entries: Mutex::new(Vec::new()),
            cap,
        }
    }

    /// The value kept under `key`. When there is none, `build` makes it and
    /// it is kept under `key`. Without a key, `build` makes the value and
    /// nothing is kept.
    pub(crate) fn get_or_build(
        &self,
        key: Option<K>,
        build: impl FnOnce() -> Option<V>,
    ) -> Option<Arc<V>> {
        let Some(key) = key else {
            return build().map(Arc::new);
        };
        let found = (self.lock().iter())
            .find(|(kept, _)| *kept == key)
            .map(|(_, value)| Arc::clone(value));
        if found.is_some() {
            return found;
        }
        let built = Arc::new(build()?);
        // Never cache partial/corrupt values produced after a cancelled read (B1).
        if rules::task_budget::is_tainted_or_cancelled() {
            return None;
        }
        let mut entries = self.lock();
        entries.retain(|(kept, _)| *kept != key);
        if entries.len() >= self.cap {
            entries.remove(0);
        }
        entries.push((key, Arc::clone(&built)));
        Some(built)
    }

    pub(crate) fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> MutexGuard<'_, Vec<(K, Arc<V>)>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
