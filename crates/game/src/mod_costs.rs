//! What the code of the mods costs a running game. The console command `mods costs` shows it,
//! a dump has it as `mods`, and the log names a mod that lost events or whose code failed.

use std::collections::BTreeMap;

use net::session::server::ModTraffic;
use sim::events::{MOST_CHANGED_BYTES_PER_SECOND, ModCost};

/// How often a running game looks at the costs.
pub(crate) const LOOKS_S: f64 = 10.0;

/// What the mods had used at one tick.
#[derive(Debug, Clone, Default)]
pub(crate) struct Look {
    pub(crate) tick: u64,
    pub(crate) mods: Vec<ModCost>,
    /// The bytes that went to other computers since the session began.
    pub(crate) sent: BTreeMap<u32, u64>,
}

impl Look {
    pub(crate) fn new(tick: u64, mods: Vec<ModCost>, traffic: &ModTraffic) -> Look {
        let sent = mods.iter().map(|cost| {
            let state = traffic.state.get(&cost.mod_id).copied().unwrap_or(0);
            let index = u16::try_from(cost.mod_index).ok();
            let notices = index.and_then(|index| traffic.notices.get(&index));
            (cost.mod_index, state + notices.copied().unwrap_or(0))
        });
        let sent = sent.collect();
        Look { tick, mods, sent }
    }

    fn of(&self, mod_index: u32) -> Option<&ModCost> {
        self.mods.iter().find(|cost| cost.mod_index == mod_index)
    }
}

/// The last two looks at the costs. What a mod costs per tick is measured between the older
/// one and now, so it covers at least `LOOKS_S` seconds in a game that runs for longer.
#[derive(Debug, Default)]
pub(crate) struct Watch {
    older: Look,
    newer: Look,
}

/// What one mod costs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub(crate) id: String,
    /// Milliseconds and units of fuel in a tick, on average.
    pub(crate) ms: f64,
    pub(crate) fuel: f64,
    /// Bytes for the other players in a second, all of them together.
    pub(crate) sent: f64,
    /// Calls, events and failures since the world was made.
    pub(crate) calls: u64,
    pub(crate) received: u64,
    pub(crate) dropped: u64,
    pub(crate) faults: u64,
    pub(crate) last_fault: Option<String>,
    /// The periods of the mod's system that began too late, and the most fuel that one of its
    /// calls used.
    pub(crate) late: u64,
    pub(crate) most_fuel: u64,
    /// How often the mod was not asked about a vehicle because there was no time: turns of parts
    /// and of AI pilots, hits, looks of sensors, and ships in a large battle.
    pub(crate) missed: u64,
    /// The same for the characters that have one of its components, once for each character and
    /// tick.
    pub(crate) missed_characters: u64,
    /// The most bytes of synced components that the mod changed in one second, and the components
    /// that changed in every tick.
    pub(crate) most_synced: u64,
    pub(crate) every_tick: Vec<String>,
    /// The functions that used more than half of what one call may use, each as a sentence.
    pub(crate) heavy: Vec<String>,
}

/// What the last failed call of a mod said.
fn last_fault(cost: &ModCost) -> Option<&String> {
    let of_events = cost.events.last_fault.as_ref();
    let of_system = cost.system.last_fault.as_ref();
    of_events
        .or(of_system)
        .or(cost.vehicles.last_fault.as_ref())
        .or(cost.characters.last_fault.as_ref())
}

impl Watch {
    /// Keeps `now` and returns what the log should say about the time since the last look.
    pub(crate) fn look(&mut self, now: Look) -> Vec<String> {
        // Another world counts from the beginning.
        if now.tick < self.newer.tick {
            *self = Watch::default();
        }
        let mut said = Vec::new();
        for cost in &now.mods {
            let before = self.newer.of(cost.mod_index);
            let (dropped, faults) =
                before.map_or((0, 0), |old| (old.events.dropped, old.cost.faults));
            let id = &cost.mod_id;
            let dropped = cost.events.dropped.saturating_sub(dropped);
            if dropped > 0 {
                said.push(format!(
                    "The mod \"{id}\" lost {dropped} events, because it or all mods together \
                     received too many in one tick."
                ));
            }
            let faults = cost.cost.faults.saturating_sub(faults);
            if faults > 0 {
                let last = last_fault(cost);
                let last = last.map(|text| format!(" The last failed call said: {text}"));
                said.push(format!(
                    "The code of the mod \"{id}\" failed {faults} times. What a failed call did \
                     was undone.{}",
                    last.unwrap_or_else(String::new)
                ));
            }
            let late = before.map_or(0, |old| old.system.late);
            let late = cost.system.late.saturating_sub(late);
            if late > 0 {
                said.push(format!(
                    "The system of the mod \"{id}\" was late {late} times. It had not finished \
                     when it should have run again. No call of it is lost."
                ));
            }
            let missed = before.map_or(0, |old| old.vehicles.missed);
            let missed = cost.vehicles.missed.saturating_sub(missed);
            if missed > 0 {
                said.push(format!(
                    "The mod \"{id}\" was not asked about its vehicles {missed} times, because \
                     there was too much to do in one tick. Parts and AI pilots wait for their \
                     next turn. For hits, sensors and large battles the game went on without it."
                ));
            }
            let missed = before.map_or(0, |old| old.characters.missed);
            let missed = cost.characters.missed.saturating_sub(missed);
            if missed > 0 {
                said.push(format!(
                    "The mod \"{id}\" had no turn for its characters {missed} times, because there \
                     was too much to do in one tick."
                ));
            }
            let over = before.map_or(0, |old| old.synced.over);
            let over = cost.synced.over.saturating_sub(over);
            if over > 0 {
                said.push(format!(
                    "The mod \"{id}\" changed more than {MOST_CHANGED_BYTES_PER_SECOND} bytes of \
                     its synced components in {over} of the last seconds. The most in one second \
                     were {} bytes. The game sends all of them to every player.",
                    cost.synced.most
                ));
            }
            let known =
                |name: &String| before.is_some_and(|old| old.synced.every_tick.contains(name));
            for name in cost.synced.every_tick.iter().filter(|name| !known(name)) {
                said.push(format!(
                    "The synced component \"{name}\" of the mod \"{id}\" changes in every tick, so \
                     the game sends it to every player again and again."
                ));
            }
            let is_new =
                |function: &str| before.is_none_or(|old| !old.heavy.contains_key(function));
            let heavy = cost.heavy.keys().zip(cost.heavy_calls());
            let new = heavy.filter(|(function, _)| is_new(function));
            said.extend(new.map(|(_, text)| format!("The mod \"{id}\": {text}.")));
        }
        self.older = std::mem::replace(&mut self.newer, now);
        said
    }

