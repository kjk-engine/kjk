//! Helpers that make loading an area faster. `par_map` reads or decodes a
//! list of files on several threads. `load_map` does the same only while
//! the load-time switch (`load_pace_opt_enabled`) is on. `Recent` keeps
//! tables that are the same for every area of an install, so that the next
//! area's plan does not read them again.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The most threads one `par_map` starts.
const MAX_WORKERS: usize = 12;

/// Maps `f` over `items` on several threads and returns the results in the
/// order of `items`. It starts one thread fewer than the machine has, and
/// at most 12, so that the render thread keeps a core to itself while an
/// area loads. A list of one item, or a machine with two threads or fewer,
/// is mapped on the calling thread.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let workers = std::thread::available_parallelism()
        .map_or(4, std::num::NonZeroUsize::get)
        .saturating_sub(1)
        .min(items.len())
        .min(MAX_WORKERS);
    if workers <= 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let mut out: Vec<Option<R>> = std::iter::repeat_with(|| None).take(items.len()).collect();
    std::thread::scope(|scope| {
        let f = &f;
        let next = &next;
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(move || {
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
        let mut entries = self.lock();
        entries.retain(|(kept, _)| *kept != key);
        if entries.len() >= self.cap {
            entries.remove(0);
        }
        entries.push((key, Arc::clone(&built)));
        Some(built)
    }

    fn lock(&self) -> MutexGuard<'_, Vec<(K, Arc<V>)>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
