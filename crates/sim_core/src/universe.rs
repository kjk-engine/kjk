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

/// Resolution factor for [`CellFrame::origin_units_256`]: `1/256` sim unit (JA inch).
/// `1 unit = 0.0254 m`, so `1/256 unit ≈ 0.0992 mm`, and dividing by `256.0` is an
/// exact power-of-2 exponent shift in IEEE-754 `f32`/`f64` (`M7`).
pub const FRAME_UNIT_SCALE: f64 = 256.0;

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

/// Kind of spatial cell frame (Seam 2; space/ship variants reserved for Space Phases 0-8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum CellKind {
    #[default]
    StaticArea = 0,
    ShipInterior = 1,
    OrbitSpace = 2,
    InteriorSubcell = 3,
}

impl CellKind {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::StaticArea),
            1 => Some(Self::ShipInterior),
            2 => Some(Self::OrbitSpace),
            3 => Some(Self::InteriorSubcell),
            _ => None,
        }
    }
}

/// Deterministic Seam 2 cell coordinate frame (`M7`).
///
/// Origins are stored in `1/256` sim units (JA inches) so translations round-trip
/// bit-identically in IEEE-754 `f32` sim coordinates (`pos + dx - dx == pos`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CellFrame {
    pub id: CellId,
    pub parent: Option<CellId>,
    pub kind: CellKind,
    /// Frame origin relative to `parent` (or universe root when `parent == None`),
    /// in `1/256` sim units.
    pub origin_units_256: [i64; 3],
    /// Reserved fixed-point quaternion (`[x, y, z, w]` in Q2.30; identity = `[0, 0, 0, 1 << 30]`).
    pub rot_reserved: [i32; 4],
    /// Reserved motion descriptor (`0 = static`).
    pub motion_reserved: u8,
    /// Monotonic counter incremented on every floating-origin rebase of this frame.
    pub rebase_count: u32,
}

impl CellFrame {
    /// Identity root frame for `id` at the origin.
    pub const fn root(id: CellId) -> Self {
        Self {
            id,
            parent: None,
            kind: CellKind::StaticArea,
            origin_units_256: [0, 0, 0],
            rot_reserved: [0, 0, 0, 1 << 30],
            motion_reserved: 0,
            rebase_count: 0,
        }
    }

    /// Creates a static cell frame offset from universe root by integer sim units
    /// (`units * 256`, exact in `f32`).
    pub const fn at_units(id: CellId, origin_units: [i32; 3]) -> Self {
        Self {
            id,
            parent: None,
            kind: CellKind::StaticArea,
            origin_units_256: [
                (origin_units[0] as i64) * 256,
                (origin_units[1] as i64) * 256,
                (origin_units[2] as i64) * 256,
            ],
            rot_reserved: [0, 0, 0, 1 << 30],
            motion_reserved: 0,
            rebase_count: 0,
        }
    }

    /// Creates a static cell frame offset from universe root by `metres` (rounded
    /// to nearest `1/256` sim unit, where `unit_m = collision::UNIT = 0.0254`).
    pub fn at_metres(id: CellId, origin_m: [f64; 3], unit_m: f64) -> Self {
        let mut out = Self::root(id);
        for (dst, &m) in out.origin_units_256.iter_mut().zip(origin_m.iter()) {
            *dst = (m / unit_m * FRAME_UNIT_SCALE).round() as i64;
        }
        out
    }

    /// Returns this frame's local origin in `f64` sim units.
    pub fn origin_units_f64(&self) -> [f64; 3] {
        [
            self.origin_units_256[0] as f64 / FRAME_UNIT_SCALE,
            self.origin_units_256[1] as f64 / FRAME_UNIT_SCALE,
            self.origin_units_256[2] as f64 / FRAME_UNIT_SCALE,
        ]
    }
}

/// Exact rigid transform converting coordinates from `src` cell frame to `dst` cell frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RigidXform {
    /// `world_origin(src) - world_origin(dst)` in `1/256` sim units.
    pub delta_units_256: [i64; 3],
}

