//! Lag compensation pose and blade history shared below `sim`.

use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use collision::Body;
use sim_core::SimId;

use crate::combat::damage::FriendlyFire;
use crate::math::Vec3;
use crate::saber::blades::Sweep;
use crate::world::Targets;

/// Ticks of poses kept (512 ms at 125 Hz).
pub const HISTORY: usize = 64;

/// Maximum rewind duration in milliseconds.
pub const REWIND_MS: u64 = ::rules::sabers::lag::REWIND_MS;

/// A character's blades and guard at the end of a tick's blades step.
#[derive(Debug, Clone, Copy)]
pub struct Fence {
    pub blades: [Option<Sweep>; 2],
    pub solid: bool,
    pub guard: Option<Stand>,
}

/// A guard ready to block: its defence level against blades, origin, and yaw.
#[derive(Debug, Clone, Copy)]
pub struct Stand {
    pub level: u8,
    pub origin: Vec3,
    pub yaw: f32,
}

#[derive(Debug, Clone, Copy)]
struct Pose {
    tick: u64,
    body: Option<Body>,
    party: bool,
    fence: Option<Fence>,
}

/// Authority lag-compensation pose and fence ring buffer.
#[derive(Resource, Default)]
pub struct History {
    first_tick: u64,
    poses: BTreeMap<SimId, [Option<Pose>; HISTORY]>,
}

impl History {
    /// Creates a new history seeded at `first_tick` with initial character bodies.
    pub fn from_entries(
        first_tick: u64,
        entries: impl IntoIterator<Item = (SimId, Option<Body>, bool)>,
    ) -> History {
        let mut history = History {
            first_tick,
            poses: BTreeMap::new(),
        };
        for (id, body, party) in entries {
            history.record(first_tick, id, body, party);
        }
        history
    }

    /// Resets `self` in place to match [`History::from_entries`] while reusing
    /// existing `BTreeMap` slots.
    pub fn reset_entries(
        &mut self,
        first_tick: u64,
        entries: impl IntoIterator<Item = (SimId, Option<Body>, bool)>,
    ) {
        self.first_tick = first_tick;
        for slots in self.poses.values_mut() {
            slots.fill(None);
        }
        for (id, body, party) in entries {
            self.record(first_tick, id, body, party);
        }
        let slot_idx = (first_tick % HISTORY as u64) as usize;
        self.poses.retain(|_, slots| slots[slot_idx].is_some());
    }

    fn slot(&mut self, tick: u64, id: SimId) -> &mut Pose {
        let slots = self.poses.entry(id).or_insert([None; HISTORY]);
        let slot = &mut slots[(tick % HISTORY as u64) as usize];
        if slot.is_none_or(|pose| pose.tick != tick) {
            *slot = Some(Pose {
                tick,
                body: None,
                party: false,
                fence: None,
            });
        }
        slot.as_mut().expect("just filled")
    }

    /// Records `id`'s body and party flag at `tick`.
    #[inline]
    pub fn record(&mut self, tick: u64, id: SimId, body: Option<Body>, party: bool) {
        let pose = self.slot(tick, id);
        pose.body = body;
        pose.party = party;
    }

    /// Records `id`'s blade fence at `tick`.
    #[inline]
    pub fn fence(&mut self, tick: u64, id: SimId, fence: Fence) {
        self.slot(tick, id).fence = Some(fence);
    }

    fn at(&self, tick: u64, id: SimId) -> Option<&Pose> {
        self.poses.get(&id)?[(tick % HISTORY as u64) as usize]
            .as_ref()
            .filter(|pose| pose.tick == tick)
    }

    /// Returns `id`'s blade fence at `tick`, if recorded.
    #[inline]
    pub fn fence_at(&self, tick: u64, id: SimId) -> Option<&Fence> {
        self.at(tick, id)?.fence.as_ref()
    }

    /// Computes the rewound tick seen by a player with `lag_ms` view lag.
    #[inline]
    pub fn view_tick(
        &self,
        now: u64,
        lag_ms: u16,
        msec: u32,
        book: &::rules::RuleBook,
    ) -> Option<u64> {
        let back = u64::from(lag_ms).min(book.sabers.lag.rewind_ms) / u64::from(msec.max(1));
        let view = now.saturating_sub(back).max(self.first_tick);
        (view < now).then_some(view)
    }

    /// Builds [`Targets`] from everyone's recorded bodies at `tick`.
    pub fn targets_at(&self, tick: u64, friendly_fire: FriendlyFire) -> Targets {
        Targets::of_bodies(
            friendly_fire,
            self.poses
                .keys()
                .filter_map(|id| self.at(tick, *id).map(|pose| (*id, pose.body, pose.party))),
        )
    }
}
