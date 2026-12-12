//! `KJK_*` settings that the perf server can change while kjk runs.
//!
//! A setting read through `var` takes the perf server's value when it has
//! set one (`set`), and the environment's otherwise. Without the perf
//! server nothing is ever set, and `var` reads the environment. A reader
//! that kept its value for the whole run keeps it now with `Cached`, which
//! reads it again only after `set`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};

/// The server's values: `Some` sets a setting, `None` unsets it.
static OVERRIDES: RwLock<BTreeMap<String, Option<String>>> = RwLock::new(BTreeMap::new());
/// How many times `set` ran.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The setting `key`: the perf server's value, else the environment's.
pub fn var(key: &str) -> Option<String> {
    if GENERATION.load(Ordering::Acquire) != 0
        && let Ok(overrides) = OVERRIDES.read()
        && let Some(value) = overrides.get(key)
    {
        return value.clone();
    }
    std::env::var(key).ok()
}

/// How many times the server changed the settings.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

/// Puts the server's values in place of any it set before.
pub(crate) fn set(values: BTreeMap<String, Option<String>>) {
    if let Ok(mut overrides) = OVERRIDES.write() {
        *overrides = values;
    }
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// A value made from settings, made again only after the server changes
/// them.
pub struct Cached<T>(Mutex<Option<(u64, T)>>);

impl<T: Clone> Default for Cached<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone> Cached<T> {
    pub const fn new() -> Self {
        Cached(Mutex::new(None))
    }

    pub fn get(&self, make: impl FnOnce() -> T) -> T {
        let now = generation();
        let Ok(mut slot) = self.0.lock() else {
            return make();
        };
        match &*slot {
            Some((at, value)) if *at == now => value.clone(),
            _ => {
                let value = make();
                *slot = Some((now, value.clone()));
                value
            }
        }
    }
}