impl RigidXform {
    pub const IDENTITY: Self = Self {
        delta_units_256: [0, 0, 0],
    };

    /// Inverse transform (`dst -> src`).
    pub const fn inverse(self) -> Self {
        Self {
            delta_units_256: [
                -self.delta_units_256[0],
                -self.delta_units_256[1],
                -self.delta_units_256[2],
            ],
        }
    }

    /// Delta in `f64` sim units (exact power-of-2 division).
    pub fn delta_units_f64(self) -> [f64; 3] {
        [
            self.delta_units_256[0] as f64 / FRAME_UNIT_SCALE,
            self.delta_units_256[1] as f64 / FRAME_UNIT_SCALE,
            self.delta_units_256[2] as f64 / FRAME_UNIT_SCALE,
        ]
    }

    /// Transforms a sim-unit `f32` point from `src` cell frame into `dst` cell frame.
    ///
    /// Uses `f64` intermediate addition so exact `1/256`-unit shifts round-trip
    /// bit-identically through `inv.apply_units(xf.apply_units(p)) == p`.
    pub fn apply_units(self, pos_units: [f32; 3]) -> [f32; 3] {
        let d = self.delta_units_f64();
        [
            (f64::from(pos_units[0]) + d[0]) as f32,
            (f64::from(pos_units[1]) + d[1]) as f32,
            (f64::from(pos_units[2]) + d[2]) as f32,
        ]
    }

    /// Transforms a single Z coordinate (e.g. `MotionState::takeoff_z`) in sim units.
    pub fn apply_z_units(self, z_units: f32) -> f32 {
        (f64::from(z_units) + self.delta_units_256[2] as f64 / FRAME_UNIT_SCALE) as f32
    }

    /// Transforms a metres-space point from `src` cell frame into `dst` cell frame
    /// (`unit_m = collision::UNIT = 0.0254`).
    pub fn apply_metres(self, pos_m: [f32; 3], unit_m: f64) -> [f32; 3] {
        let d = self.delta_units_f64();
        [
            (f64::from(pos_m[0]) + d[0] * unit_m) as f32,
            (f64::from(pos_m[1]) + d[1] * unit_m) as f32,
            (f64::from(pos_m[2]) + d[2] * unit_m) as f32,
        ]
    }
}

/// Resolves a cell's cumulative origin relative to universe root in `1/256` sim units.
/// Returns `None` if `cell` is unknown or its parent chain contains a cycle (`> 16` hops).
pub fn world_origin_units_256(
    frames: &BTreeMap<CellId, CellFrame>,
    cell: CellId,
) -> Option<[i64; 3]> {
    let mut acc = [0i64; 3];
    let mut cur = Some(cell);
    for _ in 0..16 {
        let id = cur?;
        let frame = frames.get(&id)?;
        for (a, &o) in acc.iter_mut().zip(frame.origin_units_256.iter()) {
            *a = a.checked_add(o)?;
        }
        match frame.parent {
            Some(parent) => cur = Some(parent),
            None => return Some(acc),
        }
    }
    None
}

/// Pure single source of truth for transforming coordinates from `src` cell frame
/// into `dst` cell frame (`M7`).
///
/// Both simulation (`Universe`) and client presentation (`FrameResolver`) call
/// this exact function so sim and render can never disagree by even 1 ULP.
pub fn frame_xform(
    frames: &BTreeMap<CellId, CellFrame>,
    src: CellId,
    dst: CellId,
) -> Option<RigidXform> {
    if src == dst {
        return Some(RigidXform::IDENTITY);
    }
    let src_world = world_origin_units_256(frames, src)?;
    let dst_world = world_origin_units_256(frames, dst)?;
    Some(RigidXform {
        delta_units_256: [
            src_world[0].checked_sub(dst_world[0])?,
            src_world[1].checked_sub(dst_world[1])?,
            src_world[2].checked_sub(dst_world[2])?,
        ],
    })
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
