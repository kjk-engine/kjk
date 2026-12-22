//! Lag compensation pose history (`History`, `Fence`, `Stand`).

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
/// Maximum rewind window in milliseconds.
pub const REWIND_MS: u64 = rules::sabers::lag::REWIND_MS;

/// A character's blades and guard at the end of a tick's blades step.
#[derive(Debug, Clone, Copy)]
pub struct Fence {
    /// Each blade's place that tick, with its place a tick before.
    pub blades: [Option<Sweep>; 2],
    /// Whether its blades stopped others' (`Step::solid`).
    pub solid: bool,
    /// Its block by state against blades except for the arc, if it could block
    /// then.
    pub guard: Option<Stand>,
}

/// A guard ready to block: its defence level against blades, and where it
/// stood and looked (the arc's centre).
#[derive(Debug, Clone, Copy)]
pub struct Stand {
    pub level: u8,
    pub origin: Vec3,
    pub yaw: f32,
}

/// A character at a tick: its body if it was alive, whether it was in the
/// party (for shots that pass through the party), and its fence.
#[derive(Debug, Clone, Copy)]
struct Pose {
    tick: u64,
    body: Option<Body>,
    party: bool,
    fence: Option<Fence>,
}

/// Rolling per-character pose and blade history for lag compensation.
#[derive(Resource, Default)]
pub struct History {
    /// The earliest tick a rewind may reach.
    first_tick: u64,
    /// Each character's poses, in slots by tick modulo `HISTORY`.
    poses: BTreeMap<SimId, [Option<Pose>; HISTORY]>,
}

/// Lag-compensation pose history ring extracted from one cell and rebased into
/// another cell's coordinate frame (`H10` / `S16`).
#[derive(Debug, Clone)]
pub struct RehomedHistory {
    slots: [Option<Pose>; HISTORY],
}

/// What a tick writes over in a [`History`]: each character's pose in that
/// tick's slot.
#[derive(Debug, Clone)]
pub struct Undo {
    slot: usize,
    poses: Vec<(SimId, Option<Pose>)>,
}

impl History {
    /// What `tick` will write over.
    pub fn before(&self, tick: u64) -> Undo {
        let slot = (tick % HISTORY as u64) as usize;
        Undo {
            slot,
            poses: (self.poses.iter())
                .map(|(id, slots)| (*id, slots[slot]))
                .collect(),
        }
    }

    /// Puts back what a tick wrote over. A character that the tick brought in
    /// goes.
    pub fn undo(&mut self, undo: Undo) {
        let Undo { slot, poses } = undo;
        let kept: BTreeMap<_, _> = poses.into_iter().collect();
        self.poses.retain(|id, slots| match kept.get(id) {
            Some(pose) => {
                slots[slot] = *pose;
                true
            }
            None => false,
        });
    }

    /// Creates an empty history whose earliest rewind tick is `first_tick`.
    #[inline]
    pub fn new(first_tick: u64) -> History {
        History {
            first_tick,
            poses: BTreeMap::new(),
        }
    }

    /// Removes `id`'s 64-tick lag-compensation pose history from this cell and
    /// rebases every recorded `Body`, blade `Sweep`, and `Stand` origin by
    /// `xform` (`src -> dst`) so cross-seam lag rewinds hit identically to a
    /// single cell (`H10` / `S16`).
    pub fn take_and_rebase(
        &mut self,
        id: SimId,
        xform: sim_core::RigidXform,
    ) -> Option<RehomedHistory> {
        let mut slots = self.poses.remove(&id)?;
        for slot in slots.iter_mut().flatten() {
            if let Some(body) = &mut slot.body {
                body.min = xform.apply_metres(body.min);
                body.max = xform.apply_metres(body.max);
            }
            if let Some(fence) = &mut slot.fence {
                for sweep in fence.blades.iter_mut().flatten() {
                    sweep.now.muzzle = xform.apply_metres(sweep.now.muzzle);
                    sweep.now.tip = xform.apply_metres(sweep.now.tip);
                    if let Some(before) = &mut sweep.before {
                        before.muzzle = xform.apply_metres(before.muzzle);
                    }
                }
                if let Some(guard) = &mut fence.guard {
                    guard.origin = xform.apply_units(guard.origin);
                }
            }
        }
        Some(RehomedHistory { slots })
    }

    /// Inserts a rebased [`RehomedHistory`] ring into the destination cell.
    pub fn insert_rehomed(&mut self, id: SimId, rehomed: RehomedHistory) {
        self.poses.insert(id, rehomed.slots);
    }

    /// Clears all stored pose slots in place and sets `first_tick`, reusing
    /// existing `BTreeMap` entries.
    #[inline]
    pub fn clear_for(&mut self, first_tick: u64) {
        self.first_tick = first_tick;
        for slots in self.poses.values_mut() {
            slots.fill(None);
        }
    }

    /// Drops any entity whose slot at `tick` is empty.
    #[inline]
    pub fn prune_to_slot(&mut self, tick: u64) {
        let slot_idx = (tick % HISTORY as u64) as usize;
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

    /// Records `id`'s body and party membership at `tick`.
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

    #[inline]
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

    /// Returns the tick seen `lag_ms` behind `now`, bounded by
    /// `book.sabers.lag.rewind_ms` and `first_tick`, or `None` when no rewind
    /// applies.
    #[inline]
    pub fn view_tick(
        &self,
        now: u64,
        lag_ms: u16,
        msec: u32,
        book: &rules::RuleBook,
    ) -> Option<u64> {
        let back = u64::from(lag_ms).min(book.sabers.lag.rewind_ms) / u64::from(msec.max(1));
        let view = now.saturating_sub(back).max(self.first_tick);
        (view < now).then_some(view)
    }

    /// Reconstructs [`Targets`] as they stood at `tick`.
    #[inline]
    pub fn targets_at(&self, tick: u64, friendly_fire: FriendlyFire) -> Targets {
        Targets::of_bodies(
            friendly_fire,
            self.poses
                .keys()
                .filter_map(|id| self.at(tick, *id).map(|pose| (*id, pose.body, pose.party))),
        )
    }
}
