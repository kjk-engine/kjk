//! Multi-cell client presentation model (`PR 4.3a` / `B7` / `M4-9` / `M4-10`).
//!
//! `PresentedUniverse` holds per-cell bounded snapshot histories (`BTreeMap<CellId, PresentedCellHistory>`),
//! exact Seam 2 [`sim::CellFrame`]s, the primary [`sim::CellId`], and a monotonic
//! `cell_rev` decoupled from [`crate::sim_host::SceneSwap::generation`].
//!
//! Key guarantees:
//! - **Primary-cell adapter (`B7`):** `project_primary()` projects the primary
//!   cell into [`crate::sim_host::PresentedSnapshot`] so all existing readers
//!   keep working untouched while multi-cell systems opt into `PresentedUniverse`.
//! - **Cross-cell entity interpolation (`B7` / `M4-9`):** when an entity (`SimId`)
//!   crossed from `cell_a` to `cell_b` between bracketed ticks `T0` and `T1`, BOTH
//!   endpoints are converted into the observer's target cell frame via exact
//!   `sim::frame_xform` BEFORE linear interpolation — guaranteeing 0.0
//!   snap/teleport on portal crossings!
//! - **Moved origins:** when the origin of a cell moved between two ticks
//!   (`sim::Universe::rebase_frame`), the older snapshots of the cell and the
//!   [`RenderOrigin`] move the same way, so nothing on the screen jumps.
//! - **Seamless primary-cell promotion (`M4-9` / `M4-10`):** `promote_primary()`
//!   updates `RenderOrigin::enter_frame`, `SceneSwap::level`, and increments ONLY
//!   `SceneSwap::cell_rev` (NEVER `SceneSwap::generation`), preserving Action/JA
//!   camera rig, lock-on, trails, severing, ragdolls, and Classic RTwP HUD state!

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use bevy::prelude::Resource;
use collision::UNIT;
use sim::{
    CellFrame, CellId, FramePos, Level, Presented, Rebase, RigidXform, SimId, Snapshot,
    UniverseStep, frame_xform,
};

use crate::active_scenes::RenderOrigin;
use crate::sim_host::SceneSwap;
use crate::view_clock::ViewClock;

/// Maximum per-cell snapshot history retained for smooth view-clock bracketing.
pub const MAX_CELL_HISTORY: usize = 64;

/// Combined active-cell static collision & door-state map (`PR 4.3a` / `M4-9` / `M4-10`).
///
/// Consumed by multi-cell-aware presentation systems (`lock_on`, `view_mods`,
/// `Cast::ragdolls`) so LOS, world picking, and tumbling ragdolls work cleanly
/// across active cell seams!
#[derive(Resource, Default, Clone)]
pub struct ActiveLevels {
    cells: BTreeMap<CellId, (Arc<Level>, Vec<u8>)>,
    frames: BTreeMap<CellId, CellFrame>,
}

impl ActiveLevels {
    pub fn insert(&mut self, cell_id: CellId, frame: CellFrame, level: Arc<Level>, doors: Vec<u8>) {
        self.frames.insert(cell_id, frame);
        self.cells.insert(cell_id, (level, doors));
    }

    pub fn remove(&mut self, cell_id: CellId) {
        self.cells.remove(&cell_id);
        self.frames.remove(&cell_id);
    }

