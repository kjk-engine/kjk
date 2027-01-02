//! Multi-cell render-world vocabulary (`ActiveScenes`, `RenderCell`,
//! `PrimaryScene`, `TeardownPolicy`, and `RenderOrigin`) for Milestone 3
//! World Streaming.
//!
//! Architecture (hardened post-Opus adversarial review):
//! - **Render-cell identity (`B1`):** Keyed strictly by a monotonic,
//!   never-reused [`RenderCell`] wrapping [`StreamSlot`], NEVER by
//!   `sim_core::id::CellId` (which is assigned only on sim install and reused
//!   on revisit). `CellKey` and `Option<sim_core::id::CellId>` are stored as
//!   metadata fields on [`CellSceneEntry`].
//! - **Append-only model handles (`B2`):** [`CellModelHandle`] is `(cell, index)`
//!   with no free list or slot reuse, preserving `made.rs` blanking and
//!   `play_view`'s monotonic `models.len()` invariant.
//! - **One lit primary + N hidden resident cells (`B3`, `B4`, `M5`, `M7`):**
//!   `spawn_cell_geometry` spawns a cell without mutating area-wide globals and
//!   populates [`CellAreaData`]; `activate_area` applies area-wide globals ONLY
//!   when the primary cell changes. Hidden resident cells carry [`DormantCell`]
//!   and `Visibility::Hidden`. `probe_base` and `room_base` are reserved (`0`)
//!   for Milestone 4 multi-visible-cell lighting.
//! - **Hidden cells seen through a doorway:** such a cell stays
//!   `ResidentHidden` and keeps its [`DormantCell`] marks. `game_render::doorway_view`
//!   makes its root visible where the doorway leads, and names it with
//!   [`ActiveScenes::see`]. Its surfaces bind their own lights and probes, so
//!   the two bases stay `0`.
//! - **Zero spurious change-detection resets (`B5`, `H8`, `H9`):**
//!   [`PrimarySceneRev`] is a separate lightweight counter incremented ONLY
//!   when the primary cell changes (replace/promote/clear/explicit rebuild),
//!   NEVER when runtime spawns (`made`, `wardrobe`, Studio hot-reload) or
//!   `forget_scene_textures` mutate models/textures inside an active cell.
//!   All readers use the `Option`-returning [`PrimaryScene`] `SystemParam`.
//! - **Explicit teardown policy (`H4`, `H5`):** [`TeardownPolicy`] decouples
//!   sliced vs immediate teardown from `Headless(true)` so headless tests can
//!   exercise the exact player sliced-teardown path.
//! - **Opus-hardened floating origin (`B6`, `B7`, `B8`, `H1`, `H2`, `H3`,
//!   `L3`, `L4`, `L5`):** [`RenderOrigin`] snaps via `div_euclid` to
//!   `(72 m, 24 m, 72 m)` in Bevy Y-up (`(72_000, 72_000, 24_000)` mm in game
//!   Z-up), `const`-asserted against every world-aligned grid in the engine.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::math::DVec3;
use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResource;
use sim::{OutOfLimits, within};

use crate::hardware_budget::{HardwareBudget, Slice, StreamingTier};
use crate::lights::GpuLight;
use crate::scene::{Culling, LiveBlade, LiveBlades, game_to_bevy};
use crate::shadows::Surface;
use crate::stream_loader::{CellKey, drop_off_thread};
use crate::viewer::{LoadedScene, Placed};
use crate::vram_pool::{StreamSlot, StreamSlotAllocator, TexturePoolKey};

/// Monotonic, never-reused render-cell identifier wrapping [`StreamSlot`].
///
/// Deliberately distinct from `sim_core::id::CellId`: a neighbor cell mounted
/// hidden before the player enters it has no `CellId` yet, and a fast
/// `A -> B -> A` revisit gets a fresh `RenderCell` so old A's in-flight
/// teardown can never despawn new A.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RenderCell(pub StreamSlot);

impl RenderCell {
    pub const NONE: Self = Self(StreamSlot(0));

    pub const fn slot(self) -> StreamSlot {
        self.0
    }

    pub const fn raw(self) -> u32 {
        self.0.0
    }
}

/// Authoritative root marker placed on every mounted cell's root entity.
///
/// The currently active primary cell's root ALSO carries [`crate::scene::SceneRoot`]
/// (moved during `activate_area`), keeping single-primary queries working with
/// zero duplication.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellSceneRoot(pub RenderCell);

/// Ownership tag placed on every entity belonging to a mounted render cell
/// (rooms, models, grass, laid-out FX, blades, runtime spawns). The nodes of a
/// model do not have it, only the model's root and its meshes.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellMember(pub RenderCell);

/// Marker placed on hidden resident cells (and cells queued for teardown) so
/// per-frame animation, `ShownDuring`, `FollowPath`, `own_fx`, RT, and shadow
/// systems skip dormant cells cleanly without spending CPU or TLAS slots.
///
/// The models, the blades and, with ray tracing, the rooms of a cell that the
/// player left get it at once, and its other members in the frames after
/// (`mark_hidden`). A cell that is shown loses it in one frame. Sparse storage
/// makes that cheap, because the entities' other components stay where they are.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[component(storage = "SparseSet")]
pub struct DormantCell;

/// Append-only model handle within a specific [`RenderCell`].
///
/// Indices are NEVER reused within a cell (preserving `made.rs` blanking and
/// `play_view`'s `models.len()` invariant), and `RenderCell` is NEVER reused
/// across the process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellModelHandle {
    pub cell: RenderCell,
    pub index: usize,
}

/// Lifecycle state of one entry in [`ActiveScenes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellRenderState {
    /// Queued in `ActiveScenes`, waiting for `spawn_cell_geometry` to create
    /// its ECS hierarchy and GPU assets.
    PendingSpawn { hidden: bool },
    /// Mounted in ECS + VRAM, kept `Visibility::Hidden` with [`DormantCell`]
    /// for instant promotion when the player enters this cell.
    ResidentHidden,
    /// Currently lit and visible primary cell.
    Active,
    /// Being drained by `CellTeardownQueue`.
    Teardown,
}

/// Weak static texture record kept per cell so departing Cell B offers ONLY
/// Cell B's static handles to `AssetTexturePool` once teardown finishes.
pub type CellStaticHandle = (TexturePoolKey, AssetId<Image>, usize);

/// Per-cell area state produced by `spawn_cell_geometry` without touching any
/// area-wide global resource. Applied to area-wide globals ONLY by
/// `activate_area` when this cell becomes primary.
pub struct CellAreaData {
    pub culling: Culling,
    pub lights: Vec<GpuLight>,
    pub light_rooms: Vec<Option<usize>>,
    pub room_surfaces: Arc<Vec<Vec<Surface>>>,
    pub static_handles: Vec<CellStaticHandle>,
    pub textures: BTreeMap<String, Handle<Image>>,
    pub area_maps_bytes: usize,
    pub blades_count: usize,
    pub warmup_module: Option<String>,
    pub fog_color: [f32; 3],
    pub view_far: f32,
    pub grass_spawned_enhanced: Option<bool>,
    pub scene_fx_spawned: bool,
    pub scene_facts: Option<serde_json::Value>,
    pub spawn_timing_facts: Option<serde_json::Value>,
    pub uv_scrolling_count: usize,
    pub flipbooks_count: usize,
    pub cutout_mips_facts: Option<serde_json::Value>,
}

/// One mounted (or pending-spawn) render cell inside [`ActiveScenes`].
pub struct CellSceneEntry {
    pub cell: RenderCell,
    pub key: Option<CellKey>,
    pub sim_cell: Option<sim::CellId>,
    /// Reference frame for `origin_mm`. `None` is the default flat world frame;
    /// Milestone 4 moving frames (ship interior / space frame) set
    /// `Some(parent_cell_id)` (`Seam 1`).
    pub frame: Option<sim::CellId>,
    /// A hidden cell's entities are made on another thread, which reads the
    /// scene there ([`CellSceneEntry::scene_mut`]).
    pub scene: Arc<LoadedScene>,
    /// Cell world origin in unshifted game-space millimetres (`[x, y, z]`, +Z up).
    pub origin_mm: [i64; 3],
    pub root: Option<Entity>,
    pub state: CellRenderState,
    /// Monotonic counter incremented when this cell's model list is mutated
    /// (does NOT trigger `PrimarySceneRev`).
    pub content_rev: u64,
    /// Reserved for Milestone 4 multi-visible-cell lighting (`AREA_PROBES` /
    /// `OWNER_TAG` offset; always `0` in Milestone 3).
    pub probe_base: u32,
    /// Reserved for Milestone 4 multi-visible-cell room mask offset (`0` in M3).
    pub room_base: u32,
    pub area_data: Option<CellAreaData>,
    pub pixels_pruned: bool,
    /// The floor's stones and roots were let go of after the spawn
    /// (`ground_stones::take_drawn`).
    pub stones_pruned: bool,
    /// The bodies of the players' seats among the models of a hidden scene.
    pub bodies: Vec<usize>,
    /// The cell was the one that is shown, now or before.
    was_shown: bool,
}

