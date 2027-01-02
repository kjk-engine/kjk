//! Systems of mods that run at a fixed rate (`kjk.systems@1`), such as an economy that works
//! once a second.
//!
//! A mod chooses its rate under `[wasm.system]` in its `mod.toml`. The host calls it when a
//! period begins. A system with more work than fits into one call returns a cursor, and the
//! host calls it again with that cursor on the next tick. A module keeps nothing between two
//! calls, so the cursor and the mod's tables are all that goes on.

use std::sync::Arc;

use mod_abi::campaign::{CADENCES, CURSOR_BYTES};
use mod_abi::interop::FUEL_CALL;

use crate::cold_cx::ColdCx;

/// The most fuel of one call.
pub const MOST_FUEL_OF_CALL: u64 = mod_abi::campaign::SYSTEM_FUEL;
/// The most fuel of the systems of all mods in one tick. Each call counts for
/// `mod_abi::interop::FUEL_CALL` more than it uses.
///
/// Five real mods were measured (`docs/wasm-host-findings.md`, "Six real mods"). The slowest one
/// of them needs 0.693 ns for a unit, so a tick that uses all of this takes 0.36 ms. The goal is
/// at most 0.4 ms. Two calls with [`MOST_FUEL_OF_CALL`] fit into a tick.
pub const MOST_FUEL_OF_TICK: u64 = 520_000;
/// The most periods that a system which is late can catch up with in one tick.
const MOST_PERIODS_OF_TICK: u32 = 4;
/// The most calls into which a system can divide its work after a time skip.
pub const MOST_CALLS_FOR_SKIP: u32 = 32;

/// Where a system goes on in its next call. The system alone knows what the bytes mean. They
/// are zero when it begins.
pub type Cursor = [u8; CURSOR_BYTES];

/// How often a system runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cadence {
    EveryTick,
    /// 25 times a second.
    Hz25,
    /// 5 times a second.
    Hz5,
    /// Once a second.
    Hz1,
    /// Once a minute.
    Minute,
    /// Only for events and time skips.
    EventOnly,
}

impl Cadence {
    /// The cadences in the order of their words for `mod.toml` (`CADENCES`).
    pub const ALL: [Cadence; CADENCES.len()] = [
        Cadence::EveryTick,
        Cadence::Hz25,
        Cadence::Hz5,
        Cadence::Hz1,
        Cadence::Minute,
        Cadence::EventOnly,
    ];

    pub fn named(name: &str) -> Option<Cadence> {
        let nth = CADENCES.iter().position(|word| *word == name)?;
        Some(Self::ALL[nth])
    }

    pub fn name(self) -> &'static str {
        CADENCES[self as usize]
    }

    /// The ticks between two periods, at 125 ticks a second.
    pub fn period(self) -> Option<u64> {
        match self {
            Cadence::EveryTick => Some(1),
            Cadence::Hz25 => Some(5),
            Cadence::Hz5 => Some(25),
            Cadence::Hz1 => Some(125),
            Cadence::Minute => Some(7_500),
            Cadence::EventOnly => None,
        }
    }

    /// The most calls into which a system can divide the work of one period.
    pub fn calls(self) -> u32 {
        match self {
            Cadence::EveryTick | Cadence::EventOnly => 1,
            Cadence::Hz25 => 4,
            Cadence::Hz5 => 8,
            Cadence::Hz1 => 16,
            Cadence::Minute => 32,
        }
    }

    /// The most fuel of one call.
    pub fn fuel(self) -> u64 {
        match self {
            Cadence::EveryTick => 100_000,
            _ => MOST_FUEL_OF_CALL,
        }
    }
}

/// What a call has to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// The work of one period.
    Period,
    /// The campaign's clock went forward by this many seconds.
    Skip { seconds: u32 },
}

/// What a call did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Called {
    /// The fuel that it used.
    pub fuel: u64,
    /// Where the system wants to go on, or `None` when it is done. A call that failed changed
    /// nothing.
    pub more: Result<Option<Cursor>, String>,
}

/// The code of a system.
pub trait SystemHook: Send + Sync {
    /// One call, which may use `fuel`.
    fn run(&self, work: Work, cursor: Cursor, fuel: u64, cx: &mut ColdCx<'_>) -> Called;
}

/// The system of a mod.
#[derive(Clone)]
pub struct System {
    pub mod_index: u32,
    pub mod_id: String,
    pub cadence: Cadence,
    /// Whether it also runs while conversations have stopped the world.
    pub run_in_dialogue: bool,
    /// Whether it hears of time skips.
    pub on_time_advance: bool,
    pub hook: Arc<dyn SystemHook>,
}

/// What a system is in the middle of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Job {
    pub work: Work,
    /// Where the next call goes on.
    pub cursor: Cursor,
    /// The calls so far.
    pub calls: u32,
}

/// Where the system of one mod is. A save keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemState {
    pub mod_id: String,
    pub job: Option<Job>,
    /// The periods that began and are not done. The one of `job` counts.
    pub owed: u32,
    /// The tick in which the oldest of them began.
    pub since: u64,
    /// Where the next period goes on. It is not zero when the last one used up its calls.
    pub cursor: Cursor,
    /// The seconds of time skips that wait for the system.
    pub skipped_s: u32,
}

impl SystemState {
    /// Whether nothing of it has to be kept.
    pub fn is_blank(&self) -> bool {
        let blank = SystemState {
            mod_id: self.mod_id.clone(),
            since: self.since,
            ..SystemState::default()
        };
        *self == blank
    }
}

/// What the log says about the system of a mod. The simulation never reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemTally {
    /// The periods that began while the one before it still waited for its first or its next
    /// call.
    pub late: u64,
    /// The calls that failed. What they did was undone.
    pub faults: u64,
    pub last_fault: Option<String>,
    /// The most fuel that one call used.
    pub most_fuel: u64,
    /// The most calls that one period used.
    pub most_calls: u32,
}