    pub fn get(&self, cell_id: CellId) -> Option<&(Arc<Level>, Vec<u8>)> {
        self.cells.get(&cell_id)
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (CellId, &(Arc<Level>, Vec<u8>))> {
        self.cells.iter().map(|(&k, v)| (k, v))
    }

    /// Queries floor collision height across ALL active cells for a point given in
    /// `observer_cell`'s local metres (used by multi-cell ragdolls & ground checks — `M4-9`).
    pub fn floor_height_m(&self, observer_cell: CellId, pos_m: [f32; 3]) -> Option<f32> {
        let mut best: Option<f32> = None;
        for (&cid, (level, doors)) in &self.cells {
            let Some(xform) = frame_xform(&self.frames, observer_cell, cid) else {
                continue;
            };
            let local_m = xform.apply_metres(pos_m);
            let start = [local_m[0], local_m[1], local_m[2] + 0.5];
            let end = [local_m[0], local_m[1], local_m[2] - 4.0];
            let door_slice = (!doors.is_empty()).then_some(doors.as_slice());
            let tr = level.line(door_slice, start, end);
            if !tr.start_solid && tr.fraction < 1.0 {
                let inv = xform.inverse();
                let hit_obs = inv.apply_metres(tr.end);
                best = Some(match best {
                    Some(prev) => prev.max(hit_obs[2]),
                    None => hit_obs[2],
                });
            }
        }
        best
    }

    /// Multi-cell line-of-sight query between `from_m` in `from_cell` and `to_m` in `to_cell`
    /// (used by Action/JA `lock_on` and Classic RTwP `view_mods` — `M4-9`/`M4-10`).
    pub fn has_los_between(
        &self,
        from_cell: CellId,
        from_m: [f32; 3],
        to_cell: CellId,
        to_m: [f32; 3],
    ) -> bool {
        if from_cell == to_cell {
            let Some((level, doors)) = self.cells.get(&from_cell) else {
                return false;
            };
            let door_slice = (!doors.is_empty()).then_some(doors.as_slice());
            let tr = level.line(door_slice, from_m, to_m);
            return !tr.start_solid && tr.fraction >= 1.0;
        }
        let (Some((lvl_a, doors_a)), Some((lvl_b, doors_b))) =
            (self.cells.get(&from_cell), self.cells.get(&to_cell))
        else {
            return false;
        };
        let Some(a_to_b) = frame_xform(&self.frames, from_cell, to_cell) else {
            return false;
        };
        let b_to_a = a_to_b.inverse();
        let to_in_a = b_to_a.apply_metres(to_m);
        let mid_a = [
            0.5 * (from_m[0] + to_in_a[0]),
            0.5 * (from_m[1] + to_in_a[1]),
            0.5 * (from_m[2] + to_in_a[2]),
        ];
        let da = (!doors_a.is_empty()).then_some(doors_a.as_slice());
        let tr_a = lvl_a.line(da, from_m, mid_a);
        if tr_a.start_solid || tr_a.fraction < 1.0 {
            return false;
        }
        let mid_b = a_to_b.apply_metres(mid_a);
        let db = (!doors_b.is_empty()).then_some(doors_b.as_slice());
        let tr_b = lvl_b.line(db, mid_b, to_m);
        !tr_b.start_solid && tr_b.fraction >= 1.0
    }
}

/// Moves the snapshots that a view keeps along `way`, because the origin of their cell moved.
pub(crate) fn follow_origin<'a>(
    kept: impl IntoIterator<Item = &'a mut Arc<Snapshot>>,
    way: RigidXform,
) {
    for snapshot in kept {
        Arc::make_mut(snapshot).rebase(way);
    }
}

/// Per-cell bounded snapshot history owned by [`PresentedUniverse`].
#[derive(Clone)]
pub struct PresentedCellHistory {
    pub frame: CellFrame,
    pub snapshots: VecDeque<Arc<Snapshot>>,
}

impl Default for PresentedCellHistory {
    fn default() -> Self {
        Self {
            frame: CellFrame::root(CellId::ROOT),
            snapshots: VecDeque::new(),
        }
    }
}

impl PresentedCellHistory {
    /// Adds the cell's next snapshot. All that are kept are measured from the
    /// origin as it is in `frame`.
    pub fn push(&mut self, snapshot: Arc<Snapshot>, frame: CellFrame) {
        let way = frame.since(self.frame.moved_steps);
        if way != RigidXform::IDENTITY {
            follow_origin(&mut self.snapshots, way);
        }
        self.frame = frame;
        self.snapshots.push_back(snapshot);
        while self.snapshots.len() > MAX_CELL_HISTORY {
            self.snapshots.pop_front();
        }
    }

    pub fn latest(&self) -> Option<&Arc<Snapshot>> {
        self.snapshots.back()
    }
}

/// Multi-cell client presentation resource (`PR 4.3a` / `B7`).
#[derive(Resource, Default, Clone)]
pub struct PresentedUniverse {
    primary_cell: CellId,
    frames: BTreeMap<CellId, CellFrame>,
    cells: BTreeMap<CellId, PresentedCellHistory>,
    cell_rev: u64,
}

impl PresentedUniverse {
    pub fn primary_cell(&self) -> CellId {
        self.primary_cell
    }

    pub fn cell_rev(&self) -> u64 {
        self.cell_rev
    }

    pub fn frames(&self) -> &BTreeMap<CellId, CellFrame> {
        &self.frames
    }

    pub fn cell_history(&self, cell_id: CellId) -> Option<&PresentedCellHistory> {
        self.cells.get(&cell_id)
    }