impl CellSceneEntry {
    /// A cell whose entities are not spawned yet.
    fn new(
        (cell, key): (RenderCell, Option<CellKey>),
        scene: Box<LoadedScene>,
        origin_mm: [i64; 3],
        hidden: bool,
    ) -> CellSceneEntry {
        CellSceneEntry {
            cell,
            key,
            sim_cell: None,
            frame: None,
            scene: scene.into(),
            origin_mm,
            root: None,
            state: CellRenderState::PendingSpawn { hidden },
            content_rev: 1,
            probe_base: 0,
            room_base: 0,
            area_data: None,
            pixels_pruned: false,
            stones_pruned: false,
            bodies: Vec::new(),
            was_shown: !hidden,
        }
    }

    /// The scene, to change it. None while another thread still makes the
    /// cell's entities from it.
    pub fn scene_mut(&mut self) -> Option<&mut LoadedScene> {
        Arc::get_mut(&mut self.scene)
    }

    /// Whether the spawn's data was let go of, so that the scene cannot be
    /// spawned again.
    pub fn is_pruned(&self) -> bool {
        self.pixels_pruned || self.stones_pruned
    }

    /// The scene of a hidden cell with its entities, for a view that adds models
    /// and blades to it before the player sees it. None while another thread
    /// reads the scene.
    ///
    /// The cell cannot be spawned again from this scene from then on
    /// ([`TurnedAway::scene`]), because the view has its own list of what it
    /// added.
    pub fn to_prepare(&mut self) -> Option<HiddenScene<'_>> {
        if self.state != CellRenderState::ResidentHidden {
            return None;
        }
        let blades = &mut self.area_data.as_mut()?.blades_count;
        let scene = Arc::get_mut(&mut self.scene)?;
        self.was_shown = true;
        Some(HiddenScene {
            had: scene.models.len(),
            scene,
            lives: LiveBlades(vec![LiveBlade::default(); *blades]),
            blades,
            content_rev: &mut self.content_rev,
        })
    }

    /// `scene_mut` for a change of the scene's models.
    fn content_mut(&mut self) -> Option<&mut LoadedScene> {
        self.content_rev = self.content_rev.wrapping_add(1);
        self.scene_mut()
    }
}

/// The scene of a hidden cell while a view prepares it
/// ([`CellSceneEntry::to_prepare`]).
pub struct HiddenScene<'a> {
    pub scene: &'a mut LoadedScene,
    /// The blades of this scene, all of them out.
    pub lives: LiveBlades,
    blades: &'a mut usize,
    content_rev: &'a mut u64,
    /// How many models it had before.
    had: usize,
}

impl Drop for HiddenScene<'_> {
    fn drop(&mut self) {
        *self.blades = self.lives.0.len();
        if self.scene.models.len() != self.had {
            *self.content_rev = self.content_rev.wrapping_add(1);
        }
    }
}

/// Teardown request produced when a cell is replaced or evicted from
/// [`ActiveScenes`], consumed by `CellTeardownQueue` in `game_render`.
pub struct PendingTeardown {
    pub cell: RenderCell,
    pub slot: StreamSlot,
    pub root: Option<Entity>,
    pub static_handles: Vec<CellStaticHandle>,
    /// When `true` (e.g. loading-screen `replace_previous` on every tier), the
    /// teardown queue drains this cell synchronously in 1 frame. When `false`,
    /// the active [`TeardownPolicy`] governs whether it is sliced across frames.
    pub immediate: bool,
}

/// What is left of a cell that was taken down because video memory was short
/// ([`ActiveScenes::turn_away`]).
pub struct TurnedAway {
    /// Its scene, from which it can be spawned again. None for a cell that was
    /// shown before, because its scene has no pixels any more
    /// (`forget_scene_textures`) and has the models that the views added.
    pub scene: Option<Box<LoadedScene>>,
    /// The bytes that it alone takes on the graphics card. 0 when nobody knows.
    pub bytes: u64,
}

/// Separate lightweight revision counter that changes ONLY when the primary
/// cell changes (replace, promote, clear, or explicit Studio full rebuild).
///
/// Mutating runtime models (`made`, `wardrobe`, Studio hot-reload) or pruning
/// CPU texture pixels (`forget_scene_textures`) mutates [`ActiveScenes`]
/// WITHOUT touching [`PrimarySceneRev`], so none of the 29 area-global
/// consumers suffer spurious per-frame resets (`B5`, `H9`).
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrimarySceneRev(pub u64);

/// Observability message emitted when a cell is added to [`ActiveScenes`].
/// Authoritative state always lives in [`ActiveScenes`] + [`PrimarySceneRev`].
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellAdded {
    pub cell: RenderCell,
    pub hidden: bool,
}

/// Observability message emitted when a cell is queued for removal.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRemoved {
    pub cell: RenderCell,
}

/// Observability message emitted when the active primary cell changes.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrimaryCellChanged {
    pub old: Option<RenderCell>,
    pub new: Option<RenderCell>,
}

/// Explicit teardown policy governing seamless background cell evictions
/// (`H5`). Loading-screen swaps (`PendingTeardown::immediate == true`) always
/// drain synchronously on every tier so Potato never holds two cells in VRAM
/// across a loading screen (`H4`).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeardownPolicy {
    /// Drain all departing cells synchronously in 1 frame.
    Immediate,
    /// Drain seamless background evictions in bounded batches (counting actual
    /// despawned entities including descendants, bounded by wall-clock budget).
    Sliced {
        max_entities_per_frame: usize,
        max_us_per_frame: u64,
    },
}

impl Default for TeardownPolicy {
    fn default() -> Self {
        Self::for_tier(HardwareBudget::current().tier)
    }
}

impl TeardownPolicy {
    pub fn for_tier(tier: StreamingTier) -> Self {
        match tier {
            // Potato keeps max_resident_render_cells == 1 and prefers fast
            // synchronous frees; seamless evictions still respect bounded cap
            // when explicitly tested under Sliced.
            StreamingTier::Potato => Self::Immediate,
            StreamingTier::Standard => Self::Sliced {
                max_entities_per_frame: 64,
                max_us_per_frame: 500,
            },
            StreamingTier::High => Self::Sliced {
                max_entities_per_frame: 96,
                max_us_per_frame: 500,
            },
        }
    }
}

/// Multi-cell render-world registry replacing the `SceneContent` singleton.
///
/// Always initialized via `init_resource::<ActiveScenes>()` so no system can
/// ever panic on a missing resource during progressive render (`H8`).
#[derive(Resource, Default)]
pub struct ActiveScenes {
    entries: BTreeMap<RenderCell, CellSceneEntry>,
    primary: Option<RenderCell>,
    primary_rev: u64,
    structure_rev: u64,
    next_fallback_slot: u32,
    pending_teardowns: Vec<PendingTeardown>,
    /// The cells that `CellTeardownQueue` takes down now.
    draining: usize,
    turned_away: BTreeMap<RenderCell, TurnedAway>,
    pending_added: Vec<CellAdded>,
    pending_removed: Vec<CellRemoved>,
    pending_primary_changed: Vec<PrimaryCellChanged>,
    needs_activate: bool,
    /// The frames that a new primary cell is still held back
    /// ([`ActiveScenes::hold_back`]), and that cell.
    emptying: u8,
    held_back: Option<RenderCell>,
    /// The hidden cells that are seen through a doorway now.
    seen: BTreeSet<RenderCell>,
}

/// How many frames a new area's spawn waits behind the loading screen for
/// the area left to go. Its entities go in the first one. The render world,
/// which can be two frames behind, then lets go of what they drew with.
const EMPTYING_FRAMES: u8 = 4;

impl ActiveScenes {
    /// Allocates a monotonic, never-reused [`RenderCell`]. Uses the shared
    /// [`StreamSlotAllocator`] when available so render cells and M2 VRAM
    /// ledger slots share one unified monotonic ID space. A cell taken
    /// before the allocator existed, as the viewer's first scene is
    /// (`runtime`), is never handed out again: the allocator skips it.
    pub fn allocate_cell(&mut self, alloc: Option<&mut StreamSlotAllocator>) -> RenderCell {
        let slot = match alloc {
            Some(alloc) => {
                let mut s = alloc.allocate();
                while s.0 <= self.next_fallback_slot {
                    s = alloc.allocate();
                }
                self.next_fallback_slot = self.next_fallback_slot.max(s.0);
                s
            }
            None => {
                self.next_fallback_slot = self.next_fallback_slot.saturating_add(1).max(1);
                StreamSlot(self.next_fallback_slot)
            }
        };
        RenderCell(slot)
    }

    /// Returns the active primary [`RenderCell`], if any.
    pub fn primary_cell(&self) -> Option<RenderCell> {
        self.primary
    }

    /// Returns `true` if `cell` is currently registered in `ActiveScenes`.
    pub fn contains(&self, cell: RenderCell) -> bool {
        self.entries.contains_key(&cell)
    }

    /// Whether `cell` has its entities, and is not the cell that is shown.
    pub fn is_hidden(&self, cell: RenderCell) -> bool {
        let entry = self.entry(cell);
        entry.is_some_and(|entry| entry.state == CellRenderState::ResidentHidden)
    }

    /// Whether `cell` is seen through a doorway of the cell that is shown
    /// (`doorways`). Its state is still that of a hidden cell.
    pub fn is_seen(&self, cell: RenderCell) -> bool {
        self.seen.contains(&cell) && self.is_hidden(cell)
    }

