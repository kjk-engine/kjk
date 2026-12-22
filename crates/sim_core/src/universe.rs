//! Multi-cell universe coordinate frames, block ID leasing, portals, and per-cell RNG (`PR 4.1a`).
//!
//! Placed in `sim_core` (`H12`) so `sim_world`, `combat_action`, `combat_rtwp`,
//! `sim`, and `game` all share one canonical coordinate & lease definition with
//! zero dependency cycles.

use std::collections::BTreeMap;

use crate::{CellId, SimId, SimRng, id_space};

/// Hard M4 ceiling on simultaneously active simulation cells (`Potato <= 1` default
/// or `2` explicit multi-cell test profile; `Standard`/`High <= 3`).
pub const MAX_ACTIVE_CELLS_M4: u8 = 3;

/// Default deterministic block size for campaign counter leasing (`B3`).
pub const LEASE_BLOCK_SIZE: u32 = 4_096;

/// The step by which a frame's origin moves (`Universe::rebase_frame`). It is
/// 1,016 m, which is exactly 40,000 sim units (inches).
pub const FRAME_STEP_MM: i64 = 1_016_000;

/// 127 millimetres are exactly 5 sim units, because an inch is 25.4 mm.
const MM_PER_5_UNITS: f64 = 127.0;

/// Active universe simulation mode (`UniverseMode::SingleCell` is the default
/// for classic KOTOR/TSL campaigns and untagged third-party mods).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UniverseMode {
    /// Classic single-cell fast path: zero multi-cell overhead.
    #[default]
    SingleCell,
    /// Opt-in multi-cell streaming universe with up to `max_active_cells` (`1..=3`)
    /// simultaneously active cells.
    MultiCell { max_active_cells: u8 },
}

impl UniverseMode {
    /// Creates a clamped `MultiCell` mode (`1..=MAX_ACTIVE_CELLS_M4`).
    pub const fn multi_cell(max_active_cells: u8) -> Self {
        let clamped = if max_active_cells == 0 {
            1
        } else if max_active_cells > MAX_ACTIVE_CELLS_M4 {
            MAX_ACTIVE_CELLS_M4
        } else {
            max_active_cells
        };
        Self::MultiCell {
            max_active_cells: clamped,
        }
    }

    pub const fn is_multi_cell(self) -> bool {
        matches!(self, Self::MultiCell { .. })
    }

    pub const fn max_active_cells(self) -> u8 {
        match self {
            Self::SingleCell => 1,
            Self::MultiCell { max_active_cells } => max_active_cells,
        }
    }
}

/// What kind of place a cell is. The numbers are saved. Number 4 is reserved
/// for the surface of a planet, which no build has yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum CellKind {
    /// An area of a KOTOR or TSL module.
    #[default]
    Module = 0,
    /// Open space, where crafts fly.
    Space = 1,
    /// The inside of a ship or a station.
    Interior = 2,
    /// The way between two places, such as hyperspace or an airlock.
    Transit = 3,
}

impl CellKind {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Module),
            1 => Some(Self::Space),
            2 => Some(Self::Interior),
            3 => Some(Self::Transit),
            _ => None,
        }
    }

    /// How time passes in a new cell of this kind.
    pub const fn time_rule(self) -> TimeRule {
        match self {
            Self::Module | Self::Interior => TimeRule::Story,
            Self::Space | Self::Transit => TimeRule::Shared,
        }
    }

    /// Whether the cell has walls and floors that stay where they were built,
    /// so that its origin cannot move.
    pub const fn has_static_level(self) -> bool {
        matches!(self, Self::Module | Self::Interior)
    }
}

/// What moves a frame's origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FrameMotion {
    /// Nothing does.
    #[default]
    Fixed,
    /// The origin follows `entity`, which is in `cell`. The inside of a ship
    /// follows the ship that flies in a space cell.
    Anchored { cell: CellId, entity: SimId },
}

/// How time passes in a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum TimeRule {
    /// The cell stops for its own conversations and cutscenes.
    #[default]
    Story = 0,
    /// The cell never stops for a conversation or a cutscene.
    Shared = 1,
}

impl TimeRule {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Story),
            1 => Some(Self::Shared),
            _ => None,
        }
    }
}

/// Where a cell's own coordinates lie, seen from its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CellFrame {
    pub id: CellId,
    pub parent: Option<CellId>,
    pub kind: CellKind,
    /// Where the frame's origin is in the frame of `parent`, or in the
    /// universe when it has no parent, in millimetres.
    pub origin_mm: [i64; 3],
    /// Reserved fixed-point quaternion (`[x, y, z, w]` in Q2.30; identity = `[0, 0, 0, 1 << 30]`).
    pub rot_reserved: [i32; 4],
    pub motion: FrameMotion,
    pub time: TimeRule,
    /// How often the origin was moved (`Universe::rebase_frame`). A place
    /// kept from before a move is recognised by it.
    pub rebase_count: u32,
}

