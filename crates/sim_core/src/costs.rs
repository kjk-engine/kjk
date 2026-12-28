//! What the code of each mod costs the simulation.
//!
//! The numbers are for the log and for the player who looks for the mod that makes the game
//! slow. Nothing in the simulation reads them, so they may differ between two computers.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Counts what the code of one mod costs. Every place that runs the mod's code adds to it.
#[derive(Debug, Default)]
pub struct Meter {
    calls: AtomicU64,
    fuel: AtomicU64,
    nanos: AtomicU64,
    faults: AtomicU64,
    heavy: Mutex<Heavy>,
}

/// The functions of a mod that used more than half of what one call may use, each with its
/// highest call. A later version of the module host can count more fuel for the same work, so a
/// mod should stay below half of every limit.
pub type Heavy = BTreeMap<&'static str, Peak>;

/// The most that one call of a function used, and what one call may use. It is fuel for a module
/// and operations for a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Peak {
    pub used: u64,
    pub limit: u64,
}

/// What to tell the modder about each function in `heavy`.
pub fn heavy_calls(heavy: &Heavy) -> Vec<String> {
    let of = |(function, Peak { used, limit }): (&&str, &Peak)| {
        format!(
            "one call of `{function}` used {used} of {limit} units. A mod should stay below half of every limit"
        )
    };
    heavy.iter().map(of).collect()
}

/// Puts what `more` has into `heavy`. The higher call of a function stays.
pub fn join_heavy(heavy: &mut Heavy, more: Heavy) {
    for (function, peak) in more {
        let kept = heavy.entry(function).or_insert(peak);
        if peak.used > kept.used {
            *kept = peak;
        }
    }
}

/// What a `Meter` has counted since the world was made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cost {
    /// How many times the mod's code was called.
    pub calls: u64,
    /// The fuel that it used. One operation of a script counts as 10 units.
    pub fuel: u64,
    /// The time that it took. The time of a service that the mod asked is in it as well.
    pub nanos: u64,
    /// How many calls failed. What such a call did was undone.
    pub faults: u64,
}

impl Meter {
    /// Counts calls that used `fuel` and took `nanos` together.
    pub fn add(&self, calls: u64, fuel: u64, nanos: u64) {
        self.calls.fetch_add(calls, Ordering::Relaxed);
        self.fuel.fetch_add(fuel, Ordering::Relaxed);
        self.nanos.fetch_add(nanos, Ordering::Relaxed);
    }

    /// Counts a call that failed.
    pub fn fault(&self) {
        self.faults.fetch_add(1, Ordering::Relaxed);
    }

    /// Hears what one call of `function` used of what it may use. It keeps only a call that used
    /// more than half.
    pub fn used(&self, function: &'static str, peak: Peak) {
        if peak.used > peak.limit / 2 {
            let mut heavy = (self.heavy.lock()).unwrap_or_else(|poison| poison.into_inner());
            join_heavy(&mut heavy, Heavy::from([(function, peak)]));
        }
    }

    /// The functions that used more than half of what one call may use.
    pub fn heavy(&self) -> Heavy {
        let heavy = self.heavy.lock();
        heavy.unwrap_or_else(|poison| poison.into_inner()).clone()
    }

    pub fn read(&self) -> Cost {
        let of = |count: &AtomicU64| count.load(Ordering::Relaxed);
        Cost {
            calls: of(&self.calls),
            fuel: of(&self.fuel),
            nanos: of(&self.nanos),
            faults: of(&self.faults),
        }
    }
}

impl Cost {
    /// What was added since `before`.
    #[must_use]
    pub fn since(self, before: Cost) -> Cost {
        Cost {
            calls: self.calls.saturating_sub(before.calls),
            fuel: self.fuel.saturating_sub(before.fuel),
            nanos: self.nanos.saturating_sub(before.nanos),
            faults: self.faults.saturating_sub(before.faults),
        }
    }
}

impl std::iter::Sum for Cost {
    fn sum<I: Iterator<Item = Self>>(costs: I) -> Self {
        costs.fold(Self::default(), |all, cost| Self {
            calls: all.calls + cost.calls,
            fuel: all.fuel + cost.fuel,
            nanos: all.nanos + cost.nanos,
            faults: all.faults + cost.faults,
        })
    }
}