    /// Whether any cell is seen through a doorway.
    pub fn sees_any(&self) -> bool {
        !self.seen.is_empty()
    }

    /// `seen` are the cells that are seen through a doorway from now on.
    pub fn see(&mut self, seen: BTreeSet<RenderCell>) {
        self.seen = seen;
    }

    /// The hidden cell with entities that has the scene of `sim_cell`.
    pub fn hidden_of(&self, sim_cell: sim::CellId) -> Option<RenderCell> {
        let mut hidden =
            (self.entries.values()).filter(|entry| entry.state == CellRenderState::ResidentHidden);
        let found = hidden.find(|entry| entry.sim_cell == Some(sim_cell))?;
        Some(found.cell)
    }

    /// Whether nobody sees `cell`, with or without its entities. Such a cell may
    /// be taken down at any time.
    pub fn is_unseen(&self, cell: RenderCell) -> bool {
        !self.is_seen(cell)
            && self.entry(cell).is_some_and(|entry| {
                matches!(
                    entry.state,
                    CellRenderState::ResidentHidden
                        | CellRenderState::PendingSpawn { hidden: true }
                )
            })
    }

    /// Whether a scene waits for its entities.
    pub fn is_spawning(&self) -> bool {
        let waits =
            |entry: &CellSceneEntry| matches!(entry.state, CellRenderState::PendingSpawn { .. });
        self.entries.values().any(waits)
    }

    /// Holds a new primary cell back for `EMPTYING_FRAMES` frames from the one
    /// that takes down the area left, so that two large areas are never in
    /// memory at once. Meanwhile there is no primary cell, as before the first
    /// area of a session: what is worked out once for each area still belongs
    /// to the one left, and must not be read with the rooms of the new one.
    /// Only a cell that is not spawned yet is held back, and only while a
    /// loading screen is up (`covered`), as no area is drawn meanwhile. Called
    /// once in every frame, right before the cells are spawned.
    pub fn hold_back(&mut self, covered: bool) {
        self.emptying = if !covered {
            0
        } else if self.pending_teardowns.iter().any(|left| left.immediate) {
            EMPTYING_FRAMES
        } else {
            self.emptying.saturating_sub(1)
        };
        if self.emptying == 0 {
            self.bring_back();
            return;
        }
        let waits = CellRenderState::PendingSpawn { hidden: false };
        let unspawned =
            |cell: &RenderCell| (self.entries.get(cell)).is_some_and(|e| e.state == waits);
        if let Some(cell) = self.primary.filter(unspawned) {
            self.primary = None;
            self.held_back = Some(cell);
        }
    }

    /// Makes the cell that is held back the primary one again. It counts as
    /// another change of the scene, for whoever looked at the first one while
    /// there was no primary cell.
    fn bring_back(&mut self) {
        self.emptying = 0;
        if let Some(cell) = self.held_back.take() {
            self.primary = Some(cell);
            self.bump_primary_rev();
        }
    }

    /// Whether a new area is held back while the one left goes
    /// ([`ActiveScenes::hold_back`]).
    pub fn is_emptying(&self) -> bool {
        self.held_back.is_some()
    }

    /// Returns the active primary cell's [`LoadedScene`], if any.
    pub fn primary(&self) -> Option<&LoadedScene> {
        let id = self.primary?;
        self.entries.get(&id).map(|e| e.scene.as_ref())
    }

    /// Mutably borrows the active primary cell's [`LoadedScene`] without
    /// bumping [`PrimarySceneRev`] (used by runtime spawns in `made.rs`,
    /// `wardrobe.rs`, and Studio live edits).
    pub fn primary_mut(&mut self) -> Option<&mut LoadedScene> {
        self.get_mut(self.primary?)
    }

    pub fn primary_entry(&self) -> Option<&CellSceneEntry> {
        let id = self.primary?;
        self.entries.get(&id)
    }

    pub fn primary_entry_mut(&mut self) -> Option<&mut CellSceneEntry> {
        let id = self.primary?;
        self.entries.get_mut(&id)
    }

    pub fn primary_root(&self) -> Option<Entity> {
        self.primary_entry().and_then(|e| e.root)
    }

    pub fn get(&self, cell: RenderCell) -> Option<&LoadedScene> {
        self.entries.get(&cell).map(|e| e.scene.as_ref())
    }

    pub fn scene_of(&self, cell: RenderCell) -> Option<&LoadedScene> {
        self.get(cell)
    }

    pub fn get_mut(&mut self, cell: RenderCell) -> Option<&mut LoadedScene> {
        self.entries.get_mut(&cell)?.content_mut()
    }

    pub fn entry(&self, cell: RenderCell) -> Option<&CellSceneEntry> {
        self.entries.get(&cell)
    }

    pub fn entry_mut(&mut self, cell: RenderCell) -> Option<&mut CellSceneEntry> {
        self.entries.get_mut(&cell)
    }

    pub fn root_of(&self, cell: RenderCell) -> Option<Entity> {
        self.entries.get(&cell).and_then(|e| e.root)
    }