impl CellFrame {
    /// The frame of a module's area at the universe's origin.
    pub const fn root(id: CellId) -> Self {
        Self::at_mm(id, [0; 3])
    }

    /// The frame of a module's area with its origin at `origin_mm`.
    pub const fn at_mm(id: CellId, origin_mm: [i64; 3]) -> Self {
        Self {
            id,
            parent: None,
            kind: CellKind::Module,
            origin_mm,
            rot_reserved: [0, 0, 0, 1 << 30],
            motion: FrameMotion::Fixed,
            time: CellKind::Module.time_rule(),
            rebase_count: 0,
        }
    }

    /// The frame of a module's area with its origin at `origin_units`, in sim
    /// units, to the nearest millimetre. A multiple of 5 units is exact.
    pub fn at_units(id: CellId, origin_units: [i32; 3]) -> Self {
        Self::at_mm(
            id,
            origin_units.map(|units| (f64::from(units) * MM_PER_5_UNITS / 5.0).round() as i64),
        )
    }

    /// This frame as one of another kind, with the time rule of that kind.
    #[must_use]
    pub const fn of_kind(mut self, kind: CellKind) -> Self {
        self.kind = kind;
        self.time = kind.time_rule();
        self
    }
}

/// The way from the frame of one cell to that of another. It is the only place
/// where millimetres become sim units.
///
/// The sim keeps places as `f32`, so a place that goes to another frame and
/// back is rounded twice. It then differs by less than 0.05 mm while it is
/// within 1,664 m (65,536 units) of both origins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RigidXform {
    /// The origin of the source frame, seen from the target frame.
    pub delta_mm: [i64; 3],
}

impl RigidXform {
    pub const IDENTITY: Self = Self { delta_mm: [0; 3] };

    /// The way back.
    #[must_use]
    pub const fn inverse(self) -> Self {
        let [x, y, z] = self.delta_mm;
        Self {
            delta_mm: [-x, -y, -z],
        }
    }

    /// The step from the source frame to the target frame in sim units.
    pub fn delta_units(self) -> [f64; 3] {
        self.delta_mm.map(|mm| mm as f64 * 5.0 / MM_PER_5_UNITS)
    }

    /// A point in sim units.
    pub fn apply_units(self, at: [f32; 3]) -> [f32; 3] {
        Self::moved(at, self.delta_units())
    }

    /// A height in sim units (`MotionState::takeoff_z`).
    pub fn apply_z_units(self, z: f32) -> f32 {
        self.apply_units([0.0, 0.0, z])[2]
    }

    /// A point in metres.
    pub fn apply_metres(self, at: [f32; 3]) -> [f32; 3] {
        Self::moved(at, self.delta_mm.map(|mm| mm as f64 / 1000.0))
    }

    fn moved(at: [f32; 3], by: [f64; 3]) -> [f32; 3] {
        std::array::from_fn(|axis| (f64::from(at[axis]) + by[axis]) as f32)
    }
}

/// Where the origin of `cell` is in the universe, in millimetres. There is no
/// answer for an unknown cell or for one with more than 16 parents above it,
/// as in a circle.
pub fn world_origin_mm(frames: &BTreeMap<CellId, CellFrame>, cell: CellId) -> Option<[i64; 3]> {
    let mut origin = [0i64; 3];
    let mut next = Some(cell);
    for _ in 0..16 {
        let frame = frames.get(&next?)?;
        for (sum, mm) in origin.iter_mut().zip(frame.origin_mm) {
            *sum = sum.checked_add(mm)?;
        }
        next = frame.parent;
        if next.is_none() {
            return Some(origin);
        }
    }
    None
}

/// The way from the frame of `src` to that of `dst`. The sim and the client's
/// picture both call it, so they cannot disagree.
pub fn frame_xform(
    frames: &BTreeMap<CellId, CellFrame>,
    src: CellId,
    dst: CellId,
) -> Option<RigidXform> {
    if src == dst {
        return Some(RigidXform::IDENTITY);
    }
    let (from, to) = (world_origin_mm(frames, src)?, world_origin_mm(frames, dst)?);
    let mut delta_mm = [0; 3];
    for (axis, delta) in delta_mm.iter_mut().enumerate() {
        *delta = from[axis].checked_sub(to[axis])?;
    }
    Some(RigidXform { delta_mm })
}