/// Tells the systems that the campaign's clock went forward. Each of them hears it once, before
/// its next period. Two skips that come before that become one.
pub fn skip(systems: &[System], states: &mut Vec<SystemState>, seconds: u32) {
    for system in systems.iter().filter(|system| system.on_time_advance) {
        let at = place(states, &system.mod_id);
        let state = &mut states[at];
        state.skipped_s = state.skipped_s.saturating_add(seconds);
    }
}

/// The place of the mod's state. Adds one when there is none. The states are sorted by the
/// mods' ids.
fn place(states: &mut Vec<SystemState>, mod_id: &str) -> usize {
    match states.binary_search_by(|state| state.mod_id.as_str().cmp(mod_id)) {
        Ok(at) => at,
        Err(at) => {
            let state = SystemState {
                mod_id: mod_id.to_string(),
                ..SystemState::default()
            };
            states.insert(at, state);
            at
        }
    }
}

/// Runs the systems for one tick. `call` makes one call. `is_talk` says that conversations have
/// stopped the world. The calls of one tick use at most `MOST_FUEL_OF_TICK` together. A system
/// that has waited longest runs first, and one whose call does not fit any more waits for the
/// next tick.
pub fn turn(
    systems: &[System],
    states: &mut Vec<SystemState>,
    tallies: &mut Vec<(u32, SystemTally)>,
    now: (u64, bool),
    call: impl FnMut(&System, Work, Cursor, u64) -> Called,
) {
    calls_of_tick(systems, states, tallies, now, call);
    // A save has only the systems that go on with something.
    states.retain(|state| !state.is_blank());
}

fn calls_of_tick(
    systems: &[System],
    states: &mut Vec<SystemState>,
    tallies: &mut Vec<(u32, SystemTally)>,
    (tick, is_talk): (u64, bool),
    mut call: impl FnMut(&System, Work, Cursor, u64) -> Called,
) {
    let runs = |system: &System| system.run_in_dialogue || !is_talk;
    for system in systems.iter().filter(|system| runs(system)) {
        let Some(period) = system.cadence.period() else {
            continue;
        };
        if !(tick + u64::from(system.mod_index)).is_multiple_of(period) {
            continue;
        }
        let at = place(states, &system.mod_id);
        let state = &mut states[at];
        if state.owed == 0 {
            state.since = tick;
        } else {
            tally(tallies, system.mod_index).late += 1;
        }
        state.owed = state.owed.saturating_add(1);
    }
    let mut left = MOST_FUEL_OF_TICK;
    // How many calls each system still gets in this tick.
    let mut turns = vec![MOST_PERIODS_OF_TICK; systems.len()];
    loop {
        let mut waiting: Vec<(u64, usize, usize)> = Vec::new();
        for (nth, system) in systems.iter().enumerate() {
            if turns[nth] == 0 || !runs(system) {
                continue;
            }
            let Ok(at) = states.binary_search_by(|state| state.mod_id.cmp(&system.mod_id)) else {
                continue;
            };
            let state = &states[at];
            if state.job.is_some() || state.owed > 0 || state.skipped_s > 0 {
                waiting.push((state.since, nth, at));
            }
        }
        waiting.sort_unstable();
        if waiting.is_empty() {
            return;
        }
        for (_, nth, at) in waiting {
            let system = &systems[nth];
            let fuel = system.cadence.fuel();
            if fuel > left {
                return;
            }
            let state = &mut states[at];
            let mut job = state.job.take().unwrap_or_else(|| {
                let seconds = std::mem::take(&mut state.skipped_s);
                match seconds {
                    0 => Job {
                        work: Work::Period,
                        cursor: std::mem::take(&mut state.cursor),
                        calls: 0,
                    },
                    seconds => Job {
                        work: Work::Skip { seconds },
                        cursor: Cursor::default(),
                        calls: 0,
                    },
                }
            });
            let called = call(system, job.work, job.cursor, fuel);
            left = left.saturating_sub(called.fuel.saturating_add(FUEL_CALL));
            turns[nth] -= 1;
            job.calls += 1;
            let seen = tally(tallies, system.mod_index);
            seen.most_fuel = seen.most_fuel.max(called.fuel);
            if job.work == Work::Period {
                seen.most_calls = seen.most_calls.max(job.calls);
            }
            let most = match job.work {
                Work::Period => system.cadence.calls(),
                Work::Skip { .. } => MOST_CALLS_FOR_SKIP,
            };
            match called.more {
                Ok(Some(cursor)) if job.calls < most => {
                    // It goes on with the job on the next tick.
                    turns[nth] = 0;
                    state.job = Some(Job { cursor, ..job });
                    continue;
                }
                // The next period goes on there. After a skip there is no next one.
                Ok(Some(cursor)) if job.work == Work::Period => state.cursor = cursor,
                Ok(_) => {}
                Err(why) => {
                    let tally = tally(tallies, system.mod_index);
                    tally.faults += 1;
                    tally.last_fault = Some(why);
                }
            }
            if job.work == Work::Period {
                state.owed = state.owed.saturating_sub(1);
                state.since += system.cadence.period().unwrap_or(0);
            }
        }
    }
}

fn tally(tallies: &mut Vec<(u32, SystemTally)>, mod_index: u32) -> &mut SystemTally {
    let at = match tallies.binary_search_by_key(&mod_index, |(index, _)| *index) {
        Ok(at) => at,
        Err(at) => {
            tallies.insert(at, (mod_index, SystemTally::default()));
            at
        }
    };
    &mut tallies[at].1
}