    pub fn find_by_key(&self, key: &CellKey) -> Option<RenderCell> {
        self.entries
            .values()
            .find(|e| e.key.as_ref() == Some(key) && e.state != CellRenderState::Teardown)
            .map(|e| e.cell)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&RenderCell, &CellSceneEntry)> {
        self.entries.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&RenderCell, &mut CellSceneEntry)> {
        self.entries.iter_mut()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of currently resident (non-teardown) render cells.
    pub fn resident_count(&self) -> usize {
        self.entries
            .values()
            .filter(|e| e.state != CellRenderState::Teardown)
            .count()
    }

    /// The time in one frame for a view to add its own models to the scene that
    /// is shown. There is no limit while no other scene is there. The scene came
    /// behind a loading screen then, and not while the game ran.
    pub fn slice(&self) -> Slice {
        Slice::new(match self.resident_count() {
            0..=1 => Duration::MAX,
            _ => HardwareBudget::current().spawn_slice(),
        })
    }

    /// Whether another hidden resident cell may be admitted under `max_resident`
    /// (`HardwareBudget::max_resident_render_cells`), accounting for any
    /// `draining_cells` still draining in `CellTeardownQueue` (`M5`). A limit
    /// above the PR 1.3 standby guardrail (`1 + MAX_STANDBY_CELLS`) is an error.
    pub fn can_admit_hidden_with_draining(
        &self,
        max_resident: usize,
        draining_cells: usize,
    ) -> Result<bool, OutOfLimits> {
        let most = 1 + crate::preload::MAX_STANDBY_CELLS;
        let cap = within("the limit of resident render cells", max_resident, 1..=most)?;
        Ok(self.resident_count().saturating_add(draining_cells) < cap)
    }

    /// [`ActiveScenes::can_admit_hidden_with_draining`] with the cells that are
    /// taken down now.
    pub fn can_admit_hidden(&self, max_resident: usize) -> Result<bool, OutOfLimits> {
        let draining = self.pending_teardowns.len() + self.draining;
        self.can_admit_hidden_with_draining(max_resident, draining)
    }

    /// `CellTeardownQueue` takes `cells` cells down now.
    pub fn note_draining(&mut self, cells: usize) {
        self.draining = cells;
    }

    pub fn primary_rev(&self) -> u64 {
        self.primary_rev
    }

    pub fn structure_rev(&self) -> u64 {
        self.structure_rev
    }

    pub fn needs_activate(&self) -> bool {
        self.needs_activate
    }

    pub fn mark_activated(&mut self) {
        self.needs_activate = false;
    }

    /// Explicitly marks the primary cell as needing area-global re-activation
    /// (e.g. after Studio full scene rebuild).
    pub fn bump_primary_rev(&mut self) {
        self.primary_rev = self.primary_rev.wrapping_add(1).max(1);
        self.needs_activate = true;
    }

    /// Appends a runtime model to `cell` without reusing any index (`B2`) and
    /// without bumping `primary_rev` (`B5`).
    pub fn push_model(&mut self, cell: RenderCell, placed: Placed) -> Option<CellModelHandle> {
        let models = &mut self.get_mut(cell)?.models;
        let index = models.len();
        models.push(placed);
        Some(CellModelHandle { cell, index })
    }

    /// Looks up a placed model by its append-only [`CellModelHandle`].
    pub fn model(&self, handle: CellModelHandle) -> Option<&Placed> {
        self.entries
            .get(&handle.cell)
            .and_then(|e| e.scene.models.get(handle.index))
    }

    /// Mutably borrows a placed model by its [`CellModelHandle`] without
    /// bumping `primary_rev`.
    pub fn model_mut(&mut self, handle: CellModelHandle) -> Option<&mut Placed> {
        self.get_mut(handle.cell)?.models.get_mut(handle.index)
    }

    /// Classic single-cell / loading-screen swap: replaces the current primary
    /// cell with a new primary cell, queueing the departing primary cell (if
    /// any) for **immediate** synchronous teardown (`H4` — preserving Potato's
    /// 0-dormant peak VRAM behind the loading screen).
    pub fn replace_primary(
        &mut self,
        cell: RenderCell,
        key: Option<CellKey>,
        sim_cell: Option<sim::CellId>,
        scene: Box<LoadedScene>,
        origin_mm: [i64; 3],
    ) -> Option<RenderCell> {
        self.bring_back();
        let old = self.primary;
        if let Some(old_cell) = old {
            self.enqueue_removal(old_cell, true);
        }
        self.entries.insert(
            cell,
            CellSceneEntry {
                sim_cell,
                ..CellSceneEntry::new((cell, key), scene, origin_mm, false)
            },
        );
        self.primary = Some(cell);
        self.primary_rev = self.primary_rev.wrapping_add(1).max(1);
        self.structure_rev = self.structure_rev.wrapping_add(1).max(1);
        self.needs_activate = true;
        self.pending_added.push(CellAdded {
            cell,
            hidden: false,
        });
        self.pending_primary_changed.push(PrimaryCellChanged {
            old,
            new: Some(cell),
        });
        old
    }

    /// Spawns the primary cell's scene again, as a new cell with the same
    /// scene, place and simulation, and tears the old cell's entities down at
    /// once. A redo asks for it when it changed what the spawn reads
    /// (`redo`). `None` without a primary cell, and when the textures' pixels
    /// or the floor's stones were let go of (`is_pruned`), which the spawn
    /// needs.
    pub fn respawn_primary(
        &mut self,
        alloc: Option<&mut StreamSlotAllocator>,
    ) -> Option<RenderCell> {
        self.bring_back();
        let old = self.primary?;
        if self.entries.get(&old)?.is_pruned() {
            return None;
        }
        let mut entry = self.entries.remove(&old)?;
        let static_handles = entry
            .area_data
            .take()
            .map_or_else(Vec::new, |data| data.static_handles);
        self.pending_teardowns.push(PendingTeardown {
            cell: old,
            slot: old.slot(),
            root: entry.root.take(),
            static_handles,
            immediate: true,
        });
        self.pending_removed.push(CellRemoved { cell: old });
        let cell = self.allocate_cell(alloc);
        entry.cell = cell;
        entry.state = CellRenderState::PendingSpawn { hidden: false };
        self.entries.insert(cell, entry);
        self.primary = Some(cell);
        self.structure_rev = self.structure_rev.wrapping_add(1).max(1);
        self.bump_primary_rev();
        self.pending_added.push(CellAdded {
            cell,
            hidden: false,
        });
        self.pending_primary_changed.push(PrimaryCellChanged {
            old: Some(old),
            new: Some(cell),
        });
        Some(cell)
    }

    /// Mounts a neighbor cell in [`CellRenderState::PendingSpawn`] (`hidden: true`).
    /// Does **NOT** change `primary`, does **NOT** bump `primary_rev`, and does
    /// **NOT** touch any area-wide global (`B4`).
    pub fn mount_hidden(
        &mut self,
        cell: RenderCell,
        key: Option<CellKey>,
        scene: Box<LoadedScene>,
        origin_mm: [i64; 3],
    ) -> RenderCell {
        self.entries.insert(
            cell,
            CellSceneEntry::new((cell, key), scene, origin_mm, true),
        );
        self.structure_rev = self.structure_rev.wrapping_add(1).max(1);
        self.pending_added.push(CellAdded { cell, hidden: true });
        cell
    }

    /// Promotes an already-mounted cell to primary (`H6`). If
    /// `demote_old_to_hidden` is `true`, the previous primary stays resident
    /// with `DormantCell` + `Visibility::Hidden`; otherwise it is queued for
    /// teardown (`immediate_old_teardown`).
    pub fn promote_primary(
        &mut self,
        cell: RenderCell,
        sim_cell: Option<sim::CellId>,
        demote_old_to_hidden: bool,
        immediate_old_teardown: bool,
    ) -> Option<RenderCell> {
        if !self.entries.contains_key(&cell) {
            return None;
        }
        self.bring_back();
        let old = self.primary;
        if old == Some(cell) {
            if let Some(entry) = self.entries.get_mut(&cell)
                && sim_cell.is_some()
            {
                entry.sim_cell = sim_cell;
            }
            return old;
        }
        if let Some(old_cell) = old {
            if demote_old_to_hidden {
                if let Some(old_entry) = self.entries.get_mut(&old_cell) {
                    // One that was left before its entities were there gets them
                    // hidden.
                    old_entry.state = match old_entry.state {
                        CellRenderState::PendingSpawn { .. } => {
                            CellRenderState::PendingSpawn { hidden: true }
                        }
                        _ => CellRenderState::ResidentHidden,
                    };
                }
            } else {
                self.enqueue_removal(old_cell, immediate_old_teardown);
            }
        }
        if let Some(entry) = self.entries.get_mut(&cell) {
            if sim_cell.is_some() {
                entry.sim_cell = sim_cell;
            }
            entry.was_shown = true;
            entry.state = match entry.state {
                CellRenderState::PendingSpawn { .. } => {
                    CellRenderState::PendingSpawn { hidden: false }
                }
                _ => CellRenderState::Active,
            };
        }
        self.primary = Some(cell);
        self.primary_rev = self.primary_rev.wrapping_add(1).max(1);
        self.structure_rev = self.structure_rev.wrapping_add(1).max(1);
        self.needs_activate = true;
        self.pending_primary_changed.push(PrimaryCellChanged {
            old,
            new: Some(cell),
        });
        old
    }

    /// Removes `cell` from `ActiveScenes` and queues its entities + static
    /// texture handles for teardown (`immediate` overrides sliced policy).
    pub fn evict_cell(&mut self, cell: RenderCell, immediate: bool) -> bool {
        if !self.entries.contains_key(&cell) {
            return false;
        }
        if self.held_back == Some(cell) {
            self.bring_back();
        }
        let was_primary = self.primary == Some(cell);
        self.enqueue_removal(cell, immediate);
        if was_primary {
            self.primary = None;
            self.primary_rev = self.primary_rev.wrapping_add(1).max(1);
            self.needs_activate = true;
            self.pending_primary_changed.push(PrimaryCellChanged {
                old: Some(cell),
                new: None,
            });
        }
        true
    }

    /// Takes down `cell`, which nobody sees, because video memory is short. It
    /// alone takes `bytes` there, as far as they are known. The one that mounted
    /// it hears of it from [`ActiveScenes::take_turned_away`]. Returns whether
    /// the cell was there and unseen.
    pub fn turn_away(&mut self, cell: RenderCell, bytes: u64) -> bool {
        if !self.is_unseen(cell) {
            return false;
        }
        let Some(entry) = self.take_out(cell, false) else {
            return false;
        };
        let scene = if entry.was_shown {
            drop_off_thread(entry);
            None
        } else {
            Arc::into_inner(entry.scene).map(Box::new)
        };
        self.turned_away.insert(cell, TurnedAway { scene, bytes });
        true
    }

    /// The cells that were turned away since the last call.
    pub fn take_turned_away(&mut self) -> BTreeMap<RenderCell, TurnedAway> {
        std::mem::take(&mut self.turned_away)
    }

    fn enqueue_removal(&mut self, cell: RenderCell, immediate: bool) {
        // Taking a large scene apart takes several milliseconds. Behind a
        // loading screen its memory is freed at once, for the scene that comes
        // in.
        if let Some(entry) = self.take_out(cell, immediate)
            && !immediate
        {
            drop_off_thread(entry);
        }
    }

    /// Removes `cell`, and queues its entities for teardown.
    fn take_out(&mut self, cell: RenderCell, immediate: bool) -> Option<CellSceneEntry> {
        let mut entry = self.entries.remove(&cell)?;
        let area_data = entry.area_data.as_mut();
        let static_handles = area_data.map(|data| std::mem::take(&mut data.static_handles));
        self.pending_teardowns.push(PendingTeardown {
            cell,
            slot: cell.slot(),
            root: entry.root,
            static_handles: static_handles.unwrap_or(Vec::new()),
            immediate,
        });
        self.structure_rev = self.structure_rev.wrapping_add(1).max(1);
        self.pending_removed.push(CellRemoved { cell });
        Some(entry)
    }

    /// Returns `true` when there are queued teardown requests to drain.
    pub fn has_pending_teardowns(&self) -> bool {
        !self.pending_teardowns.is_empty()
    }

    /// Returns `true` when there are queued observability messages to flush.
    pub fn has_pending_messages(&self) -> bool {
        !self.pending_added.is_empty()
            || !self.pending_removed.is_empty()
            || !self.pending_primary_changed.is_empty()
    }

    /// Drains pending teardown requests into `CellTeardownQueue`.
    pub fn take_pending_teardowns(&mut self) -> Vec<PendingTeardown> {
        std::mem::take(&mut self.pending_teardowns)
    }

    /// Drains queued observability messages into Bevy's `MessageWriter`s.
    pub fn flush_messages(
        &mut self,
        added: &mut MessageWriter<CellAdded>,
        removed: &mut MessageWriter<CellRemoved>,
        primary_changed: &mut MessageWriter<PrimaryCellChanged>,
    ) {
        for msg in self.pending_added.drain(..) {
            added.write(msg);
        }
        for msg in self.pending_removed.drain(..) {
            removed.write(msg);
        }
        for msg in self.pending_primary_changed.drain(..) {
            primary_changed.write(msg);
        }
    }

    /// Hard clear used by `scene::uninstall()` on return to the menu.
    pub fn clear_all(&mut self) {
        self.bring_back();
        let old = self.primary;
        self.entries.clear();
        self.primary = None;
        self.seen.clear();
        self.pending_teardowns.clear();
        self.draining = 0;
        self.turned_away.clear();
        self.pending_added.clear();
        self.pending_removed.clear();
        self.pending_primary_changed.clear();
        self.needs_activate = false;
        if old.is_some() {
            self.primary_rev = self.primary_rev.wrapping_add(1).max(1);
            self.structure_rev = self.structure_rev.wrapping_add(1).max(1);
        }
    }
}

/// Option-returning `SystemParam` for reading the active primary scene (`H8`).
///
/// Guarantees that no system can panic when `ActiveScenes` is empty (e.g.
/// progressive render where `PreparedSim` finishes before `PreparedRender`)
/// and ensures `is_changed()` tracks [`PrimarySceneRev`] rather than
/// `ActiveScenes` mutations (`B5`).
#[derive(SystemParam)]
pub struct PrimaryScene<'w> {
    scenes: Option<Res<'w, ActiveScenes>>,
    rev: Option<Res<'w, PrimarySceneRev>>,
}

