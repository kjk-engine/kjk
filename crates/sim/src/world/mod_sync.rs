//! Counts how much the mods change in their synced components
//! (`crate::events::MOST_CHANGED_BYTES_PER_SECOND`).
//!
//! A row that stays the same costs almost nothing on the way to the other players. A row that
//! changes in every tick is sent again and again. The count is for the log, the view of the mods'
//! costs and `kjk mod check`, so it changes nothing in the world.

use std::collections::BTreeMap;

use bevy_ecs::prelude::{Res, ResMut, Resource};
use sim_core::SimId;

use super::Clock;
use crate::components::ModComponentTables;
use crate::events::{MOST_CHANGED_BYTES_PER_SECOND, SyncTally};

/// How long a row has to change in every tick before the mod is named for it.
const EVERY_TICK_MS: u64 = 1_000;

/// A row that changed in every tick since `since_ms`.
#[derive(Debug, Clone, Copy)]
struct Run {
    row: (usize, SimId),
    since_ms: u64,
}

/// What each mod changed, by the number of the mod. It is in no snapshot and in no save.
#[derive(Resource, Debug, Clone, Default)]
pub struct SyncTallies {
    pub mods: BTreeMap<u32, SyncTally>,
    /// The second of the game that is counted now, and the changed bytes of each mod in it.
    second: u64,
    bytes: BTreeMap<u32, u64>,
    /// Sorted by the row.
    runs: Vec<Run>,
    /// Lists that are used again in each tick.
    changed: Vec<(usize, SimId)>,
    next: Vec<Run>,
}

impl SyncTallies {
    fn close_second(&mut self) {
        for (of, bytes) in &mut self.bytes {
            let bytes = std::mem::take(bytes);
            if bytes == 0 {
                continue;
            }
            let tally = self.mods.entry(*of).or_default();
            tally.most = tally.most.max(bytes);
            tally.over += u64::from(bytes > MOST_CHANGED_BYTES_PER_SECOND);
        }
    }
}

/// Counts the rows that changed in this tick. It runs last, and only on the authority.
pub(super) fn count(
    clock: Res<Clock>,
    mut tables: ResMut<ModComponentTables>,
    mut tallies: ResMut<SyncTallies>,
) {
    if tables.descriptors().is_empty() {
        return;
    }
    let tallies = &mut *tallies;
    tables.take_changed(&mut tallies.changed);
    if clock.msec == 0 {
        return;
    }
    let second = clock.time_ms / 1_000;
    if second != tallies.second {
        tallies.close_second();
        tallies.second = second;
    }
    tallies.changed.sort_unstable();
    tallies.changed.dedup();
    tallies.next.clear();
    for row in &tallies.changed {
        let (table, who) = *row;
        let Some(of) = tables.descriptors().get(table) else {
            continue;
        };
        let bytes = tables.get(table, who).map_or(0, <[u8]>::len);
        *tallies.bytes.entry(of.mod_index).or_default() += bytes as u64;
        let before = tallies.runs.binary_search_by_key(row, |run| run.row);
        let since_ms = before.map_or(clock.time_ms, |nth| tallies.runs[nth].since_ms);
        if clock.time_ms.saturating_sub(since_ms) >= EVERY_TICK_MS {
            let named = &mut tallies.mods.entry(of.mod_index).or_default().every_tick;
            if !named.contains(&of.component_id) {
                named.insert(of.component_id.clone());
            }
        }
        let row = *row;
        tallies.next.push(Run { row, since_ms });
    }
    std::mem::swap(&mut tallies.runs, &mut tallies.next);
}
