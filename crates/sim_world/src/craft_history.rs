//! Where the crafts of a cell were a moment ago.
//!
//! A player on another machine sees the other crafts a little late. The host
//! tests that player's shots against the places where the crafts were then
//! ([`CraftHistory`]). [`crate::History`] does the same for characters.

use std::collections::VecDeque;
use std::sync::Arc;

use bevy_ecs::prelude::Resource;
use sim_core::{Rebase, RigidXform, SimId};

use crate::craft::RigidState;

/// The crafts at the end of one tick.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Moment {
    pub tick: u64,
    pub time_ms: u64,
    /// By rising number.
    crafts: Vec<(SimId, RigidState)>,
}

impl Moment {
    pub fn craft(&self, id: SimId) -> Option<RigidState> {
        let at = self.crafts.binary_search_by_key(&id, |(id, _)| *id).ok()?;
        Some(self.crafts[at].1)
    }

    fn put(&mut self, id: SimId, body: RigidState) {
        match self.crafts.binary_search_by_key(&id, |(id, _)| *id) {
            Ok(at) => self.crafts[at].1 = body,
            Err(at) => self.crafts.insert(at, (id, body)),
        }
    }
}

/// The last moments of a cell, the oldest first. There are as many as the lag
/// allowance of the rulebook asks for. A cell without crafts has none.
#[derive(Debug, Clone, PartialEq, Default, Resource)]
pub struct CraftHistory {
    moments: VecDeque<Arc<Moment>>,
}

/// The past of one craft, on its way into another cell.
#[derive(Debug, Clone, PartialEq)]
pub struct CraftPast(Vec<(u64, u64, RigidState)>);

impl CraftHistory {
    /// Keeps the `crafts` of this tick, and forgets what is more than `keep_ms`
    /// old. One moment stays that is as old or older, so that every time in
    /// between has a moment on both sides.
    pub fn record(
        &mut self,
        (tick, time_ms): (u64, u64),
        keep_ms: u64,
        crafts: impl Iterator<Item = (SimId, RigidState)>,
    ) {
        let mut spare = Vec::new();
        while (self.moments.get(1)).is_some_and(|next| next.time_ms + keep_ms <= time_ms) {
            // The list of a moment that nobody else has is used again.
            if let Some(Ok(old)) = self.moments.pop_front().map(Arc::try_unwrap) {
                spare = old.crafts;
            }
        }
        // A tick without any time puts the crafts where the last one had them.
        if (self.moments.back()).is_some_and(|last| last.time_ms >= time_ms) {
            self.moments.pop_back();
        }
        spare.clear();
        spare.extend(crafts);
        if spare.is_empty() {
            self.moments.clear();
            return;
        }
        spare.sort_unstable_by_key(|(id, _)| *id);
        self.moments.push_back(Arc::new(Moment {
            tick,
            time_ms,
            crafts: spare,
        }));
    }

    /// Forgets everything.
    pub fn clear(&mut self) {
        self.moments.clear();
    }

    /// The time of the oldest moment.
    pub fn oldest_ms(&self) -> Option<u64> {
        Some(self.moments.front()?.time_ms)
    }

    /// Each tick that ended after `from_ms`, as the moments at its start and at
    /// its end.
    pub fn since(&self, from_ms: u64) -> impl Iterator<Item = [&Moment; 2]> {
        let moments = &self.moments;
        let first = moments.partition_point(|moment| moment.time_ms <= from_ms);
        (first.max(1)..moments.len()).map(|end| [&*moments[end - 1], &*moments[end]])
    }

    /// Where the craft `id` was at `time_ms`.
    pub fn craft(&self, id: SimId, time_ms: u64) -> Option<RigidState> {
        let next = (self.moments).partition_point(|moment| moment.time_ms < time_ms);
        let end = self.moments.get(next)?;
        let to = end.craft(id)?;
        if end.time_ms == time_ms {
            return Some(to);
        }
        let start = self.moments.get(next.checked_sub(1)?)?;
        let long = (end.time_ms - start.time_ms) as f64;
        let share = (time_ms - start.time_ms) as f64 / long;
        Some(start.craft(id)?.between(&to, share))
    }

    /// Takes the past of a craft that leaves the cell along `way`.
    pub fn take(&mut self, id: SimId, way: RigidXform) -> CraftPast {
        let mut past = Vec::new();
        for moment in &mut self.moments {
            let Ok(at) = moment.crafts.binary_search_by_key(&id, |(id, _)| *id) else {
                continue;
            };
            let (_, mut body) = Arc::make_mut(moment).crafts.remove(at);
            if body.reaches(way) {
                body.rebase(way);
                past.push((moment.tick, moment.time_ms, body));
            }
        }
        CraftPast(past)
    }

    /// Adds the past of a craft that came from another cell.
    pub fn put(&mut self, id: SimId, past: CraftPast) {
        for (tick, time_ms, body) in past.0 {
            let at = (self.moments).partition_point(|moment| moment.tick < tick);
            if self
                .moments
                .get(at)
                .is_none_or(|moment| moment.tick != tick)
            {
                let moment = Moment {
                    tick,
                    time_ms,
                    crafts: Vec::new(),
                };
                self.moments.insert(at, Arc::new(moment));
            }
            Arc::make_mut(&mut self.moments[at]).put(id, body);
        }
    }
}

impl Rebase for CraftHistory {
    fn rebase(&mut self, way: RigidXform) {
        for moment in &mut self.moments {
            // A craft that was where the new frame does not reach is no target
            // there any more.
            (Arc::make_mut(moment).crafts).retain_mut(|(_, body)| {
                let reaches = body.reaches(way);
                body.rebase(way);
                reaches
            });
        }
    }
}