impl<'w> PrimaryScene<'w> {
    pub fn get(&self) -> Option<&LoadedScene> {
        self.scenes.as_deref().and_then(ActiveScenes::primary)
    }

    pub fn entry(&self) -> Option<&CellSceneEntry> {
        self.scenes.as_deref().and_then(ActiveScenes::primary_entry)
    }

    pub fn cell(&self) -> Option<RenderCell> {
        self.scenes.as_deref().and_then(ActiveScenes::primary_cell)
    }

    pub fn root(&self) -> Option<Entity> {
        self.scenes.as_deref().and_then(ActiveScenes::primary_root)
    }

    pub fn rev(&self) -> u64 {
        self.scenes
            .as_deref()
            .map_or(0, ActiveScenes::primary_rev)
            .max(self.rev.as_deref().map_or(0, |r| r.0))
    }

    /// True when the primary scene's revision resource changed this tick (never
    /// triggered by runtime `made`/`wardrobe`/Studio model or pixel mutations).
    pub fn is_changed(&self) -> bool {
        self.rev.as_ref().is_some_and(|r| r.is_changed())
    }

    /// Revision-based change check immune to Bevy's 2-frame message expiry and
    /// `run_if` skips (`H9`).
    pub fn changed_since(&self, last: &mut u64) -> bool {
        let now = self.rev();
        if now != *last {
            *last = now;
            true
        } else {
            false
        }
    }

    pub fn scenes(&self) -> Option<&ActiveScenes> {
        self.scenes.as_deref()
    }
}

/// Run condition replacing `resource_exists_and_changed::<SceneContent>`.
///
/// Fires ONLY when a primary cell exists AND [`PrimarySceneRev`] changed (or
/// lags behind `ActiveScenes::primary_rev()`).
pub fn primary_scene_changed(
    scenes: Option<Res<ActiveScenes>>,
    rev: Option<Res<PrimarySceneRev>>,
) -> bool {
    let Some(scenes) = scenes else {
        return false;
    };
    if scenes.primary().is_none() {
        return false;
    }
    match rev {
        Some(rev) => rev.is_changed() || rev.0 != scenes.primary_rev(),
        None => true,
    }
}

/// Run condition replacing `resource_exists::<SceneContent>`.
pub fn has_primary_scene(scenes: Option<Res<ActiveScenes>>) -> bool {
    scenes.is_some_and(|s| s.primary().is_some())
}

/// Syncs [`PrimarySceneRev`] with `ActiveScenes::primary_rev()` without
/// triggering `PrimarySceneRev` change detection when equal.
pub fn sync_primary_rev(scenes: Option<Res<ActiveScenes>>, rev: Option<ResMut<PrimarySceneRev>>) {
    let (Some(scenes), Some(mut rev)) = (scenes, rev) else {
        return;
    };
    let target = scenes.primary_rev();
    if rev.0 != target {
        rev.0 = target;
    }
}

/// Convenience helper for `World`-level callers (`session_flow`, `runtime`,
/// tests, probes) to replace the primary scene and immediately sync
/// [`PrimarySceneRev`].
pub fn set_primary_scene_world(world: &mut World, scene: Box<LoadedScene>) -> RenderCell {
    set_primary_scene_world_with_meta(world, scene, None, None)
}

/// Marker resource inserted by `ScenePlugin` / `init_streaming_resources`
/// indicating that `activate_area` owns syncing [`PrimarySceneRev`] once the
/// newly mounted primary cell finishes `spawn_cells` (`M2`). Without this
/// resource (pure `game`-crate unit tests), `set_primary_scene_world` syncs
/// `PrimarySceneRev` immediately.
#[derive(Resource, Default)]
pub struct DeferredPrimaryRev;

/// Replaces the primary scene on `world` with explicit cell metadata (`key`,
/// `sim_cell`) and updates [`PrimaryStreamSlot`]. Syncs [`PrimarySceneRev`]
/// immediately unless [`DeferredPrimaryRev`] is present (in which case
/// `activate_area` bumps it once `spawn_cells` completes).
pub fn set_primary_scene_world_with_meta(
    world: &mut World,
    scene: Box<LoadedScene>,
    key: Option<CellKey>,
    sim_cell: Option<sim::CellId>,
) -> RenderCell {
    let mut scenes = world
        .remove_resource::<ActiveScenes>()
        .unwrap_or_else(ActiveScenes::default);
    let cell = scenes.allocate_cell(
        world
            .get_resource_mut::<StreamSlotAllocator>()
            .as_deref_mut(),
    );
    scenes.replace_primary(cell, key, sim_cell, scene, [0, 0, 0]);
    let new_rev = scenes.primary_rev();
    let deferred = world.contains_resource::<DeferredPrimaryRev>();
    world.insert_resource(scenes);
    if let Some(mut primary_slot) = world.get_resource_mut::<crate::vram_pool::PrimaryStreamSlot>()
    {
        primary_slot.0 = cell.slot();
    }
    if !deferred {
        world.insert_resource(PrimarySceneRev(new_rev));
    }
    cell
}

/// Convenience helper for `Commands`-based callers (`sim_host`, `net_join`,
/// `kjk_studio`) to replace the primary scene and immediately sync
/// [`PrimarySceneRev`].
pub fn set_primary_scene_commands(commands: &mut Commands, scene: Box<LoadedScene>) {
    commands.queue(move |world: &mut World| {
        set_primary_scene_world(world, scene);
    });
}

// ---------------------------------------------------------------------------
// RenderOrigin — Opus-Hardened Floating-Origin Rebase Contract
// ---------------------------------------------------------------------------

/// Horizontal rebase snap step in millimetres (`72 m`).
///
/// Exact integer multiple of EVERY world-aligned horizontal grid in the engine:
/// - `DDGI_NEAR_SPACING.xz = 2.25 m` (`72 / 2.25 = 32` cells)
/// - `DDGI_FAR_SPACING.xz  = 8.0 m`  (`72 / 8.0  = 9` cells)
/// - `fog_grid::DROP_CELL_M = 8.0 m` (`72 / 8.0  = 9` cells)
/// - `fitted_lights::LAMP_TEXEL = 0.75 m` (`72 / 0.75 = 96` texels)
pub const ORIGIN_SNAP_XZ_MM: i64 = 72_000;

/// Vertical rebase snap step in millimetres (`24 m`, game +Z / Bevy +Y).
///
/// Exact integer multiple of EVERY world-aligned vertical grid in the engine:
/// - `DDGI_NEAR_SPACING.y  = 2.0 m`  (`24 / 2.0  = 12` cells)
/// - `DDGI_FAR_SPACING.y   = 4.0 m`  (`24 / 4.0  = 6` cells)
/// - `fog_grid::DROP_CELL_M = 8.0 m` (`24 / 8.0  = 3` cells)
/// - `fitted_lights::LAMP_TEXEL = 0.75 m` (`24 / 0.75 = 32` texels)
pub const ORIGIN_SNAP_Y_MM: i64 = 24_000;

/// DDGI near-cascade cells per `(72 m, 24 m, 72 m)` origin block.
pub const DDGI_NEAR_CELLS_PER_BLOCK: IVec3 = IVec3::new(32, 12, 32);
/// DDGI far-cascade cells per `(72 m, 24 m, 72 m)` origin block.
pub const DDGI_FAR_CELLS_PER_BLOCK: IVec3 = IVec3::new(9, 6, 9);

