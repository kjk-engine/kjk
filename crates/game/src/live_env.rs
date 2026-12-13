//! `KJK_*` settings that the perf server can change while kjk runs.
//!
//! A setting read through `var` takes the perf server's value when it has
//! set one (`set`), and the environment's otherwise. Without the perf
//! server nothing is ever set, and `var` reads the environment. A reader
//! that kept its value for the whole run keeps it now with `Cached`, which
//! reads it again only after `set`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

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
/// them. Until the server first changes them, which a player's run never
/// does, the value is read without a lock.
pub struct Cached<T> {
    first: OnceLock<T>,
    later: Mutex<Option<(u64, T)>>,
}

impl<T: Clone> Default for Cached<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone> Cached<T> {
    pub const fn new() -> Self {
        Cached {
            first: OnceLock::new(),
            later: Mutex::new(None),
        }
    }

    pub fn get(&self, make: impl FnOnce() -> T) -> T {
        let now = generation();
        if now == 0 {
            return self.first.get_or_init(make).clone();
        }
        let Ok(mut slot) = self.later.lock() else {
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
