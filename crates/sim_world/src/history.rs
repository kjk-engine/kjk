//! Lag compensation pose history (`History`, `Fence`, `Stand`).

use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use collision::Body;
use sim_core::{Rebase, RigidXform, SimId};

use crate::combat::damage::FriendlyFire;
use crate::math::Vec3;
use crate::rebase::rebase_body;
use crate::saber::blades::Sweep;
use crate::world::Targets;

/// Ticks of poses kept at least (512 ms at 125 Hz). A longer lag allowance in the
/// rulebook keeps more ([`History::fit`]).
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

impl Rebase for Pose {
    fn rebase(&mut self, way: RigidXform) {
        if let Some(body) = &mut self.body {
            rebase_body(body, way);
        }
        self.fence.rebase(way);
    }
}

/// The poses of one character, in slots by tick modulo their number.
type Slots = Box<[Option<Pose>]>;

/// The slot of `tick` among `slots`.
fn slot_of(tick: u64, slots: usize) -> usize {
    (tick % slots as u64) as usize
}

/// `old` with `count` slots.
fn moved_into(old: &[Option<Pose>], count: usize) -> Slots {
    let mut slots: Slots = vec![None; count].into();
    for pose in old.iter().flatten() {
        let slot = &mut slots[slot_of(pose.tick, count)];
        if slot.is_none_or(|other| other.tick < pose.tick) {
            *slot = Some(*pose);
        }
    }
    slots
}

/// Rolling per-character pose and blade history for lag compensation.
#[derive(Resource, Default)]
pub struct History {
    /// The earliest tick a rewind may reach.
    first_tick: u64,
    /// How many ticks are kept beyond [`HISTORY`].
    more: usize,
    /// Each character's poses.
    poses: BTreeMap<SimId, Slots>,
}

/// Lag-compensation pose history ring extracted from one cell and rebased into
/// another cell's coordinate frame (`H10` / `S16`).
#[derive(Debug, Clone)]
pub struct RehomedHistory {
    slots: Slots,
}

/// What a tick writes over in a [`History`]: each character's pose in that
/// tick's slot.
#[derive(Debug, Clone)]
pub struct Undo {
    tick: u64,
    poses: Vec<(SimId, Option<Pose>)>,
}

impl Rebase for History {
    fn rebase(&mut self, way: RigidXform) {
        for slots in self.poses.values_mut() {
            slots.rebase(way);
        }
    }
}

impl History {
    /// How many ticks are kept.
    fn len(&self) -> usize {
        HISTORY + self.more
    }

    /// Keeps enough ticks of `msec` for the lag allowance of `book`. It never
    /// keeps fewer than before.
    pub fn fit(&mut self, msec: u32, book: &rules::RuleBook) {
        // The tick that a rewind starts from needs a slot too.
        let ticks = book.sabers.lag.rewind_ms / u64::from(msec.max(1)) + 1;
        let more = (ticks as usize).saturating_sub(HISTORY);
        if more <= self.more {
            return;
        }
        self.more = more;
        let count = self.len();
        for slots in self.poses.values_mut() {
            *slots = moved_into(slots, count);
        }
    }

    /// What `tick` will write over.
    pub fn before(&self, tick: u64) -> Undo {
        let slot = slot_of(tick, self.len());
        Undo {
            tick,
            poses: (self.poses.iter())
                .map(|(id, slots)| (*id, slots[slot]))
                .collect(),
        }
    }

    /// Puts back what a tick wrote over. A character that the tick brought in
    /// goes. None can be missing, because a tick keeps the poses of those who
    /// left. Only a crossing ([`Self::take_and_rebase`]) and a restore remove
    /// poses, and neither happens between [`Self::before`] and here.
    pub fn undo(&mut self, undo: Undo) {
        let Undo { tick, poses } = undo;
        let count = self.len();
        let slot = slot_of(tick, count);
        let kept: BTreeMap<_, _> = poses.into_iter().collect();
        self.poses.retain(|id, slots| match kept.get(id) {
            Some(pose) => {
                if slots[slot].is_some_and(|now| now.tick == tick) {
                    slots[slot] = None;
                }
                if let Some(old) = *pose {
                    let old_slot = &mut slots[slot_of(old.tick, count)];
                    if old_slot.is_none_or(|other| other.tick < old.tick) {
                        *old_slot = Some(old);
                    }
                }
                true
            }
            None => false,
        });
        debug_assert_eq!(self.poses.len(), kept.len(), "a tick removed poses");
    }

    /// Creates an empty history whose earliest rewind tick is `first_tick`.
    #[inline]
    pub fn new(first_tick: u64) -> History {
        History {
            first_tick,
            more: 0,
            poses: BTreeMap::new(),
        }
    }

    /// Removes `id`'s lag-compensation pose history from this cell and
    /// rebases every recorded `Body`, blade `Sweep`, and `Stand` origin by
    /// `xform` (`src -> dst`) so cross-seam lag rewinds hit identically to a
    /// single cell (`H10` / `S16`).
    pub fn take_and_rebase(&mut self, id: SimId, xform: RigidXform) -> Option<RehomedHistory> {
        let mut slots = self.poses.remove(&id)?;
        slots.rebase(xform);
        Some(RehomedHistory { slots })
    }

    /// Inserts a rebased [`RehomedHistory`] ring into the destination cell.
    pub fn insert_rehomed(&mut self, id: SimId, rehomed: RehomedHistory) {
        let slots = if rehomed.slots.len() == self.len() {
            rehomed.slots
        } else {
            moved_into(&rehomed.slots, self.len())
        };
        self.poses.insert(id, slots);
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
        let slot_idx = slot_of(tick, self.len());
        self.poses.retain(|_, slots| slots[slot_idx].is_some());
    }

    fn slot(&mut self, tick: u64, id: SimId) -> &mut Pose {
        let count = self.len();
        let slots = (self.poses.entry(id)).or_insert_with(|| vec![None; count].into());
        let slot = &mut slots[slot_of(tick, count)];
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
        self.poses.get(&id)?[slot_of(tick, self.len())]
            .as_ref()
            .filter(|pose| pose.tick == tick)
    }

    /// The body of `id` at `tick`, if it was there and alive.
    #[inline]
    pub fn body_at(&self, tick: u64, id: SimId) -> Option<Body> {
        self.at(tick, id)?.body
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