// Compile-time invariants verifying every world-aligned grid spacing divides
// the snap block cleanly (`L5`).
const _: () = {
    const DDGI_NEAR_XZ_MM: i64 = 2_250;
    const DDGI_NEAR_Y_MM: i64 = 2_000;
    const DDGI_FAR_XZ_MM: i64 = 8_000;
    const DDGI_FAR_Y_MM: i64 = 4_000;
    const FOG_DROP_CELL_MM: i64 = 8_000;
    const FITTED_LAMP_TEXEL_MM: i64 = 750;

    assert!(ORIGIN_SNAP_XZ_MM % DDGI_NEAR_XZ_MM == 0);
    assert!(ORIGIN_SNAP_Y_MM % DDGI_NEAR_Y_MM == 0);
    assert!(ORIGIN_SNAP_XZ_MM % DDGI_FAR_XZ_MM == 0);
    assert!(ORIGIN_SNAP_Y_MM % DDGI_FAR_Y_MM == 0);
    assert!(ORIGIN_SNAP_XZ_MM % FOG_DROP_CELL_MM == 0);
    assert!(ORIGIN_SNAP_Y_MM % FOG_DROP_CELL_MM == 0);
    assert!(ORIGIN_SNAP_XZ_MM % FITTED_LAMP_TEXEL_MM == 0);
    assert!(ORIGIN_SNAP_Y_MM % FITTED_LAMP_TEXEL_MM == 0);
    assert!(ORIGIN_SNAP_XZ_MM / DDGI_NEAR_XZ_MM == DDGI_NEAR_CELLS_PER_BLOCK.x as i64);
    assert!(ORIGIN_SNAP_Y_MM / DDGI_NEAR_Y_MM == DDGI_NEAR_CELLS_PER_BLOCK.y as i64);
    assert!(ORIGIN_SNAP_XZ_MM / DDGI_FAR_XZ_MM == DDGI_FAR_CELLS_PER_BLOCK.x as i64);
    assert!(ORIGIN_SNAP_Y_MM / DDGI_FAR_Y_MM == DDGI_FAR_CELLS_PER_BLOCK.y as i64);
};

/// How far the camera gets from the render origin before the origin follows, in
/// metres. At this distance a 32-bit float steps by a quarter of a millimetre.
/// The temporal filters keep their history (`temporal::keep_history`).
pub const ORIGIN_FOLLOWS_M: f64 = 4_000.0;

/// How near the middle of the area the camera is when the origin returns to it.
pub const ORIGIN_RETURNS_M: f64 = 3_000.0;

/// The two distances of this run, [`ORIGIN_FOLLOWS_M`] and [`ORIGIN_RETURNS_M`]. The environment
/// variable `KJK_ORIGIN_FOLLOWS_M` changes the first one for a check of pictures, and the second
/// one is three quarters of it then.
pub fn origin_distances() -> [f64; 2] {
    static ASKED: std::sync::OnceLock<[f64; 2]> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = std::env::var("KJK_ORIGIN_FOLLOWS_M").ok();
        let asked = asked.and_then(|metres| metres.parse::<f64>().ok());
        // Half a block is the shortest way that the origin moves.
        let asked = asked.filter(|metres| *metres >= ORIGIN_SNAP_XZ_MM as f64 / 1_000.0);
        asked.map_or([ORIGIN_FOLLOWS_M, ORIGIN_RETURNS_M], |metres| {
            [metres, metres * 0.75]
        })
    })
}

/// Floating-origin state (`L4`, `Seam 1`).
///
/// Inactive (`frame == None`, `enabled == false`, `origin_mm == [0, 0, 0]`,
/// `generation == 0`, `epoch == 0`) for classic KOTOR and local play within
/// ±2 km. Consumers compare `(epoch, generation)` against a `Local` instead of
/// relying on a single-frame boolean flag; `generation` stays strictly
/// monotonic even across [`Self::reset`], while `epoch` increments on frame
/// switches and resets so rebase consumers do not apply a phantom shift.
#[derive(Resource, ExtractResource, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[extract_app(bevy::render::RenderApp)]
pub struct RenderOrigin {
    /// Reference frame for `origin_mm`. `None` is the default flat world frame
    /// (distinct from `Some(sim::CellId(0))`, which is a real loaded module).
    pub frame: Option<sim::CellId>,
    /// Current shifted render origin in game-space millimetres (`[x, y, z]`, +Z up),
    /// expressed in [`Self::frame`].
    pub origin_mm: [i64; 3],
    /// Whether floating-origin rebasing is active.
    pub enabled: bool,
    /// Strictly monotonic counter incremented on every non-zero rebase, frame
    /// switch, or reset (never reset back to `0`).
    pub generation: u64,
    /// Monotonic discontinuity epoch incremented on [`Self::reset`] and on
    /// [`Self::enter_frame`] frame switches. Consumers that apply frame-to-frame
    /// translation deltas resync without shifting when `epoch` changes.
    pub epoch: u64,
    /// Most recent rebase delta in game-space millimetres (`new_origin - old_origin`).
    pub last_shift_mm: [i64; 3],
}

impl RenderOrigin {
    /// Snaps a raw game-space delta (mm, Z-up) to exact multiples of
    /// `(72_000, 72_000, 24_000)` mm using Euclidean division (`L3`) so
    /// negative offsets snap consistently without truncating toward zero.
    pub fn snap_shift_mm(delta_mm: [i64; 3]) -> [i64; 3] {
        [
            delta_mm[0].div_euclid(ORIGIN_SNAP_XZ_MM) * ORIGIN_SNAP_XZ_MM,
            delta_mm[1].div_euclid(ORIGIN_SNAP_XZ_MM) * ORIGIN_SNAP_XZ_MM,
            delta_mm[2].div_euclid(ORIGIN_SNAP_Y_MM) * ORIGIN_SNAP_Y_MM,
        ]
    }

    /// Snaps `raw_delta_mm` to the nearest grid block (rounding to nearest
    /// integer multiple via `div_euclid` after adding half a block) and applies
    /// the rebase. Returns `Some(shift_bevy)` if the snapped delta was non-zero.
    pub fn rebase_by_mm(&mut self, raw_delta_mm: [i64; 3]) -> Option<Vec3> {
        let snapped = [
            (raw_delta_mm[0] + ORIGIN_SNAP_XZ_MM / 2).div_euclid(ORIGIN_SNAP_XZ_MM)
                * ORIGIN_SNAP_XZ_MM,
            (raw_delta_mm[1] + ORIGIN_SNAP_XZ_MM / 2).div_euclid(ORIGIN_SNAP_XZ_MM)
                * ORIGIN_SNAP_XZ_MM,
            (raw_delta_mm[2] + ORIGIN_SNAP_Y_MM / 2).div_euclid(ORIGIN_SNAP_Y_MM)
                * ORIGIN_SNAP_Y_MM,
        ];
        if snapped == [0, 0, 0] {
            return None;
        }
        self.origin_mm[0] = self.origin_mm[0].saturating_add(snapped[0]);
        self.origin_mm[1] = self.origin_mm[1].saturating_add(snapped[1]);
        self.origin_mm[2] = self.origin_mm[2].saturating_add(snapped[2]);
        self.last_shift_mm = snapped;
        self.generation = self.generation.wrapping_add(1).max(1);
        Some(self.last_shift_bevy())
    }

    /// Moves the origin to the camera when the camera is more than
    /// [`ORIGIN_FOLLOWS_M`] from it. `camera` is where the camera is drawn, so
    /// it counts from the origin. Near the middle of the area the origin goes
    /// back to that middle. An area of the games never leaves it.
    pub fn follow_camera(&mut self, camera: Vec3) -> Option<Vec3> {
        self.follow_camera_within(camera, [ORIGIN_FOLLOWS_M, ORIGIN_RETURNS_M])
    }

    /// The same with other distances at which the origin follows and at which it returns, in
    /// metres.
    pub fn follow_camera_within(
        &mut self,
        camera: Vec3,
        [follows, returns]: [f64; 2],
    ) -> Option<Vec3> {
        let from_origin = game_to_bevy().inverse() * camera;
        let mm = |metres: f32| (f64::from(metres) * 1_000.0).round() as i64;
        let from_origin = from_origin.to_array().map(mm);
        let from_middle: [i64; 3] = std::array::from_fn(|i| self.origin_mm[i] + from_origin[i]);
        let within = |mm: [i64; 3], metres: f64| {
            let metres_of = |mm: i64| mm as f64 * 0.001;
            DVec3::from_array(mm.map(metres_of)).length() < metres
        };
        if self.origin_mm != [0; 3] && within(from_middle, returns) {
            return self.rebase_by_mm(self.origin_mm.map(|mm| -mm));
        }
        if within(from_origin, follows) {
            return None;
        }
        self.enabled = true;
        self.rebase_by_mm(from_origin)
    }

    /// Resets the origin back to `(None, [0, 0, 0])` (e.g. on `uninstall()`),
    /// preserving `enabled`, keeping `generation` strictly monotonic, and
    /// incrementing `epoch` so rebase consumers resync without applying a
    /// stale delta shift (`H2`).
    pub fn reset(&mut self) {
        self.frame = None;
        self.origin_mm = [0, 0, 0];
        self.last_shift_mm = [0, 0, 0];
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.generation = self.generation.wrapping_add(1).max(1);
    }

    /// Atomically switches the render origin's reference frame and starting
    /// coordinate (`Seam 1`). Increments `epoch` whenever `frame` changes so
    /// rebase consumers treat it as a discontinuity rather than a translation
    /// delta.
    pub fn enter_frame(&mut self, frame: Option<sim::CellId>, origin_mm: [i64; 3]) {
        let frame_changed = self.frame != frame;
        self.frame = frame;
        self.origin_mm = origin_mm;
        self.last_shift_mm = [0, 0, 0];
        if frame_changed {
            self.epoch = self.epoch.wrapping_add(1).max(1);
        }
        self.generation = self.generation.wrapping_add(1).max(1);
    }