    pub fn active_cell_ids(&self) -> Vec<CellId> {
        self.cells.keys().copied().collect()
    }

    /// Ingests one stepped [`UniverseStep`] and updated [`CellFrame`] map into
    /// per-cell bounded snapshot histories. When the origin of the frame that
    /// `render` is measured in has moved, `render` moves the same way.
    pub fn push_step(
        &mut self,
        step: &UniverseStep,
        frames: &BTreeMap<CellId, CellFrame>,
        render: &mut RenderOrigin,
    ) {
        if let Some(cell) = render.frame
            && let (Some(then), Some(now)) = (self.frames.get(&cell), frames.get(&cell))
            && now.moved_steps != then.moved_steps
        {
            render.follow_frame(now.since(then.moved_steps));
        }
        self.frames = frames.clone();
        self.primary_cell = step.primary_cell;
        for (&cid, snap) in &step.snapshots {
            let frame = frames
                .get(&cid)
                .copied()
                .unwrap_or_else(|| CellFrame::root(cid));
            self.cells
                .entry(cid)
                .or_default()
                .push(Arc::clone(snap), frame);
        }
        // Prune histories of cells no longer active in this step.
        self.cells.retain(|cid, _| step.snapshots.contains_key(cid));
    }

    /// Primary-cell projection adapter (`B7`): brackets the primary cell's history
    /// at `render_ms` into a standard [`Presented`] snapshot for existing single-cell views.
    pub fn project_primary(&self, render_ms: f64) -> Option<Presented> {
        let hist = self.cells.get(&self.primary_cell)?;
        ViewClock::bracket(&hist.snapshots, render_ms)
    }

    /// Cross-cell entity interpolation (`B7` / `M4-9`):
    /// Converts BOTH the place `from` and the place `to` into metres of
    /// `observer_cell` BEFORE linear interpolation, ensuring zero 1-frame snap or
    /// teleport across portal crossings or moved origins!
    pub fn interpolate_entity_metres(
        &self,
        from: FramePos,
        to: FramePos,
        alpha: f32,
        observer_cell: CellId,
    ) -> Option<[f32; 3]> {
        let from = from.seen_from(&self.frames, observer_cell)?;
        let to = to.seen_from(&self.frames, observer_cell)?;
        let alpha = alpha.clamp(0.0, 1.0);
        Some(std::array::from_fn(|axis| {
            from[axis] * (1.0 - alpha) + to[axis] * alpha
        }))
    }

    /// Finds an entity's latest position across ALL active cells, transformed into
    /// `observer_cell` metres.
    pub fn find_entity_pos_m(
        &self,
        sim_id: SimId,
        observer_cell: CellId,
    ) -> Option<(CellId, [f32; 3])> {
        for (&cid, hist) in &self.cells {
            let Some(snap) = hist.latest() else {
                continue;
            };
            if let Some(ent) = snap.get(sim_id) {
                let xf = frame_xform(&self.frames, cid, observer_cell)?;
                let pos_m = if let Some(p) = ent.player {
                    let u = xf.apply_units(p.origin);
                    [u[0] * UNIT, u[1] * UNIT, u[2] * UNIT]
                } else {
                    xf.apply_metres(ent.position)
                };
                return Some((cid, pos_m));
            }
        }
        None
    }

    /// Seamlessly promotes `new_primary` without incrementing `SceneSwap::generation`
    /// (`PR 4.3a` / `M4-9` / `M4-10`):
    /// - Updates `self.primary_cell` and increments `self.cell_rev` + `swap.cell_rev`.
    /// - Swaps `swap.level` to `new_level` while keeping `swap.generation` UNCHANGED
    ///   so Action/JA camera rig, lock-on, trails, severing, ragdolls, and Classic RTwP
    ///   HUD state survive seamlessly with zero reset!
    /// - Updates `RenderOrigin::enter_frame` to the new cell's root origin in millimetres.
    pub fn promote_primary(
        &mut self,
        new_primary: CellId,
        new_level: Level,
        swap: &mut SceneSwap,
        origin: &mut RenderOrigin,
    ) -> bool {
        if self.primary_cell == new_primary {
            return false;
        }
        self.primary_cell = new_primary;
        self.cell_rev = self.cell_rev.wrapping_add(1);
        swap.promote_primary_cell(new_level);

        if let Some(xf) = frame_xform(&self.frames, new_primary, CellId::ROOT) {
            origin.enter_frame(Some(new_primary), xf.delta_mm);
        }
        true
    }
}