/// Bidirectional seam portal connecting two active cells (`PR 4.1a` + `B5`).
#[derive(Debug, Clone, PartialEq)]
pub struct PortalSpec {
    pub id: u32,
    pub cell_a: CellId,
    pub cell_b: CellId,
    /// Crossing AABB in `cell_a`'s local sim units (`[min, max]`): when an entity in
    /// `cell_a` enters this box moving toward `cell_b`, it crosses to `cell_b`.
    pub a_to_b_min_units: [f32; 3],
    pub a_to_b_max_units: [f32; 3],
    /// Crossing AABB in `cell_b`'s local sim units (`[min, max]`): when an entity in
    /// `cell_b` enters this box moving toward `cell_a`, it crosses to `cell_a`.
    pub b_to_a_min_units: [f32; 3],
    pub b_to_a_max_units: [f32; 3],
    /// Seam engagement band half-depth in sim units (`B5`: ~4 m = ~157.5 units) around
    /// the portal plane where JA melee locks/grapples/grips pin to `band_owner()`.
    pub band_half_depth_units: f32,
    /// Whether the portal is currently open (passable).
    pub open: bool,
}

impl PortalSpec {
    /// Deterministic single-authority melee band owner cell (`B5`): lowest `CellId`
    /// sharing this portal seam.
    pub const fn band_owner(&self) -> CellId {
        if self.cell_a.0 <= self.cell_b.0 {
            self.cell_a
        } else {
            self.cell_b
        }
    }

    /// Returns `Some(dst_cell)` when `pos_units` inside `src_cell` lies within this
    /// open portal's crossing volume.
    pub fn crossing_target(&self, src_cell: CellId, pos_units: [f32; 3]) -> Option<CellId> {
        if !self.open {
            return None;
        }
        let (min, max, dst) = if src_cell == self.cell_a {
            (self.a_to_b_min_units, self.a_to_b_max_units, self.cell_b)
        } else if src_cell == self.cell_b {
            (self.b_to_a_min_units, self.b_to_a_max_units, self.cell_a)
        } else {
            return None;
        };
        if (0..3).all(|i| pos_units[i] >= min[i] && pos_units[i] <= max[i]) {
            Some(dst)
        } else {
            None
        }
    }

    /// Returns `true` when `pos_units` in `cell` lies within the expanded melee seam band
    /// (`band_half_depth_units` around the crossing box).
    pub fn in_seam_band(&self, cell: CellId, pos_units: [f32; 3]) -> bool {
        if !self.open {
            return false;
        }
        let (min, max) = if cell == self.cell_a {
            (self.a_to_b_min_units, self.a_to_b_max_units)
        } else if cell == self.cell_b {
            (self.b_to_a_min_units, self.b_to_a_max_units)
        } else {
            return false;
        };
        let pad = crate::math::fmax(self.band_half_depth_units, 0.0);
        (0..3).all(|i| pos_units[i] >= min[i] - pad && pos_units[i] <= max[i] + pad)
    }
}

/// One entity scheduled to migrate from `source_cell` to `target_cell` in Step 4.
///
/// Sorted strictly by `(target_cell, source_cell, sim_id)` for deterministic,
/// insertion-order-independent migration (`S10`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CrossingEntry {
    pub target_cell: CellId,
    pub source_cell: CellId,
    pub sim_id: SimId,
    pub portal_id: u32,
}

/// Which of the 4 campaign-global monotonic counters a block lease covers (`B3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum LeaseCounterKind {
    EntityId = 0,
    ItemId = 1,
    EffectId = 2,
    DeferredOrder = 3,
}

/// Deterministic contiguous ID range leased to a single [`CellId`] (`B3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IdLeaseBlock {
    pub cell: CellId,
    pub kind: LeaseCounterKind,
    pub start: u64,
    pub end_exclusive: u64,
}

impl IdLeaseBlock {
    pub const fn remaining(&self, cursor: u64) -> u64 {
        self.end_exclusive.saturating_sub(cursor)
    }
}

/// Error returned if a campaign counter exhausts its reserved namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaseExhausted(pub LeaseCounterKind);

/// Canonical campaign block allocator for all 4 shared monotonic counters (`B3`).
///
/// Guarantees globally unique `SimId`s (`< ENTITY_ID_LIMIT`), item IDs, effect
/// handles, and deferred-order tie-breakers across simultaneously active cells
/// regardless of parallel stepping order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignIdAllocator {
    pub block_size: u32,
    pub next_entity_id: u32,
    pub next_item_id: u32,
    pub next_effect_id: u32,
    pub next_deferred_order: u64,
    pub lease_log: Vec<IdLeaseBlock>,
}