    /// Follows [`Self::frame`], whose own origin moved
    /// (`sim::Universe::rebase_frame`). `way` leads from that frame as it was to
    /// the frame as it is now. The render origin moves by the same distance, so
    /// nothing that is drawn changes its place. This begins a new `epoch`,
    /// because the consumers have no shift to apply. The light probes, whose
    /// numbers count from the frame's origin, are lit anew.
    pub fn follow_frame(&mut self, way: sim::RigidXform) {
        for (mm, moved) in self.origin_mm.iter_mut().zip(way.delta_mm) {
            *mm = mm.saturating_add(moved);
        }
        self.last_shift_mm = [0, 0, 0];
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.generation = self.generation.wrapping_add(1).max(1);
    }

    /// Current origin in unshifted game-space metres (f64 for full precision),
    /// expressed in the root frame ([`Self::frame`]).
    pub fn origin_game_m_f64(&self) -> [f64; 3] {
        [
            self.origin_mm[0] as f64 * 0.001,
            self.origin_mm[1] as f64 * 0.001,
            self.origin_mm[2] as f64 * 0.001,
        ]
    }

    /// Current origin in game-space metres (f32), expressed in the root frame
    /// ([`Self::frame`]).
    pub fn origin_game_m(&self) -> Vec3 {
        if !self.enabled && self.origin_mm == [0, 0, 0] {
            return Vec3::ZERO;
        }
        let [x, y, z] = self.origin_game_m_f64();
        Vec3::new(x as f32, y as f32, z as f32)
    }

    /// Current origin in Bevy Y-up metres (`game (x, y, z) -> bevy (x, z, -y)`),
    /// expressed in the root frame ([`Self::frame`]).
    pub fn origin_bevy(&self) -> Vec3 {
        if !self.enabled && self.origin_mm == [0, 0, 0] {
            return Vec3::ZERO;
        }
        let [gx, gy, gz] = self.origin_game_m_f64();
        Vec3::new(gx as f32, gz as f32, (-gy) as f32)
    }

    /// Exact integer block coordinates in Bevy Y-up (`origin_bevy / (72, 24, 72)`),
    /// used by DDGI (`rt_gi.wesl`, `odyssey_ray_gi.wesl`, `ssr.wesl`) to keep
    /// toroidal probe slots and `cell_state.xyz` 100% invariant across rebases
    /// (`B6`).
    pub fn origin_blocks_bevy(&self) -> IVec3 {
        if self.origin_mm == [0, 0, 0] {
            return IVec3::ZERO;
        }
        let bx = self.origin_mm[0].div_euclid(ORIGIN_SNAP_XZ_MM);
        let by = self.origin_mm[2].div_euclid(ORIGIN_SNAP_Y_MM);
        let bz = (-self.origin_mm[1]).div_euclid(ORIGIN_SNAP_XZ_MM);
        IVec3::new(bx as i32, by as i32, bz as i32)
    }

    /// Most recent rebase shift in game-space metres.
    pub fn last_shift_game_m(&self) -> Vec3 {
        Vec3::new(
            (self.last_shift_mm[0] as f64 * 0.001) as f32,
            (self.last_shift_mm[1] as f64 * 0.001) as f32,
            (self.last_shift_mm[2] as f64 * 0.001) as f32,
        )
    }

    /// Most recent rebase shift in Bevy Y-up metres (`+D`, so rendered world
    /// positions shifted by `-D`).
    pub fn last_shift_bevy(&self) -> Vec3 {
        let gx = self.last_shift_mm[0] as f64 * 0.001;
        let gy = self.last_shift_mm[1] as f64 * 0.001;
        let gz = self.last_shift_mm[2] as f64 * 0.001;
        Vec3::new(gx as f32, gz as f32, (-gy) as f32)
    }

    /// Exact `i64` millimetre shift in Bevy Y-up metres from a previously
    /// observed `prev_origin_mm` to `self.origin_mm` (`M3`). Safe even when
    /// `rebase_by_mm` is called multiple times before a consumer system runs.
    pub fn delta_bevy_from(&self, prev_origin_mm: [i64; 3]) -> Vec3 {
        if self.origin_mm == prev_origin_mm {
            return Vec3::ZERO;
        }
        let dx = (self.origin_mm[0] - prev_origin_mm[0]) as f64 * 0.001;
        let dy = (self.origin_mm[1] - prev_origin_mm[1]) as f64 * 0.001;
        let dz = (self.origin_mm[2] - prev_origin_mm[2]) as f64 * 0.001;
        Vec3::new(dx as f32, dz as f32, (-dy) as f32)
    }

    /// Computes a cell root's shifted Bevy translation via exact `i64`
    /// subtraction before converting to metres (zero float drift even at
    /// `±10,000 km`).
    pub fn cell_root_translation(&self, cell_origin_mm: [i64; 3]) -> Vec3 {
        if !self.enabled && self.origin_mm == [0, 0, 0] && cell_origin_mm == [0, 0, 0] {
            return Vec3::ZERO;
        }
        let dx = (cell_origin_mm[0] - self.origin_mm[0]) as f64 * 0.001;
        let dy = (cell_origin_mm[1] - self.origin_mm[1]) as f64 * 0.001;
        let dz = (cell_origin_mm[2] - self.origin_mm[2]) as f64 * 0.001;
        Vec3::new(dx as f32, dz as f32, (-dy) as f32)
    }

    /// Precision-safe `f64`-modulo wrapped XZ phase offset in Bevy space
    /// (`[0, period_m)`) for periodic shader noise (water waves, foam, grass
    /// wind, puddles) so shaders remain invariant even at `±10,000 km` (`H3`).
    pub fn phase_offset_xz_f64(&self, period_m: f64) -> Vec2 {
        if period_m <= 0.0 || self.origin_mm == [0, 0, 0] {
            return Vec2::ZERO;
        }
        let bx = self.origin_mm[0] as f64 * 0.001;
        let bz = -(self.origin_mm[1] as f64 * 0.001);
        Vec2::new(
            bx.rem_euclid(period_m) as f32,
            bz.rem_euclid(period_m) as f32,
        )
    }

    /// Precision-safe signed `f64`-wrapped Bevy XYZ offset in `[-7200, +7200)`
    /// (`PERIOD = 14_400 m`, an exact common multiple of `72 m`, `24 m`, `32 m`,
    /// and `10 m`) for world-space procedural shader noise (`H3`, `M8`). Equals
    /// `origin_bevy()` verbatim for any origin within `±7.2 km` while staying
    /// sub-millimetre accurate in `f32` even at `±10,000 km`.
    pub fn wrapped_phase_bevy(&self) -> Vec4 {
        if self.origin_mm == [0, 0, 0] {
            return Vec4::ZERO;
        }
        const PERIOD: f64 = 14_400.0;
        let wrap =
            |v: f64| -> f32 { ((v + PERIOD * 0.5).rem_euclid(PERIOD) - PERIOD * 0.5) as f32 };
        let [gx, gy, gz] = self.origin_game_m_f64();
        Vec4::new(wrap(gx), wrap(gz), wrap(-gy), 0.0)
    }
}

/// Resolves the relative rigid transform (`(translation_bevy, frame_rotation)`)
/// from a cell's reference frame into [`RenderOrigin::frame`] (`Seam 1`).
///
/// Returns `None` when two distinct frames share no common transform graph
/// (the cell is not renderable in the current root frame).
pub trait FrameResolver {
    fn frame_xform(
        &self,
        cell_frame: Option<sim::CellId>,
        root_frame: Option<sim::CellId>,
    ) -> Option<(Vec3, Quat)>;
}

/// Default flat-world [`FrameResolver`] used before Milestone 4 moving frames.
///
/// Returns `Some((Vec3::ZERO, Quat::IDENTITY))` when `cell_frame == root_frame`
/// or either side is `None` (flat world), and `None` when two distinct
/// `Some(a) != Some(b)` frames have no common parent.
#[derive(Clone, Copy, Debug, Default)]
pub struct FlatFrames;

impl FrameResolver for FlatFrames {
    #[inline]
    fn frame_xform(
        &self,
        cell_frame: Option<sim::CellId>,
        root_frame: Option<sim::CellId>,
    ) -> Option<(Vec3, Quat)> {
        match (cell_frame, root_frame) {
            (a, b) if a == b => Some((Vec3::ZERO, Quat::IDENTITY)),
            (None, _) | (_, None) => Some((Vec3::ZERO, Quat::IDENTITY)),
            (Some(_), Some(_)) => None,
        }
    }
}

/// Live Bevy resource resolving relative rigid transforms between active cell
/// frames (`Seam 1` / `Seam 2`).
///
/// Defaults to [`FlatFrames`] semantics when no multi-cell frame graph is
/// registered; populated by Milestone 4's `Universe` coordinator when multiple
/// cells share a coordinate hierarchy.
#[derive(Resource, Clone, Debug, Default)]
pub struct ActiveFrameResolver {
    /// Optional per-cell `(parent, translation_game_m, frame_rotation)` entries.
    /// Empty in classic single-cell mode (zero lookup cost).
    pub frames: std::collections::BTreeMap<sim::CellId, (Option<sim::CellId>, [f64; 3], Quat)>,
}