    /// The costs of each mod at `now`, in the order in which the mods run.
    pub(crate) fn costs(&self, now: &Look, hz: u32) -> Vec<Line> {
        let from = if now.tick < self.older.tick {
            &Look::default()
        } else {
            &self.older
        };
        let ticks = now.tick.saturating_sub(from.tick).max(1) as f64;
        let lines = now.mods.iter().map(|cost| {
            let before = from.of(cost.mod_index);
            let used = cost
                .cost
                .since(before.map(|old| old.cost).unwrap_or_else(Default::default));
            let sent = |look: &Look| look.sent.get(&cost.mod_index).copied().unwrap_or(0);
            Line {
                id: cost.mod_id.clone(),
                ms: used.nanos as f64 / 1.0e6 / ticks,
                fuel: used.fuel as f64 / ticks,
                sent: sent(now).saturating_sub(sent(from)) as f64 * f64::from(hz) / ticks,
                calls: cost.cost.calls,
                received: cost.events.received,
                dropped: cost.events.dropped,
                faults: cost.cost.faults,
                last_fault: last_fault(cost).cloned(),
                late: cost.system.late,
                most_fuel: cost.system.most_fuel,
                missed: cost.vehicles.missed,
                missed_characters: cost.characters.missed,
                most_synced: cost.synced.most,
                every_tick: cost.synced.every_tick.iter().cloned().collect(),
                heavy: cost.heavy_calls(),
            }
        });
        lines.collect()
    }
}

/// What the console says of `lines`.
pub(crate) fn told(lines: &[Line]) -> Vec<String> {
    if lines.is_empty() {
        return vec!["No mod with code of its own is running.".into()];
    }
    let mut said =
        vec!["Average costs of the last seconds, and counts since the game was loaded:".into()];
    for line in lines {
        said.push(format!(
            "{}: {:.4} ms per tick, {:.0} fuel per tick, {:.0} bytes per second to other players, \
             {} calls, {} events, {} lost events, {} failed calls",
            line.id,
            line.ms,
            line.fuel,
            line.sent,
            line.calls,
            line.received,
            line.dropped,
            line.faults
        ));
        if line.most_fuel > 0 {
            said.push(format!(
                "  Its system was late {} times. The most fuel of one call was {} of {}",
                line.late,
                line.most_fuel,
                mod_abi::campaign::SYSTEM_FUEL
            ));
        }
        if line.missed > 0 {
            said.push(format!(
                "  It was not asked about its vehicles {} times, because there was too much to do in one tick",
                line.missed
            ));
        }
        if line.missed_characters > 0 {
            said.push(format!(
                "  It had no turn for its characters {} times, because there was too much to do in one tick",
                line.missed_characters
            ));
        }
        if line.most_synced > MOST_CHANGED_BYTES_PER_SECOND / 2 {
            said.push(format!(
                "  It changed up to {} bytes of its synced components in one second. It should stay below {MOST_CHANGED_BYTES_PER_SECOND}",
                line.most_synced
            ));
        }
        if !line.every_tick.is_empty() {
            said.push(format!(
                "  These synced components change in every tick: {}",
                line.every_tick.join(", ")
            ));
        }
        let heavy = line.heavy.iter();
        said.extend(heavy.map(|text| format!("  In its code, {text}")));
        if let Some(fault) = &line.last_fault {
            said.push(format!("  The last failed call said: {fault}"));
        }
    }
    let all: f64 = lines.iter().map(|line| line.ms).sum();
    said.push(format!("All mods together: {all:.4} ms per tick"));
    said
}

/// The costs for a dump.
pub(crate) fn facts(lines: &[Line]) -> serde_json::Value {
    let mods = lines.iter().map(|line| {
        serde_json::json!({
            "id": line.id,
            "ms_per_tick": line.ms,
            "fuel_per_tick": line.fuel,
            "sent_bytes_per_second": line.sent,
            "calls": line.calls,
            "events_received": line.received,
            "events_dropped": line.dropped,
            "faults": line.faults,
            "last_fault": line.last_fault,
            "late_periods": line.late,
            "missed": line.missed,
            "most_fuel_of_a_call": line.most_fuel,
            "most_synced_bytes_in_a_second": line.most_synced,
            "synced_every_tick": line.every_tick,
            "calls_above_half_of_a_limit": line.heavy,
        })
    });
    mods.collect()
}