impl Default for CampaignIdAllocator {
    fn default() -> Self {
        Self::new(0, 0, 0, 0)
    }
}

impl CampaignIdAllocator {
    pub fn new(
        next_entity_id: u32,
        next_item_id: u32,
        next_effect_id: u32,
        next_deferred_order: u64,
    ) -> Self {
        Self {
            block_size: LEASE_BLOCK_SIZE,
            next_entity_id,
            next_item_id,
            next_effect_id,
            next_deferred_order,
            lease_log: Vec::new(),
        }
    }

    /// Leases the next deterministic block of `block_size` IDs for `cell` and `kind`.
    pub fn lease(
        &mut self,
        cell: CellId,
        kind: LeaseCounterKind,
    ) -> Result<IdLeaseBlock, LeaseExhausted> {
        let size = u64::from(self.block_size.max(1));
        let (start, end_exclusive) = match kind {
            LeaseCounterKind::EntityId => {
                let start = u64::from(self.next_entity_id);
                let end = start.checked_add(size).ok_or(LeaseExhausted(kind))?;
                if end > u64::from(id_space::ENTITY_ID_LIMIT) {
                    return Err(LeaseExhausted(kind));
                }
                self.next_entity_id = end as u32;
                (start, end)
            }
            LeaseCounterKind::ItemId => {
                let start = u64::from(self.next_item_id);
                let end = start.checked_add(size).ok_or(LeaseExhausted(kind))?;
                let max_items = u64::from(id_space::ITEM_ID_MAX - id_space::FIRST_ITEM);
                if end > max_items {
                    return Err(LeaseExhausted(kind));
                }
                self.next_item_id = end as u32;
                (start, end)
            }
            LeaseCounterKind::EffectId => {
                let start = u64::from(self.next_effect_id);
                let end = start.checked_add(size).ok_or(LeaseExhausted(kind))?;
                if end > u64::from(u32::MAX) {
                    return Err(LeaseExhausted(kind));
                }
                self.next_effect_id = end as u32;
                (start, end)
            }
            LeaseCounterKind::DeferredOrder => {
                let start = self.next_deferred_order;
                let end = start.checked_add(size).ok_or(LeaseExhausted(kind))?;
                self.next_deferred_order = end;
                (start, end)
            }
        };
        let block = IdLeaseBlock {
            cell,
            kind,
            start,
            end_exclusive,
        };
        // L2 (Opus review): keep only the latest active lease block per `(cell, kind)`
        // so `lease_log` stays O(active_cells * 4) bounded rather than growing unboundedly.
        self.lease_log
            .retain(|b| !(b.cell == cell && b.kind == kind));
        self.lease_log.push(block);
        Ok(block)
    }

    /// Returns the most recently leased block for `(cell, kind)`, if any.
    pub fn latest_lease(&self, cell: CellId, kind: LeaseCounterKind) -> Option<IdLeaseBlock> {
        self.lease_log
            .iter()
            .rev()
            .find(|b| b.cell == cell && b.kind == kind)
            .copied()
    }

    /// Highest entity `SimId` watermark leased so far (`id.0 < highest_leased_entity_id()`).
    pub const fn highest_leased_entity_id(&self) -> u32 {
        self.next_entity_id
    }

    pub const fn next_item_id(&self) -> u32 {
        self.next_item_id
    }

    pub const fn next_effect_id(&self) -> u32 {
        self.next_effect_id
    }

    pub const fn next_deferred_order(&self) -> u64 {
        self.next_deferred_order
    }
}

/// Derives deterministic independent `(shared, authority)` [`SimRng`] streams for a
/// newly visited cell from `(universe_seed, cell_id)` (`M8` / `S14`).
///
/// Once created, a cell's `Streams` are persisted across stashing & re-entry so
/// revisiting a cell continues its RNG sequence rather than re-seeding identical rolls.
pub fn derive_cell_rng_streams(universe_seed: u64, cell_id: CellId) -> (SimRng, SimRng) {
    // Domain-separated SplitMix64 mixer (zero external deps in `sim_core`).
    const fn mix64(mut x: u64) -> u64 {
        x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }
    let domain = 0x6b6a_6b5f_6365_6c6cu64; // "kjk_cell"
    let base = mix64(universe_seed ^ domain)
        ^ mix64(u64::from(cell_id.0).wrapping_mul(0x517c_c1b7_2722_0a95));
    let shared_seed = mix64(base ^ 0xA5A5_5A5A_1234_5678);
    let auth_seed = mix64(base ^ 0x5A5A_A5A5_8765_4321);
    (SimRng::new(shared_seed, 0), SimRng::new(auth_seed, 1))
}