impl ActiveFrameResolver {
    fn chain_to_root(&self, mut id: sim::CellId) -> Option<(sim::CellId, [f64; 3], Quat)> {
        let mut trans = [0.0f64; 3];
        let mut rot = Quat::IDENTITY;
        for _ in 0..32 {
            let &(parent, offset, q) = self.frames.get(&id)?;
            let rotated = rot * Vec3::new(trans[0] as f32, trans[1] as f32, trans[2] as f32);
            if rot == Quat::IDENTITY {
                trans[0] += offset[0];
                trans[1] += offset[1];
                trans[2] += offset[2];
            } else {
                trans[0] = offset[0] + f64::from(rotated.x);
                trans[1] = offset[1] + f64::from(rotated.y);
                trans[2] = offset[2] + f64::from(rotated.z);
            }
            rot = (q * rot).normalize();
            match parent {
                Some(p) => id = p,
                None => return Some((id, trans, rot)),
            }
        }
        None
    }
}

impl FrameResolver for ActiveFrameResolver {
    #[inline]
    fn frame_xform(
        &self,
        cell_frame: Option<sim::CellId>,
        root_frame: Option<sim::CellId>,
    ) -> Option<(Vec3, Quat)> {
        if self.frames.is_empty() {
            return FlatFrames.frame_xform(cell_frame, root_frame);
        }
        match (cell_frame, root_frame) {
            (a, b) if a == b => Some((Vec3::ZERO, Quat::IDENTITY)),
            (None, _) | (_, None) => Some((Vec3::ZERO, Quat::IDENTITY)),
            (Some(src), Some(dst)) => {
                let (root_a, pos_a, rot_a) = self.chain_to_root(src)?;
                let (root_b, pos_b, rot_b) = self.chain_to_root(dst)?;
                if root_a != root_b {
                    return None;
                }
                let inv_b = rot_b.inverse();
                let diff_game = [
                    pos_a[0] - pos_b[0],
                    pos_a[1] - pos_b[1],
                    pos_a[2] - pos_b[2],
                ];
                let diff_bevy = game_to_bevy()
                    * Vec3::new(
                        diff_game[0] as f32,
                        diff_game[1] as f32,
                        diff_game[2] as f32,
                    );
                Some((inv_b * diff_bevy, (inv_b * rot_a).normalize()))
            }
        }
    }
}

/// Rigid render-space placement of a mounted cell's root (`CellSceneRoot`,
/// `Seam 1`).
///
/// Keeps the cell's frame-to-frame rotation (`frame_rotation`, `Quat::IDENTITY`
/// in flat worlds) cleanly separated from the fixed Z-up-to-Y-up axis
/// conversion [`game_to_bevy()`] so every forward and inverse transform stays
/// exact under both flat and rotated moving frames (`B1`, `H1`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellRootXform {
    pub translation: Vec3,
    pub frame_rotation: Quat,
}

impl Default for CellRootXform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl CellRootXform {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        frame_rotation: Quat::IDENTITY,
    };

    /// Recovers a [`CellRootXform`] from a `CellSceneRoot`'s Bevy
    /// [`GlobalTransform`], factoring out the constant [`game_to_bevy()`] axis
    /// conversion (`H1`).
    #[inline]
    pub fn from_root_global(xf: &GlobalTransform) -> Self {
        let (_, rot, translation) = xf.to_scale_rotation_translation();
        let raw_frame = (rot * game_to_bevy().inverse()).normalize();
        let frame_rotation = if raw_frame.abs_diff_eq(Quat::IDENTITY, 1e-6)
            || raw_frame.abs_diff_eq(-Quat::IDENTITY, 1e-6)
        {
            Quat::IDENTITY
        } else {
            raw_frame
        };
        Self {
            translation,
            frame_rotation,
        }
    }

    #[inline]
    pub fn is_identity(self) -> bool {
        self.translation == Vec3::ZERO && self.frame_rotation == Quat::IDENTITY
    }

    /// Bevy [`Transform`] placed on `CellSceneRoot`: preserves the `-90° X`
    /// [`game_to_bevy()`] child-space axis conversion (`B1`).
    #[inline]
    pub fn to_transform(self) -> Transform {
        Transform {
            translation: self.translation,
            rotation: self.frame_rotation * game_to_bevy(),
            scale: Vec3::ONE,
        }
    }

    /// Converts a render-space Bevy position into cell-local game space (+Z up).
    #[inline]
    pub fn to_cell_local_game(self, render_pos: Vec3) -> Vec3 {
        let local_bevy = if self.frame_rotation == Quat::IDENTITY {
            render_pos - self.translation
        } else {
            self.frame_rotation.inverse() * (render_pos - self.translation)
        };
        game_to_bevy().inverse() * local_bevy
    }

    /// Converts a cell-local game-space position (+Z up) into render-space Bevy.
    #[inline]
    pub fn to_render_pos(self, cell_local_game: Vec3) -> Vec3 {
        let local_bevy = game_to_bevy() * cell_local_game;
        if self.frame_rotation == Quat::IDENTITY {
            self.translation + local_bevy
        } else {
            self.translation + self.frame_rotation * local_bevy
        }
    }

    /// Rigid inverse matrix mapping a render-space Bevy child matrix into
    /// cell-local Bevy space (for BLAS-invariant `RoomDraw`/`PropDraw`
    /// placement in `ray_structures.rs`).
    #[inline]
    pub fn to_cell_local_bevy_mat(self) -> Mat4 {
        if self.is_identity() {
            Mat4::IDENTITY
        } else if self.frame_rotation == Quat::IDENTITY {
            Mat4::from_translation(-self.translation)
        } else {
            Mat4::from_rotation_translation(self.frame_rotation, self.translation).inverse()
        }
    }

    /// Rigid matrix mapping cell-local Bevy space back into render-space Bevy
    /// (for TLAS instance transforms in `ray_structures.rs`).
    #[inline]
    pub fn to_tlas_mat(self) -> Mat4 {
        if self.is_identity() {
            Mat4::IDENTITY
        } else if self.frame_rotation == Quat::IDENTITY {
            Mat4::from_translation(self.translation)
        } else {
            Mat4::from_rotation_translation(self.frame_rotation, self.translation)
        }
    }
}

/// Computes a cell's rigid [`CellRootXform`] relative to `origin` through
/// `frames` (`Seam 1`). Every cell-root writer and inverse consumer routes
/// through this helper so moving frames in Milestone 4 require zero scatter
/// edits.
pub fn cell_root_xform(
    cell_frame: Option<sim::CellId>,
    cell_origin_mm: [i64; 3],
    origin: &RenderOrigin,
    frames: &impl FrameResolver,
) -> Option<CellRootXform> {
    let (frame_trans, frame_rot) = frames.frame_xform(cell_frame, origin.frame)?;
    let translation = if frame_rot == Quat::IDENTITY && frame_trans == Vec3::ZERO {
        // Exact `i64` millimetre subtraction for flat/same-frame cells (zero
        // float drift even at `±10,000 km`).
        origin.cell_root_translation(cell_origin_mm)
    } else {
        let cell_in_own_frame = RenderOrigin::default().cell_root_translation(cell_origin_mm);
        frame_trans + frame_rot * cell_in_own_frame - origin.origin_bevy()
    };
    Some(CellRootXform {
        translation,
        frame_rotation: frame_rot,
    })
}

/// Convenience helper returning the full Bevy [`Transform`] for `CellSceneRoot`
/// (preserving `frame_rotation * game_to_bevy()`).
pub fn cell_root_transform(
    cell_frame: Option<sim::CellId>,
    cell_origin_mm: [i64; 3],
    origin: &RenderOrigin,
    frames: &impl FrameResolver,
) -> Option<Transform> {
    cell_root_xform(cell_frame, cell_origin_mm, origin, frames).map(CellRootXform::to_transform)
}

/// Converts a game-space point in the root frame ([`RenderOrigin::frame`],
/// metres, +Z up) into shifted Bevy render space (metres, +Y up) using
/// `origin` (`B8`, `L2`). Zero-cost identity when `origin` is `None` or
/// inactive at `[0, 0, 0]`.
#[inline]
pub fn to_bevy_world(game_m: Vec3, origin: Option<&RenderOrigin>) -> Vec3 {
    let local_game = match origin {
        Some(o) if o.enabled || o.origin_mm != [0, 0, 0] => game_m - o.origin_game_m(),
        _ => game_m,
    };
    game_to_bevy() * local_game
}

/// [`to_bevy_world`] for a place that is known to more digits than a 32-bit
/// float has. It is subtracted from the origin before it is made shorter.
pub fn to_bevy_exact(game_m: DVec3, origin: Option<&RenderOrigin>) -> Vec3 {
    let origin = origin.map_or([0.0; 3], RenderOrigin::origin_game_m_f64);
    game_to_bevy() * (game_m - DVec3::from_array(origin)).as_vec3()
}

/// Converts a shifted Bevy render-space point (metres, +Y up) back into
/// unshifted game-space coordinates in the root frame ([`RenderOrigin::frame`],
/// metres, +Z up) using `origin` (`B8`, `L2`).
#[inline]
pub fn to_game_world(bevy_m: Vec3, origin: Option<&RenderOrigin>) -> Vec3 {
    let local_game = game_to_bevy().inverse() * bevy_m;
    match origin {
        Some(o) if o.enabled || o.origin_mm != [0, 0, 0] => local_game + o.origin_game_m(),
        _ => local_game,
    }
}
