//! The scene's acceleration structures (`docs/LIGHTING-PLAN.md`, steps 6c
//! and 6d). A shader traces rays against them with a ray query. Under
//! Shadows at Ultra, each light's shadow is one ray toward the light
//! (`odyssey_ray_shadows.wesl`'s `ray_visibility`). The debug view `KJK_SHADOW_DEBUG=5`
//! also traces rays against them (`ray_debug`).
//!
//! The structures can be built on a card that offers ray queries
//! (`WgpuFeatures::EXPERIMENTAL_RAY_QUERY`, `RayQueries::available`). The
//! Odyssey material's layout and Bevy's buffers are then made for them when
//! the plugins finish (`available`). They are built and traced only while Shadows is at Ultra
//! and the anti-aliasing is TAA or DLSS (`RayQueries::traced`). Under MSAA,
//! Ultra draws as High does. `KJK_RAYS=on` makes a run use Ultra whatever
//! Shadows says. With `KJK_RAYS=off` the render device is made without ray
//! queries (`runtime`), so a run acts as a card that has none, and Ultra
//! draws as High does.
//!
//! A bottom-level structure holds triangles. There are four kinds.
//!
//! - A casting character's skinned mesh or shadow mesh gets one built from
//!   the vertices the skin-once pass places in the world (`skin_once`). It
//!   is built anew on each frame in which a character moved, because wgpu
//!   29 cannot refit a structure. The tile pass lists these meshes
//!   (`shadow_tiles::RayPiece`).
//! - A mesh with no skin that moves gets one of its own, built once from
//!   Bevy's own vertex buffer in the mesh's own frame. A character's weapon
//!   or helmet is such a mesh. So is a placeable's or a door's mesh while it
//!   moves or for `SETTLE_FRAMES` frames after it appeared or stopped. Their
//!   instances carry the mesh's place in the world, written each frame.
//! - The placeables' casting meshes that stand still share merged
//!   structures (`MergedProps`), and the doors' meshes that stand still
//!   share merged structures of their own. Each mesh is one geometry of a
//!   merged structure, placed in the world by its own matrix. A merged
//!   structure is built again only when a mesh in it goes, moves or changes
//!   its mesh, or when meshes that stood still for `SETTLE_FRAMES` frames
//!   are not in it yet. A door that opens makes its doors' structure be
//!   built twice, as it starts and after it stops. The placeables' structure
//!   is not built again then.
//! - An area's room meshes that write depth share merged structures too,
//!   with a geometry for each mesh (`RayRoom`, `MergedRooms`). They are
//!   made ready over several frames (`RoomBuild`). Skies,
//!   backdrops and see-through meshes are left out (`scene`'s
//!   `Spawner::walled`). The merged structures are built again only once
//!   the list of room meshes has stayed the same for `STABLE_FRAMES`
//!   frames. The old ones are traced until all the new ones are built. When no mesh of the old ones
//!   is listed any more, the area was left, and they are dropped at once.
//!   A room mesh that the area's animation moves, such as a turning fan, is
//!   left out of the list once it has moved `STABLE_FRAMES` frames after it
//!   was first seen. Otherwise the list would change on every frame, and the
//!   structures would never be built.
//!
//! wgpu 29 walks every instance of the top-level structure each time a pass
//! sets a bind group that holds it, at the frame's submit. The Odyssey
//! material's bind group holds it, and a frame sets a few hundred of them.
//! So the count of instances is what the merged structures keep small.
//!
//! One top-level structure holds an instance of each, and is built each
//! frame. An instance's 24-bit number holds its owner's model number in
//! bits 0 to 9, the character's place among the casters (`shadows`'s
//! `ShadowList::casters`) in bits 10 to 15, bit 16 for a placeable or a
//! door, and bit 17 for a door. A merged structure of placeables or doors
//! has bit 19, and its low 16 bits tell where its geometries' numbers start
//! in the numbers buffer (`RayStructures::numbers`). Each geometry's number
//! there is what the mesh's own instance would carry. A merged structure of
//! rooms has bit 18. Characters have mask 1, placeables and doors have mask 5
//! (`1 | 4`), and rooms have mask 2. A lamp's or the sun's ray traces mask 1
//! alone (hitting characters, placeables, and doors, never rooms). A fight's
//! light traces mask 3 so walls stop it (step 6e). DDGI probe rays trace mask
//! 6 (`2 | 4`) to hit rooms, placeables, and doors while skipping characters.
//! The Odyssey material binds the top-level structure at binding 17 and the
//! numbers buffer at binding 18 (`material`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use bevy::mesh::skinning::SkinnedMesh;
use bevy::pbr::MeshMaterial3d;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::mesh::allocator::{MeshAllocator, MeshAllocatorSettings};
use bevy::render::mesh::{RenderMesh, RenderMeshBufferInfo};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    AccelerationStructureFlags, AccelerationStructureGeometryFlags,
    AccelerationStructureUpdateMode, Blas, BlasBuildEntry, BlasGeometries,
    BlasGeometrySizeDescriptors, BlasTriangleGeometry, BlasTriangleGeometrySizeDescriptor, Buffer,
    BufferDescriptor, BufferId, BufferInitDescriptor, BufferUsages, CommandEncoderDescriptor,
    CreateBlasDescriptor, CreateTlasDescriptor, Tlas, TlasInstance, VertexFormat,
};
use bevy::render::renderer::{
    RenderAdapterInfo, RenderContext, RenderDevice, RenderGraph, RenderGraphSystems, RenderQueue,
};
use bevy::render::settings::{Backends, WgpuFeatures};
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::{Extract, ExtractSchedule, MainWorld, RenderApp};

use crate::material::OdysseyMaterial;
use crate::shadow_tiles::{ModelMeshes, RayPlaced, Ready};
use crate::skin_once::{self, SkinOnce};
use kjk_game::render_options::{RayQueries, asked};
use kjk_game::vram_pool::StreamSlot;

#[cfg(feature = "probes")]
mod room_probe;
#[cfg(feature = "probes")]
pub use room_probe::room_probes;

/// Sentinel room index written into `room_geoms` for non-primary streaming
/// slots (`M10`) so neighbor-cell room indices never collide with the primary
/// cell's fitted-light grid (`rt_gi.wesl`'s `NO_ROOM = 255`).
const NO_ROOM: u8 = 255;

/// Coalescing free-list range allocator used to sub-allocate contiguous index
/// slices inside fixed GPU tables (`numbers`, etc.) across streaming slots
/// without fragmenting or overwriting other slots' live ranges.
#[derive(Debug, Clone)]
pub struct RangeAllocator {
    capacity: u32,
    free: Vec<(u32, u32)>,
}

impl RangeAllocator {
    pub fn new(capacity: u32) -> Self {
        let free = if capacity > 0 {
            vec![(0, capacity)]
        } else {
            Vec::new()
        };
        Self { capacity, free }
    }

    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    pub fn reset(&mut self) {
        self.free.clear();
        if self.capacity > 0 {
            self.free.push((0, self.capacity));
        }
    }

    pub fn alloc(&mut self, len: u32) -> Option<u32> {
        if len == 0 {
            return Some(0);
        }
        let pos = self.free.iter().position(|&(_, flen)| flen >= len)?;
        let (start, flen) = self.free[pos];
        if flen == len {
            self.free.remove(pos);
        } else {
            self.free[pos] = (start + len, flen - len);
        }
        Some(start)
    }

    pub fn free(&mut self, offset: u32, len: u32) {
        if len == 0 {
            return;
        }
        let end = offset.saturating_add(len);
        let idx = self.free.partition_point(|&(s, _)| s < offset);
        self.free.insert(idx, (offset, len));
        // Coalesce with next block if adjacent.
        if idx + 1 < self.free.len() {
            let (next_s, next_l) = self.free[idx + 1];
            if end == next_s {
                self.free[idx].1 = self.free[idx].1.saturating_add(next_l);
                self.free.remove(idx + 1);
            }
        }
        // Coalesce with previous block if adjacent.
        if idx > 0 {
            let (prev_s, prev_l) = self.free[idx - 1];
            if prev_s.saturating_add(prev_l) == self.free[idx].0 {
                let cur_l = self.free[idx].1;
                self.free[idx - 1].1 = prev_l.saturating_add(cur_l);
                self.free.remove(idx);
            }
        }
    }

    pub fn grow(&mut self, new_capacity: u32) {
        if new_capacity <= self.capacity {
            return;
        }
        let old = self.capacity;
        self.capacity = new_capacity;
        self.free(old, new_capacity - old);
    }

    pub fn free_total(&self) -> u32 {
        self.free.iter().map(|&(_, l)| l).sum()
    }

    pub fn allocated_total(&self) -> u32 {
        self.capacity.saturating_sub(self.free_total())
    }

    pub fn free_block_count(&self) -> usize {
        self.free.len()
    }
}

/// 3D Morton (Z-order) spatial key for sorting static room meshes within a
/// `StreamSlot` before chunking at `geometries_per`, keeping BLAS bounding
/// boxes spatially tight (`H6`).
pub fn spatial_sort_key(pos: Vec3) -> u64 {
    fn spread(v: u32) -> u64 {
        let mut x = u64::from(v & 0x001f_ffff);
        x = (x | (x << 32)) & 0x001f_0000_0000_ffff;
        x = (x | (x << 16)) & 0x001f_0000_ff00_00ff;
        x = (x | (x << 8)) & 0x100f_00f0_0f00_f00f;
        x = (x | (x << 4)) & 0x10c3_0c30_c30c_30c3;
        x = (x | (x << 2)) & 0x1249_2492_4924_9249;
        x
    }
    let quant = |c: f32| -> u32 {
        if !c.is_finite() {
            return 0;
        }
        ((c.clamp(-1_000_000.0, 1_000_000.0) + 1_000_000.0) as u32) & 0x001f_ffff
    };
    spread(quant(pos.x)) | (spread(quant(pos.y)) << 1) | (spread(quant(pos.z)) << 2)
}

/// Priority category for deterministic TLAS instance packing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TlasKind {
    Character = 0,
    PropOrDoor = 1,
    Room = 2,
}

/// Candidate TLAS instance tagged with its owning `StreamSlot` and priority.
#[derive(Debug, Clone)]
pub struct TlasCandidate<T> {
    pub slot: StreamSlot,
    pub kind: TlasKind,
    pub tie_break: u64,
    pub payload: T,
}

/// Packs candidate TLAS instances deterministically up to `limit`, strictly
/// prioritizing ALL instances of `primary` (Characters -> Props/Doors -> Rooms)
/// ahead of ANY neighbor-slot instance (Characters -> Props/Doors -> Rooms by
/// ascending `StreamSlot`). Single-slot scenes preserve exact `origin/main`
/// ordering. Returns `(kept, dropped_count)`.
pub fn pack_tlas_instances<T>(
    primary: StreamSlot,
    mut candidates: Vec<TlasCandidate<T>>,
    limit: usize,
) -> (Vec<T>, usize) {
    candidates.sort_by_key(|c| {
        let is_neighbor = u8::from(c.slot != primary);
        (is_neighbor, c.kind, c.slot, c.tie_break)
    });
    let dropped = candidates.len().saturating_sub(limit);
    candidates.truncate(limit);
    let kept = candidates.into_iter().map(|c| c.payload).collect();
    (kept, dropped)
}

/// The most instances the top-level structure holds. A mesh past them is
/// left out, and the dump counts it (`dropped`). The structure is made
/// once at this size, because the material's bind groups hold it. The
/// rooms come last, so a room is left out before a character.
const INSTANCES: usize = 4096;

/// The most geometries one merged room structure holds. A larger area's rooms
/// get more than one merged structure.
const GEOMETRIES: usize = 1024;

/// The most geometries one merged placeable chunk holds. Smaller chunks ensure
/// a moving or despawned placeable only rebuilds its own chunk instead of every
/// placeable in the area.
const PROP_CHUNK_GEOMETRIES: usize = 192;

/// The most geometries one merged door chunk holds. Merging settled doors into
/// 64-geometry chunks keeps TLAS instance counts tiny (e.g., ~7 instances for
/// 400 temple door meshes) while limiting a door open/close rebuild to one
/// small chunk.
const DOOR_CHUNK_GEOMETRIES: usize = 64;

/// The numbers buffer's length. A placeable's or door's mesh past its region
/// keeps an instance of its own.
const NUMBERS: usize = 8192;

/// Capacity of the merged-room geometry metadata table (`room_geoms`, 8 bytes/entry).
const ROOM_GEOMS: usize = 8192;

/// How many triangles' surfaces one frame writes into the triangle table for
/// a new room structure (12 bytes each). An area of 663,000 triangles took
/// 43 ms in one frame when it was packed and written at once.
const ROOM_ROWS_PER_FRAME: u32 = 65_536;

/// Initial capacity (in triangles) of the per-triangle room surface table (`room_tris`, 12 bytes/tri).
const INITIAL_ROOM_TRIS: usize = 131_072;

/// Bytes per GPU triangle record (`RayTri`: 3 x `u32` = 12 bytes).
const ROOM_TRI_BYTES: u64 = 12;

/// The doors' numbers start here in the numbers buffer. The placeables'
/// come before them.
const DOOR_NUMBERS_FROM: usize = 6144;

/// The bytes of a geometry's matrix: three rows of four floats.
const MATRIX_BYTES: u64 = 48;

/// The rooms' merged structures are built again only after the list of
/// room meshes has stayed the same for this many frames. An area's rooms
/// come a few at a time while it streams in.
const STABLE_FRAMES: u32 = 30;

/// A placeable's mesh joins a merged chunk only after it has stood still for
/// this many frames. New settled meshes are merged at most once in this many
/// frames.
const SETTLE_FRAMES: u32 = 30;

/// A mesh with no skin keeps its structure this many frames after it was
/// last shown. A door or a placeable shown again within them is not built
/// again.
const KEEP_FRAMES: u32 = 600;

/// A character's posed or swayed structure stays cached this many frames after
/// the character was last listed, so brief frustum-edge culling never drops
/// and recreates its BLAS.
const KEEP_POSED_FRAMES: u32 = 600;

/// Bit 16 of an instance's number: a placeable or a door.
const PROP: u32 = 1 << 16;

/// Bit 17 of an instance's number: a door. A door casts no shadow from a
/// lamp or the sun under Ultra, as it gets no box under the other settings.
/// A closed door stops a fight's light (step 6e).
const DOOR: u32 = 1 << 17;

/// Bit 18 of an instance's number: a merged structure of room meshes.
const ROOM: u32 = 1 << 18;

/// Bit 19 of an instance's number: a merged structure of placeables' or
/// doors' meshes. Its low 16 bits are where its geometries' numbers start
/// in the numbers buffer.
const MERGED: u32 = 1 << 19;

/// The mask of the characters' instances (and, combined with `PROP_MASK`,
/// placeables and doors).
const MASK: u8 = 1;

/// The mask of the rooms' instances.
const ROOM_MASK: u8 = 2;

/// Extra mask bit carried by placeables and doors (`MASK | PROP_MASK = 5`) so
/// DDGI probe rays (`mask = 6`) trace rooms, placeables, and doors while
/// skipping characters.
const PROP_MASK: u8 = 4;

/// Extra mask bit carried by doors (`MASK | PROP_MASK | DOOR_MASK = 13`) so
/// combat shadow rays with no nearby caster or placeable trace a single
/// hardware-opaque query against `ROOM_MASK | DOOR_MASK` (`10`).
const DOOR_MASK: u8 = 8;

/// Base mask bit carried only by characters (`bits 4..=7`, 4 buckets indexed
/// by `caster_slot & 3` combined with `MASK` -> `0x11, 0x21, 0x41, 0x81`).
/// Splitting characters across 4 hardware TLAS mask buckets lets shadow rays
/// skip ~75% of non-eligible characters in hardware BVH traversal before
/// entering their BLAS or candidate intersection callbacks, while `RAY_WALLS`
/// (`3`) still hits all characters via `MASK`.
const CHAR_MASK: u8 = 16;

/// Render-side streaming slot owner for a ray-traced room mesh or prop/door
/// model root (`B4`, `M6`). Unmarked entities default to [`PrimaryRaySlot`].
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RaySlot(pub StreamSlot);

/// Active primary streaming slot extracted to the render world for TLAS
/// priority and default ownership of unmarked runtime entities.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PrimaryRaySlot(pub StreamSlot);

/// On a door's model root. Its meshes get structures as a placeable's do.
#[derive(Component, Clone, Copy, Debug)]
pub struct DoorModel;

/// One casting mesh of a placeable or a door: its owning slot, mesh, where it
/// is placed, and its instance's number. All prop/door geometries are built
/// non-opaque (`AccelerationStructureGeometryFlags::empty()`) so shadow rays
/// can filter candidates in `ray_blocks` without `RAY_FLAG_FORCE_NO_OPAQUE`.
#[derive(Clone, Copy, Debug)]
struct PropDraw {
    slot: StreamSlot,
    mesh: AssetId<Mesh>,
    placed: Mat4,
    number: u32,
}

/// The placeables' and doors' meshes the main world lists each frame. The
/// render world swaps it for its own, so the list is never copied.
#[derive(Resource, Default)]
struct RayProps(Vec<PropDraw>);

/// On a room's mesh that is merged into the rooms' acceleration
/// structures, with the room's number (`scene`'s `Spawner::walled`). A wall,
/// a floor or a pillar of it then stops a fight's light under Ultra. Every
/// room mesh is merged alike, so the room's number is not read.
#[derive(Component, Clone, Copy, Debug)]
pub struct RayRoom(pub usize);

/// Local-space per-triangle surface metadata for a static room mesh (`RayTriSurface`).
///
/// Packed on upload into 12-byte GPU `RayTri` records (`w0 = srgb8 albedo + flags`,
/// `w1 = rgb9e5 HDR linear emission`, `w2 = octahedral world normal`).
#[derive(Clone, Copy, Debug)]
pub struct RayTriLocal {
    pub albedo_flags: u32,
    pub emissive_rgb9e5: u32,
    pub local_normal: [f32; 3],
}

/// Attached alongside `RayRoom` so `settle_rooms` can upload per-triangle albedo,
/// emission, and true geometric normals without enabling `ALLOW_RAY_HIT_VERTEX_RETURN`.
#[derive(Component, Clone)]
pub struct RayTriSurface(pub Arc<Vec<RayTriLocal>>);

/// Packs linear RGB albedo (`[0..1]`) as sRGB8 in the low 24 bits and `has_emissive` in bit 24.
pub fn pack_albedo_flags(linear_rgb: [f32; 3], has_emissive: bool) -> u32 {
    let ch = |v: f32| -> u32 {
        let s = v.clamp(0.0, 1.0).powf(1.0 / 2.2);
        (s * 255.0).round().clamp(0.0, 255.0) as u32
    };
    ch(linear_rgb[0])
        | (ch(linear_rgb[1]) << 8)
        | (ch(linear_rgb[2]) << 16)
        | (u32::from(has_emissive) << 24)
}

/// Packs non-negative HDR linear RGB radiance into standard shared-exponent RGB9E5.
pub fn pack_rgb9e5(rgb: [f32; 3]) -> u32 {
    let r = if rgb[0].is_finite() {
        rgb[0].clamp(0.0, 65408.0)
    } else {
        0.0
    };
    let g = if rgb[1].is_finite() {
        rgb[1].clamp(0.0, 65408.0)
    } else {
        0.0
    };
    let b = if rgb[2].is_finite() {
        rgb[2].clamp(0.0, 65408.0)
    } else {
        0.0
    };
    let max_c = r.max(g).max(b);
    if max_c < 1e-7 {
        return 0;
    }
    let mut exp_shared = (max_c.log2().floor() as i32 + 16).clamp(0, 31) as u32;
    let mut denom = 2.0f32.powi(exp_shared as i32 - 24);
    if (max_c / denom).round() as u32 >= 512 && exp_shared < 31 {
        exp_shared += 1;
        denom *= 2.0;
    }
    let rm = (r / denom).round().clamp(0.0, 511.0) as u32;
    let gm = (g / denom).round().clamp(0.0, 511.0) as u32;
    let bm = (b / denom).round().clamp(0.0, 511.0) as u32;
    rm | (gm << 9) | (bm << 18) | (exp_shared << 27)
}

/// Encodes a unit world-space normal into 2x16-bit octahedral snorm (`pack2x16snorm` layout).
pub fn pack_oct_normal(n: Vec3) -> u32 {
    let n = if n.length_squared() > 1e-8 {
        n.normalize()
    } else {
        Vec3::Y
    };
    let s = n.x.abs() + n.y.abs() + n.z.abs();
    let mut p = Vec2::new(n.x, n.y) / s.max(1e-6);
    if n.z < 0.0 {
        let sx = if p.x >= 0.0 { 1.0 } else { -1.0 };
        let sy = if p.y >= 0.0 { 1.0 } else { -1.0 };
        p = Vec2::new((1.0 - p.y.abs()) * sx, (1.0 - p.x.abs()) * sy);
    }
    let q = |v: f32| -> u32 { (v.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16 as u32 };
    q(p.x) | (q(p.y) << 16)
}

/// One room mesh: its mesh, where it is placed, its room index, and optional per-triangle surface data.
#[derive(Clone)]
struct RoomDraw {
    mesh: AssetId<Mesh>,
    placed: Mat4,
    room: u8,
    tris: Option<Arc<Vec<RayTriLocal>>>,
}

impl PartialEq for RoomDraw {
    fn eq(&self, other: &Self) -> bool {
        self.mesh == other.mesh
            && self.placed == other.placed
            && self.room == other.room
            && match (&self.tris, &other.tris) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

/// Per-slot room draw list and monotonic generation (`M6`).
#[derive(Default, Clone)]
struct SlotRoomList {
    generation: u64,
    list: Vec<RoomDraw>,
}

/// Slots currently queued for teardown (`H4`). `gather_rooms` and
/// `gather_props` immediately skip entities in these slots so RT drops a dying
/// slot on Frame 0 instead of rebuilding its BLASes during sliced despawn.
#[derive(Resource, Default, Clone)]
pub struct DeadRaySlots(pub HashSet<StreamSlot>);

/// Per-slot `CellSceneRoot` rigid transforms in Bevy space (`H1`, `Seam 1`).
/// Built in main world from `CellSceneRoot` transforms (`CellRootXform::from_root_global`)
/// and extracted into `RayStructures` so room & prop BLASes remain cell-local
/// and a `RenderOrigin` rebase or moving-frame rotation updates ONLY TLAS
/// instance transforms (0 BLAS builds).
#[derive(Resource, Default, Clone)]
pub struct SlotOrigins(pub BTreeMap<StreamSlot, kjk_game::scene::CellRootXform>);

fn mat4_approx_eq(a: &Mat4, b: &Mat4, eps: f32) -> bool {
    let ac = a.to_cols_array();
    let bc = b.to_cols_array();
    ac.iter().zip(bc.iter()).all(|(x, y)| (x - y).abs() <= eps)
}

/// The rooms' meshes, partitioned by [`StreamSlot`] in the main world while
/// the structures are traced. Changing or despawning rooms in slot B bumps
/// ONLY slot B's generation so slot A's BLASes are never rebuilt.
#[derive(Resource, Default)]
pub(crate) struct RayRooms {
    generation: u64,
    slots: BTreeMap<StreamSlot, SlotRoomList>,
    /// Tracks which slot each `RayRoom` entity belonged to so
    /// `RemovedComponents<RayRoom>` bumps ONLY that slot (`M6`).
    entity_slot: HashMap<Entity, StreamSlot>,
    /// Last cell-local transform observed for each room entity (`H1`), so
    /// `RenderOrigin` shifts do NOT trigger `dirty_slots` or false `moving` bans.
    last_local: HashMap<Entity, Mat4>,
    /// Whether the list was made for a traced frame.
    traced: bool,
    /// The frames `gather_rooms` has run, and the frame on which each room
    /// mesh was first seen.
    frame: u32,
    seen: HashMap<Entity, u32>,
    /// The room meshes that moved more than `STABLE_FRAMES` frames after
    /// they were first seen, such as a fan an area's animation turns. They
    /// are left out of the list. Otherwise the list would be made again on
    /// every frame, and the rooms' structures would never be built.
    moving: HashSet<Entity>,
}

/// The counts the dump gives (`facts`). The render world writes them.
static CHARACTER_STRUCTURES: AtomicU64 = AtomicU64::new(0);
static STILL_STRUCTURES: AtomicU64 = AtomicU64::new(0);
static INSTANCES_USED: AtomicU64 = AtomicU64::new(0);
/// The bottom-level structures the top-level structure's instances use,
/// each counted once.
static DEPENDENCIES: AtomicU64 = AtomicU64::new(0);
static TRIANGLES: AtomicU64 = AtomicU64::new(0);
static CHARACTER_TRIANGLES: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static UNFIT: AtomicU64 = AtomicU64::new(0);
static PROPS: AtomicU64 = AtomicU64::new(0);
/// The placeables' meshes and the doors' meshes with an instance of their
/// own, and the characters' rigid meshes.
static PROPS_APART: AtomicU64 = AtomicU64::new(0);
static DOORS_APART: AtomicU64 = AtomicU64::new(0);
static RIGID_MESHES: AtomicU64 = AtomicU64::new(0);
/// The placeables' merged structures, their geometries, and how many times
/// they were built since the run started.
static PROP_STRUCTURES: AtomicU64 = AtomicU64::new(0);
static PROP_GEOMETRIES: AtomicU64 = AtomicU64::new(0);
static PROP_BUILDS: AtomicU64 = AtomicU64::new(0);
/// The same for the doors' merged structures.
static DOOR_STRUCTURES: AtomicU64 = AtomicU64::new(0);
static DOOR_GEOMETRIES: AtomicU64 = AtomicU64::new(0);
static DOOR_BUILDS: AtomicU64 = AtomicU64::new(0);
/// Frames since the last dump, and the frames among them that built the
/// characters' structures anew.
static FRAMES: AtomicU64 = AtomicU64::new(0);
static CHARACTER_BUILDS: AtomicU64 = AtomicU64::new(0);
/// The rooms' merged structures, their geometries and triangles, the room
/// meshes listed, and those that could not be merged.
static ROOM_STRUCTURES: AtomicU64 = AtomicU64::new(0);
static ROOM_GEOMETRIES: AtomicU64 = AtomicU64::new(0);
static ROOM_TRIANGLES: AtomicU64 = AtomicU64::new(0);
static ROOM_MESHES: AtomicU64 = AtomicU64::new(0);
static ROOM_UNFIT: AtomicU64 = AtomicU64::new(0);
/// The room meshes left out of the list because they move
/// (`RayRooms::moving`). The main world writes it.
static ROOM_MOVING: AtomicU64 = AtomicU64::new(0);
/// How many times the main world made the room list since the run started.
static ROOM_LISTS: AtomicU64 = AtomicU64::new(0);
/// How many times the rooms' merged structures were built since the run
/// started. An area's rooms are built once as it loads.
static ROOM_BUILDS: AtomicU64 = AtomicU64::new(0);
/// Bottom-level structures created and dropped since the last dump, and
/// `build`'s CPU time in microseconds (sum and slowest frame).
static BLAS_CREATED: AtomicU64 = AtomicU64::new(0);
static BLAS_DROPPED: AtomicU64 = AtomicU64::new(0);
static BUILD_CPU_US: AtomicU64 = AtomicU64::new(0);
static BUILD_CPU_MAX_US: AtomicU64 = AtomicU64::new(0);

pub struct RayStructuresPlugin;

impl Plugin for RayStructuresPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RayQueries>()
            .init_resource::<PrimaryRaySlot>()
            .init_resource::<DeadRaySlots>()
            .init_resource::<SlotOrigins>()
            .add_systems(Last, facts);
    }

    /// Asks the render device whether it offers ray queries, and makes the
    /// structures when it does. With the structures made, has Bevy make its
    /// vertex and index buffers so that a structure can be built from them.
    /// Adds the systems that choose whether the structures are traced and
    /// that build them. Bevy makes its mesh allocator after this.
    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        let world = render_app.world();
        let offered = world.get_resource::<RenderDevice>().is_some_and(|device| {
            device
                .features()
                .contains(WgpuFeatures::EXPERIMENTAL_RAY_QUERY)
        });
        let metal = world
            .get_resource::<RenderAdapterInfo>()
            .is_some_and(|adapter| Backends::from(adapter.backend) == Backends::METAL);
        let (queries, structures) = choose_queries(offered, metal, || {
            make_structures(
                world.resource::<RenderDevice>(),
                world.resource::<RenderQueue>(),
            )
        });
        kjk_game::render_options::set_available(queries.available);
        info!(
            offered = queries.offered,
            metal,
            available = queries.available,
            asked = ?asked(),
            "ray queries"
        );
        render_app.insert_resource(queries);
        if let Some(structures) = structures {
            render_app.insert_resource(structures);
            // The skin-once pass reads the vertex buffers, and the
            // structures are built from them and the index buffers.
            render_app
                .world_mut()
                .get_resource_or_init::<MeshAllocatorSettings>()
                .extra_buffer_usages |= BufferUsages::STORAGE | BufferUsages::BLAS_INPUT;
            render_app
                .add_systems(
                    ExtractSchedule,
                    (
                        extract_traced,
                        extract.run_if(resource_exists::<RayStructures>),
                    ),
                )
                .add_systems(
                    RenderGraph,
                    (build, publish_slot_bytes)
                        .chain()
                        .in_set(RenderGraphSystems::Render)
                        .after(crate::shadow_tiles::draw)
                        .before(bevy::core_pipeline::schedule::camera_driver),
                );
        }
        app.insert_resource(queries);
        if queries.available
            && let Some(mut list) = app
                .world_mut()
                .resource_mut::<Assets<bevy::render::storage::ShaderBuffer>>()
                .get_mut(&kjk_game::dangly::SWAY)
        {
            list.buffer_usage |= BufferUsages::BLAS_INPUT;
        }
        if queries.available {
            app.init_resource::<RayProps>()
                .init_resource::<RayRooms>()
                // The pre-warm at launch compiles shaders for the cameras,
                // which draw otherwise when rays are traced.
                .add_systems(
                    PostStartup,
                    choose.before(kjk_game::pipelines::Prewarm),
                )
                .add_systems(
                    PostUpdate,
                    (
                        // Before the shadows' boxes and casters are written.
                        choose.before(bevy::transform::TransformSystems::Propagate),
                        (gather_props, gather_rooms)
                            .after(choose)
                            .after(bevy::transform::TransformSystems::Propagate),
                    ),
                );
        }
    }
}

/// Chooses whether the structures are built and traced this frame. They
/// are when Shadows is at Ultra, or `KJK_RAYS=on` asks for Ultra, and the
/// anti-aliasing blends the frames (TAA or DLSS). Each frame's ray goes to
/// another point of a light's source, and only that blend makes a soft
/// edge of them. Under MSAA, Ultra draws as High does.
fn choose(
    settings: Res<kjk_game::shadows::ShadowSettings>,
    temporal: Option<Res<kjk_game::temporal::Temporal>>,
    mut queries: ResMut<RayQueries>,
) {
    let ultra = *settings == kjk_game::shadows::ShadowSettings::Ultra || asked() == Some(true);
    let blended = temporal.is_some_and(|temporal| temporal.used.temporal());
    let traced = queries.available && ultra && blended;
    kjk_game::render_options::set_traced_in_shaders(traced);
    if queries.traced != traced {
        info!(traced, "ray-traced shadows");
        queries.traced = traced;
    }
}

/// Copies whether the structures are traced and whether the scene is held for
/// pipeline warm-up into the render world.
fn extract_traced(
    main: Extract<Res<RayQueries>>,
    hold: Extract<Option<Res<kjk_game::lifecycle_view::SceneHold>>>,
    mut queries: ResMut<RayQueries>,
) {
    queries.traced = main.traced;
    queries.held = hold.as_deref().is_some_and(|hold| hold.0);
}

/// A mesh with no skin's structure, in the mesh's own frame. `size` is
/// what it was made for. `shown` is the last frame an instance used it.
struct Still {
    size: BlasTriangleGeometrySizeDescriptor,
    blas: Blas,
    built: bool,
    shown: u32,
}

/// Stable identity of one posed or swayed character mesh: `(owner_model, mesh, ordinal)`.
type PosedKey = (u32, AssetId<Mesh>, u16);

/// One skinned mesh geometry inside a character's merged `PosedGroup` BLAS.
struct PosedGeom {
    mesh: AssetId<Mesh>,
    first: u32,
    size: BlasTriangleGeometrySizeDescriptor,
}

/// All posed skinned meshes of one character merged into a single multi-geometry BLAS.
struct PosedGroup {
    geoms: Vec<PosedGeom>,
    blas: Blas,
    built: bool,
    shown: u32,
}

/// A swaying character mesh's structure, built from the placed vertices. Keyed by
/// stable `(owner_model, mesh, ordinal)` so shifting offsets never invalidates the BLAS handle.
struct Posed {
    mesh: AssetId<Mesh>,
    first: u32,
    size: BlasTriangleGeometrySizeDescriptor,
    blas: Blas,
    built: bool,
    shown: u32,
}

/// One geometry of a merged structure. It holds where the mesh's triangles
/// lie in Bevy's buffers and the matrix that places them in the world.
struct Input {
    vertices: Buffer,
    first_vertex: u32,
    stride: u64,
    indices: Buffer,
    first_index: u32,
    size: BlasTriangleGeometrySizeDescriptor,
    placed: [f32; 12],
}

/// One merged structure. `transforms` holds a matrix for each of its
/// geometries. `base` is where its geometries' numbers start in the numbers
/// buffer, for a merged structure of placeables or doors.
struct Part {
    blas: Blas,
    transforms: Buffer,
    geometries: u32,
    triangles: u64,
    base: u32,
}

/// A placeable's mesh as it stands this frame: its owning slot, mesh, where it
/// is placed, and its number. A mesh with the same key on two frames stood
/// still between them.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PropKey {
    slot: StreamSlot,
    mesh: AssetId<Mesh>,
    placed: [u32; 16],
    number: u32,
}

impl PropKey {
    fn of(prop: &PropDraw) -> Self {
        Self {
            slot: prop.slot,
            mesh: prop.mesh,
            placed: prop.placed.to_cols_array().map(f32::to_bits),
            number: prop.number,
        }
    }
}

/// One chunk of merged static placeables (strictly belonging to one
/// `StreamSlot`) and the keys currently inside it.
struct PropChunk {
    slot: StreamSlot,
    part: Part,
    keys: Vec<PropKey>,
}

/// The placeables' chunked merged structures. Chunks never mix different
/// `StreamSlot`s so unloading slot B drops only slot B's chunks without
/// rebuilding slot A.
#[derive(Default)]
struct MergedProps {
    chunks: Vec<Option<PropChunk>>,
    /// Each merged prop's chunk index in `chunks`.
    member_chunk: HashMap<PropKey, usize>,
    /// Each placeable's mesh listed this frame, with the first frame on
    /// which it stood where it stands, and the last frame it was listed.
    standing: HashMap<PropKey, (u32, u32)>,
    /// The frame new settled placeables were last merged on.
    built: u32,
}

/// A room mesh's place in its structure's part of the triangle table: its
/// first triangle there, how many it has, and its room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RoomRows {
    first: u32,
    count: u32,
    room: u8,
}

/// The rows of the triangle table for one merged room structure.
#[derive(Debug, Default)]
struct PackedRooms {
    bytes: Vec<u8>,
    rooms: Vec<RoomRows>,
}

/// One merged structure of room meshes with its rows of the triangle table,
/// which start at triangle `at` there (none: the table had no room for them).
struct RoomPart {
    part: Part,
    rows: PackedRooms,
    at: Option<u32>,
}

impl PackedRooms {
    fn triangles(&self) -> u32 {
        (self.bytes.len() as u64 / ROOM_TRI_BYTES) as u32
    }
}

/// The merged structures being built for a slot, one after another. The rows
/// of each are packed on a thread and written over several frames
/// (`ROOM_ROWS_PER_FRAME`), and then the structure is built. They are traced
/// only once all of them are built (`SlotMergedRooms::parts`).
struct RoomBuild {
    /// The generation of the slot's room list they are built from.
    generation: u64,
    /// The room meshes of each structure still to build.
    pieces: std::collections::VecDeque<Vec<RoomDraw>>,
    /// Each structure's rows, in the same order, from the thread that packs
    /// them.
    packed: std::sync::Mutex<std::sync::mpsc::Receiver<PackedRooms>>,
    /// The rows being written for the first of `pieces`.
    writing: Option<RowsWritten>,
    parts: Vec<RoomPart>,
    meshes: HashSet<AssetId<Mesh>>,
    /// Whether the driver refused a structure, so that the slot is built
    /// again instead of counting as built.
    refused: bool,
}

/// Rows on their way into the triangle table: where they start there (none:
/// no place yet), and how many of their triangles are written.
struct RowsWritten {
    rows: PackedRooms,
    at: Option<u32>,
    written: u32,
}

impl RoomBuild {
    fn begin(generation: u64, rooms: &[RoomDraw], per: usize) -> RoomBuild {
        let pieces: std::collections::VecDeque<Vec<RoomDraw>> =
            rooms.chunks(per.max(1)).map(<[RoomDraw]>::to_vec).collect();
        let (send, packed) = std::sync::mpsc::channel();
        let work = pieces.clone();
        let pack = move || {
            for piece in work {
                if send.send(pack_rooms(&piece)).is_err() {
                    return;
                }
            }
        };
        // Without a thread, `packed` is closed at once, and the slot is
        // built again later (`settle_rooms`).
        if let Err(error) = std::thread::Builder::new()
            .name("ray rooms".into())
            .spawn(pack)
        {
            warn!("no thread to pack the ray-traced rooms: {error}");
        }
        RoomBuild {
            generation,
            pieces,
            packed: std::sync::Mutex::new(packed),
            writing: None,
            parts: Vec::new(),
            meshes: HashSet::new(),
            refused: false,
        }
    }
}

/// The rows of the triangle table for `rooms`: 12 bytes a triangle, with
/// its normal turned into the slot's space.
fn pack_rooms(rooms: &[RoomDraw]) -> PackedRooms {
    let mut packed = PackedRooms::default();
    for room in rooms {
        let first = (packed.bytes.len() as u64 / ROOM_TRI_BYTES) as u32;
        let tris = room.tris.as_deref().map_or(&[][..], Vec::as_slice);
        packed.bytes.reserve(tris.len() * ROOM_TRI_BYTES as usize);
        for t in tris {
            let normal = room
                .placed
                .transform_vector3(Vec3::from_array(t.local_normal))
                .normalize_or_zero();
            packed
                .bytes
                .extend_from_slice(&t.albedo_flags.to_le_bytes());
            packed
                .bytes
                .extend_from_slice(&t.emissive_rgb9e5.to_le_bytes());
            packed
                .bytes
                .extend_from_slice(&pack_oct_normal(normal).to_le_bytes());
        }
        packed.rooms.push(RoomRows {
            first,
            count: tris.len().min(0x00ff_ffff) as u32,
            room: room.room,
        });
    }
    packed
}

/// One `StreamSlot`'s merged static room structures.
#[derive(Default)]
struct SlotMergedRooms {
    /// The structures the rays are traced against.
    parts: Vec<RoomPart>,
    /// Those that will take their place once all are built.
    next: Option<RoomBuild>,
    /// The meshes in this slot's built structures.
    meshes: HashSet<AssetId<Mesh>>,
    /// The generation of the slot's room list they were built from, and how
    /// many of its meshes they hold.
    built: Option<(u64, usize)>,
    /// The same for the list as it stands now, and the frame from which it
    /// has stood so.
    wanted: Option<(u64, usize)>,
    since: u32,
    /// The generation of the slot's room list last looked at.
    seen: u64,
    /// The listed room meshes in this slot that could not be merged.
    unfit: usize,
}

/// All active `StreamSlot`s' merged room structures.
#[derive(Default)]
struct MergedRooms {
    slots: BTreeMap<StreamSlot, SlotMergedRooms>,
    /// Primary slot last used when uploading `room_geoms` (`NO_ROOM` tagging).
    last_primary: StreamSlot,
    /// Whether the triangle table had no room for a structure's rows,
    /// because the driver refused a larger table. It is asked again every
    /// `STABLE_FRAMES` frames.
    room_tris_short: bool,
}

/// The triangle table (`RayStructures::room_tris`), and which of it is used.
/// Each structure's rows keep their place, so a new structure writes its own
/// rows alone.
struct RoomTable {
    buffer: Buffer,
    used: RangeAllocator,
}

impl RoomTable {
    /// Writes the triangles `range` of `rows`, which start at triangle `at`
    /// of the table.
    fn write(&self, rows: &PackedRooms, at: u32, range: std::ops::Range<u32>, queue: &RenderQueue) {
        if range.is_empty() {
            return;
        }
        let bytes = |triangle: u32| u64::from(triangle) * ROOM_TRI_BYTES;
        queue.write_buffer(
            &self.buffer,
            bytes(at + range.start),
            &rows.bytes[bytes(range.start) as usize..bytes(range.end) as usize],
        );
    }

    fn free(&mut self, at: Option<u32>, rows: &PackedRooms) {
        if let Some(at) = at {
            self.used.free(at, rows.triangles());
        }
    }

    /// Makes the table hold `triangles`, and says whether the driver had
    /// the memory. The new buffer is empty, so every structure's rows must
    /// be written again.
    fn grow(&mut self, triangles: u32, device: &RenderDevice) -> bool {
        let grown = device.try_create_buffer(&BufferDescriptor {
            label: Some("ray_structures_room_tris"),
            size: u64::from(triangles) * ROOM_TRI_BYTES,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let Some(grown) = grown else {
            return false;
        };
        self.buffer = grown;
        self.used = RangeAllocator::new(triangles);
        true
    }
}

impl MergedRooms {
    fn drop_part(table: &mut RoomTable, part: &RoomPart) {
        table.free(part.at, &part.rows);
        BLAS_DROPPED.fetch_add(1, Ordering::Relaxed);
    }

    fn drop_build(table: &mut RoomTable, build: Option<RoomBuild>) {
        let Some(build) = build else {
            return;
        };
        if let Some(writing) = &build.writing {
            table.free(writing.at, &writing.rows);
        }
        for part in &build.parts {
            Self::drop_part(table, part);
        }
    }

    /// Makes the table large enough for `more` triangles besides those it
    /// holds, and writes every built structure's rows into the new one.
    /// Rows still being written begin again. When the driver refuses the
    /// memory, the old table stays (`room_tris_short`).
    fn grow_table(
        &mut self,
        table: &mut RoomTable,
        more: u32,
        (device, queue): (&RenderDevice, &RenderQueue),
    ) {
        let wanted = table
            .used
            .capacity()
            .saturating_add(more)
            .next_power_of_two();
        self.room_tris_short = !table.grow(wanted, device);
        if self.room_tris_short {
            return;
        }
        for entry in self.slots.values_mut() {
            let next = entry.next.as_mut();
            let (built, writing) = next.map_or((None, None), |next| {
                (Some(&mut next.parts), next.writing.as_mut())
            });
            if let Some(writing) = writing {
                writing.at = None;
                writing.written = 0;
            }
            for part in entry.parts.iter_mut().chain(built.into_iter().flatten()) {
                part.at = table.used.alloc(part.rows.triangles());
                if let Some(at) = part.at {
                    table.write(&part.rows, at, 0..part.rows.triangles(), queue);
                }
            }
        }
    }

    /// How many triangles' rows have no place in the table.
    fn without_place(&self) -> u32 {
        self.slots
            .values()
            .flat_map(|entry| &entry.parts)
            .filter(|part| part.at.is_none())
            .map(|part| part.rows.triangles())
            .sum()
    }

    /// Writes the header of each traced room mesh (`room_geoms`), the
    /// primary slot's first, so that a full table cuts a neighbour's rooms
    /// and not the area's own.
    fn write_headers(&mut self, primary: StreamSlot, headers: &Buffer, queue: &RenderQueue) {
        let mut bytes = Vec::new();
        let mut at = 0usize;
        let mut order: Vec<StreamSlot> = self.slots.keys().copied().collect();
        order.sort_by_key(|&slot| (slot != primary, slot));
        for slot in order {
            let Some(entry) = self.slots.get_mut(&slot) else {
                continue;
            };
            for part in &mut entry.parts {
                part.part.base = at as u32;
                for rows in part.rows.rooms.iter().take(ROOM_GEOMS.saturating_sub(at)) {
                    // Another slot's rooms write `NO_ROOM`, so that their
                    // numbers never meet the area's own light grid.
                    let room = if slot == primary { rows.room } else { NO_ROOM };
                    let (first, count) = part.at.map_or((0, 0), |at| (at + rows.first, rows.count));
                    bytes.extend_from_slice(&first.to_le_bytes());
                    bytes.extend_from_slice(&((count << 8) | u32::from(room)).to_le_bytes());
                    at += 1;
                }
            }
        }
        if !bytes.is_empty() {
            queue.write_buffer(headers, 0, &bytes);
        }
    }
}

/// The structures the rays are traced against.
#[derive(Resource)]
pub struct RayStructures {
    tlas: Tlas,
    /// Always-empty top-level structure bound by non-traced materials
    /// (particles, non-depth-writing transparents, overlays, motion proxies)
    /// so wgpu skips per-bind-group TLAS instance walks for those draws.
    empty_tlas: Tlas,
    /// The number of each geometry of the placeables' merged structures, as
    /// the mesh's own instance would carry it. The shader reads it at a hit on
    /// a merged structure (`odyssey_ray_shadows.wesl`'s `ray_number`).
    numbers: Buffer,
    /// Per-geometry header for merged room BLAS geometries (`vec2<u32>`: `first_tri`, `(tri_count << 8) | room`).
    room_geoms: Buffer,
    /// Per-triangle packed room surface table (`3 x u32` = 12 bytes/tri: albedo+flags, rgb9e5 emission, oct normal).
    room_tris: RoomTable,
    posed: HashMap<u32, PosedGroup>,
    swayed: HashMap<PosedKey, Posed>,
    last_skinned: Option<BufferId>,
    last_sway: Option<BufferId>,
    still: HashMap<AssetId<Mesh>, Still>,
    /// This frame's placeables and doors (`RayProps`).
    props: Vec<PropDraw>,
    /// The placeables' (0) and doors' (1) chunked merged structures.
    merged_props: [MergedProps; 2],
    /// Active primary slot extracted from `PrimaryRaySlot`.
    primary_slot: StreamSlot,
    /// Per-slot `CellSceneRoot` rigid transforms (`H1`, `Seam 1`).
    slot_origins: BTreeMap<StreamSlot, kjk_game::scene::CellRootXform>,
    /// The rooms' meshes partitioned by `StreamSlot` (`RayRooms`), and the
    /// overall generation of the map they were copied from.
    rooms: BTreeMap<StreamSlot, SlotRoomList>,
    rooms_generation: u64,
    /// Each slot's room list by its generation, and the frame from which it
    /// has stood so. It is kept while the loading screen holds the scene,
    /// so that the rooms are built as soon as the screen lifts.
    rooms_since: BTreeMap<StreamSlot, (u64, u32)>,
    merged_rooms: MergedRooms,
    /// How many instances the top-level structure held last frame.
    used: usize,
    frame: u32,
}

impl RayStructures {
    fn slot_origin(&self, slot: StreamSlot) -> kjk_game::scene::CellRootXform {
        self.slot_origins
            .get(&slot)
            .copied()
            .unwrap_or(kjk_game::scene::CellRootXform::IDENTITY)
    }

    /// The top-level structure, which ray-tracing Odyssey materials bind.
    pub(crate) fn tlas(&self) -> &Tlas {
        &self.tlas
    }

    /// Always-empty top-level structure for materials that never trace rays.
    pub(crate) fn empty_tlas(&self) -> &Tlas {
        &self.empty_tlas
    }

    /// The numbers of the merged placeables' geometries, which the Odyssey
    /// material binds.
    pub(crate) fn numbers(&self) -> &Buffer {
        &self.numbers
    }

    /// Per-geometry headers for merged room BLAS geometries (`rt_gi.wesl`).
    pub(crate) fn room_geoms(&self) -> &Buffer {
        &self.room_geoms
    }

    /// Per-triangle room albedo, emission, and world normals (`rt_gi.wesl`).
    pub(crate) fn room_tris(&self) -> &Buffer {
        &self.room_tris.buffer
    }
}

/// Whether ray queries are offered and available, and the structures when
/// they are available. The structures are made (`make`) only when the card
/// offers ray queries and `KJK_RAYS` is not `off`. When the card has no
/// memory for them, ray queries are not available, so that the game draws
/// without ray tracing, as with `KJK_RAYS=off`. Before, the structures were
/// left out while the materials still waited for them, and the game drew
/// nothing at all.
fn choose_queries(
    offered: bool,
    metal: bool,
    make: impl FnOnce() -> Option<RayStructures>,
) -> (RayQueries, Option<RayStructures>) {
    let structures = (offered && asked() != Some(false)).then(make).flatten();
    let queries = RayQueries {
        offered,
        available: structures.is_some(),
        traced: false,
        held: false,
        metal,
    };
    (queries, structures)
}

/// A card that offers ray queries, but has no memory for the structures,
/// leaves ray queries unavailable, so that the materials do not wait for the
/// structures. A card that does not offer them leaves them unavailable
/// without trying to make the structures.
#[cfg(feature = "probes")]
pub(crate) fn refused_structures_probe() -> Result<String, String> {
    let (refused, made) = choose_queries(true, false, || None);
    let mut tried = false;
    let (not_offered, _) = choose_queries(false, false, || {
        tried = true;
        None
    });
    sim::probe::check(
        refused.offered && !refused.available && made.is_none() && !not_offered.available && !tried,
        format!(
            "refused structures: offered {}, available {} (wanted false); not offered: available {}, \
             structures tried {tried}",
            refused.offered, refused.available, not_offered.available
        ),
    )
}

/// Makes the top-level structure, the empty stand-in structure, and the
/// numbers buffer. Builds both top-level structures empty once, as a structure
/// must be built before a shader may read it.
///
/// When the graphics card has no memory for any of them, returns `None`, and
/// the refusal never reaches the program.
fn make_structures(device: &RenderDevice, queue: &RenderQueue) -> Option<RayStructures> {
    let tlas = |label, max_instances| {
        device.try_make(|| {
            device.wgpu_device().create_tlas(&CreateTlasDescriptor {
                label: Some(label),
                flags: AccelerationStructureFlags::PREFER_FAST_TRACE,
                update_mode: AccelerationStructureUpdateMode::Build,
                max_instances,
            })
        })
    };
    let storage = |label, size| {
        device.try_create_buffer(&BufferDescriptor {
            label: Some(label),
            size,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    let (Some(tlas), Some(empty_tlas), Some(numbers), Some(room_geoms), Some(room_tris)) = (
        tlas("ray_structures", INSTANCES as u32),
        tlas("ray_structures_empty", 0),
        storage("ray_structures_numbers", (NUMBERS * 4) as u64),
        storage("ray_structures_room_geoms", (ROOM_GEOMS * 8) as u64),
        storage(
            "ray_structures_room_tris",
            (INITIAL_ROOM_TRIS as u64) * ROOM_TRI_BYTES,
        ),
    ) else {
        warn!(
            target: "video_memory",
            "the graphics card had no memory for the ray tracing structures, so the game draws without ray tracing"
        );
        return None;
    };
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("ray_structures_first"),
    });
    encoder.build_acceleration_structures(&[], [&tlas, &empty_tlas]);
    queue.submit([encoder.finish()]);
    Some(RayStructures {
        tlas,
        empty_tlas,
        numbers,
        room_geoms,
        room_tris: RoomTable {
            buffer: room_tris,
            used: RangeAllocator::new(INITIAL_ROOM_TRIS as u32),
        },
        rooms_since: BTreeMap::new(),
        posed: HashMap::new(),
        swayed: HashMap::new(),
        last_skinned: None,
        last_sway: None,
        still: HashMap::new(),
        props: Vec::new(),
        merged_props: Default::default(),
        primary_slot: StreamSlot::default(),
        slot_origins: BTreeMap::new(),
        rooms: BTreeMap::new(),
        rooms_generation: 0,
        merged_rooms: MergedRooms::default(),
        used: 0,
        frame: 0,
    })
}

/// Lists the casting meshes of the shown placeables and doors, each with
/// where it is placed, while the structures are traced. A placeable casts
/// when it has a shadow box (`shadows::ShadowBox`), which is what gets its
/// kept tiles. A skinned mesh is left out.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn gather_props(
    queries: Res<RayQueries>,
    primary: Res<PrimaryRaySlot>,
    dead_slots: Option<Res<DeadRaySlots>>,
    cell_roots: Query<(&kjk_game::scene::CellSceneRoot, &GlobalTransform)>,
    mut slot_origins: ResMut<SlotOrigins>,
    roots: Query<
        (
            &kjk_game::scene::SceneModel,
            &InheritedVisibility,
            Has<DoorModel>,
            Option<&RaySlot>,
        ),
        (
            Or<(With<kjk_game::shadows::ShadowBox>, With<DoorModel>)>,
            Without<kjk_game::scene::DormantCell>,
        ),
    >,
    models: Res<ModelMeshes>,
    meshes: Query<
        (
            &Mesh3d,
            &GlobalTransform,
            &InheritedVisibility,
            &MeshMaterial3d<OdysseyMaterial>,
        ),
        Without<SkinnedMesh>,
    >,
    materials: Res<Assets<OdysseyMaterial>>,
    mut props: ResMut<RayProps>,
) {
    slot_origins.0.clear();
    for (cell_root, xf) in &cell_roots {
        slot_origins.0.insert(
            cell_root.0.slot(),
            kjk_game::scene::CellRootXform::from_root_global(xf),
        );
    }
    props.0.clear();
    if !queries.traced {
        return;
    }
    let default_slot = primary.0;
    for (model, shown, door, ray_slot) in &roots {
        if !shown.get() {
            continue;
        }
        let slot = ray_slot.map_or(default_slot, |s| s.0);
        if dead_slots.as_deref().is_some_and(|d| d.0.contains(&slot)) {
            continue;
        }
        let to_local = slot_origins
            .0
            .get(&slot)
            .copied()
            .unwrap_or(kjk_game::scene::CellRootXform::IDENTITY)
            .to_cell_local_bevy_mat();
        let number = (model.index as u32 & 0x3ff) | PROP | if door { DOOR } else { 0 };
        for &entity in models.of(model.index) {
            let Ok((mesh, placed, shown, material)) = meshes.get(entity) else {
                continue;
            };
            if !shown.get() {
                continue;
            }
            // A mesh casts as it does into a kept tile.
            if materials
                .get(&material.0)
                .and_then(crate::shadow_tiles::casts)
                .is_none()
            {
                continue;
            }
            props.0.push(PropDraw {
                slot,
                mesh: mesh.id(),
                placed: to_local * placed.to_matrix(),
                number,
            });
        }
    }
}

/// Lists the rooms' meshes per [`StreamSlot`], each with where it is placed in
/// cell-local space (`H1`), while the structures are traced. A slot's list is
/// rebuilt only when a room mesh in THAT slot appeared, went, moved in
/// cell-local space, or changed its mesh (`M6`), so loading/unloading slot B
/// or rebasing `RenderOrigin` never bumps slot A's generation or rebuilds BLAS.
///
/// A room mesh that still moves in cell-local space `STABLE_FRAMES` frames
/// after it was first seen is left out of the list from then on
/// (`RayRooms::moving`), and its moves no longer make the list again.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn gather_rooms(
    queries: Res<RayQueries>,
    primary: Res<PrimaryRaySlot>,
    dead_slots: Option<Res<DeadRaySlots>>,
    cell_roots: Query<(&kjk_game::scene::CellSceneRoot, &GlobalTransform)>,
    mut slot_origins: ResMut<SlotOrigins>,
    rooms: Query<
        (
            Entity,
            &Mesh3d,
            &GlobalTransform,
            &RayRoom,
            Option<&RayTriSurface>,
            Option<&RaySlot>,
            Has<kjk_game::scene::DormantCell>,
        ),
        With<RayRoom>,
    >,
    changed: Query<
        (
            Entity,
            Ref<Mesh3d>,
            &GlobalTransform,
            Option<&RaySlot>,
            Has<kjk_game::scene::DormantCell>,
        ),
        (
            With<RayRoom>,
            Or<(
                Changed<GlobalTransform>,
                Changed<Mesh3d>,
                Changed<RaySlot>,
                Changed<kjk_game::scene::DormantCell>,
            )>,
        ),
    >,
    mut removed: RemovedComponents<RayRoom>,
    mut removed_dormant: RemovedComponents<kjk_game::scene::DormantCell>,
    mut list: ResMut<RayRooms>,
) {
    for (cell_root, xf) in &cell_roots {
        slot_origins.0.insert(
            cell_root.0.slot(),
            kjk_game::scene::CellRootXform::from_root_global(xf),
        );
    }
    let list = &mut *list;
    list.frame = list.frame.wrapping_add(1);
    let default_slot = primary.0;
    let mut dirty_slots: HashSet<StreamSlot> = HashSet::new();
    // Drop any slot marked dead by `CellTeardownQueue` immediately on Frame 0 (`H4`).
    if let Some(dead) = dead_slots.as_deref() {
        for &slot in &dead.0 {
            if list.slots.remove(&slot).is_some() {
                dirty_slots.insert(slot);
            }
        }
    }
    for entity in removed.read() {
        list.seen.remove(&entity);
        list.moving.remove(&entity);
        list.last_local.remove(&entity);
        if let Some(old_slot) = list.entity_slot.remove(&entity) {
            let is_dead = dead_slots
                .as_deref()
                .is_some_and(|d| d.0.contains(&old_slot));
            if !is_dead {
                dirty_slots.insert(old_slot);
            }
        }
    }
    // Promoting a hidden cell removes `DormantCell` (which does NOT fire
    // `Changed<DormantCell>`). Mark its slot dirty so its rooms re-enter the
    // TLAS immediately (`H3`).
    for entity in removed_dormant.read() {
        if let Ok((_, _, _, _, _, ray_slot, dormant)) = rooms.get(entity)
            && !dormant
        {
            let slot = ray_slot.map_or(default_slot, |s| s.0);
            let is_dead = dead_slots.as_deref().is_some_and(|d| d.0.contains(&slot));
            if !is_dead {
                dirty_slots.insert(slot);
            }
        }
    }
    if !queries.traced {
        if list.traced || !list.slots.is_empty() {
            list.slots.clear();
            list.entity_slot.clear();
            list.last_local.clear();
            list.traced = false;
            list.generation += 1;
        }
        return;
    }
    let slot_local = |slot: StreamSlot, placed: &GlobalTransform| -> Mat4 {
        let origin = slot_origins
            .0
            .get(&slot)
            .copied()
            .unwrap_or(kjk_game::scene::CellRootXform::IDENTITY);
        if origin.is_identity() {
            placed.to_matrix()
        } else {
            origin.to_cell_local_bevy_mat() * placed.to_matrix()
        }
    };
    for (entity, mesh, placed, ray_slot, dormant) in &changed {
        let slot = ray_slot.map_or(default_slot, |s| s.0);
        let is_dead = dead_slots.as_deref().is_some_and(|d| d.0.contains(&slot));
        if is_dead {
            continue;
        }
        if let Some(&prev_slot) = list.entity_slot.get(&entity)
            && prev_slot != slot
        {
            dirty_slots.insert(prev_slot);
        }
        if dormant {
            list.entity_slot.remove(&entity);
            if list.slots.contains_key(&slot) {
                dirty_slots.insert(slot);
            }
            continue;
        }
        if list.moving.contains(&entity) && !mesh.is_changed() {
            continue;
        }
        // Compare cell-local transforms (`H1`) so a `RenderOrigin` shift on
        // `CellSceneRoot` never marks `dirty_slots` or bans static rooms as `moving`.
        let local = slot_local(slot, placed);
        let local_moved = list
            .last_local
            .get(&entity)
            .is_none_or(|prev| !mat4_approx_eq(prev, &local, 1e-4));
        if !mesh.is_changed() && !local_moved {
            continue;
        }
        list.last_local.insert(entity, local);
        dirty_slots.insert(slot);
        if let Some(&first) = list.seen.get(&entity)
            && list.frame.wrapping_sub(first) > STABLE_FRAMES
            && !mesh.is_changed()
            && local_moved
        {
            list.moving.insert(entity);
        }
    }
    if list.traced && dirty_slots.is_empty() {
        return;
    }
    let frame = list.frame;
    let rebuild_all = !list.traced;
    let mut per_slot: BTreeMap<StreamSlot, Vec<(Entity, RoomDraw)>> = BTreeMap::new();
    for (entity, mesh, placed, ray_room, tri_surf, ray_slot, dormant) in &rooms {
        let slot = ray_slot.map_or(default_slot, |s| s.0);
        if dormant || dead_slots.as_deref().is_some_and(|d| d.0.contains(&slot)) {
            list.entity_slot.remove(&entity);
            continue;
        }
        let prev = list.entity_slot.insert(entity, slot);
        if prev != Some(slot) {
            if let Some(prev_slot) = prev {
                dirty_slots.insert(prev_slot);
            }
            dirty_slots.insert(slot);
        }
        list.seen.entry(entity).or_insert(frame);
        let local = slot_local(slot, placed);
        list.last_local.entry(entity).or_insert(local);
        if !rebuild_all && !dirty_slots.contains(&slot) {
            continue;
        }
        if !list.moving.contains(&entity) {
            let draw = RoomDraw {
                mesh: mesh.id(),
                placed: local,
                room: ray_room.0.min(255) as u8,
                tris: tri_surf.map(|s| Arc::clone(&s.0)),
            };
            per_slot.entry(slot).or_default().push((entity, draw));
        }
    }
    ROOM_MOVING.store(list.moving.len() as u64, Ordering::Relaxed);

    let mut any_changed = !list.traced;
    let slots_to_check: Vec<StreamSlot> = if rebuild_all {
        let mut all: HashSet<StreamSlot> = list.slots.keys().copied().collect();
        all.extend(per_slot.keys().copied());
        all.into_iter().collect()
    } else {
        dirty_slots.into_iter().collect()
    };
    for slot in slots_to_check {
        let mut entries = per_slot.remove(&slot).unwrap_or_else(Vec::new);
        // Sort spatially within the slot (with Entity tie-break) so chunks
        // built at `geometries_per` keep tight spatial AABBs (`H6`, `L7`).
        entries.sort_by_cached_key(|(entity, draw)| {
            (spatial_sort_key(draw.placed.w_axis.truncate()), *entity)
        });
        let made: Vec<RoomDraw> = entries.into_iter().map(|(_, draw)| draw).collect();
        if made.is_empty() {
            if list.slots.remove(&slot).is_some() {
                any_changed = true;
            }
        } else {
            let entry = list.slots.entry(slot).or_default();
            if !list.traced || entry.list != made {
                entry.list = made;
                entry.generation = entry.generation.wrapping_add(1).max(1);
                any_changed = true;
            }
        }
    }
    if any_changed {
        ROOM_LISTS.fetch_add(1, Ordering::Relaxed);
        list.traced = true;
        list.generation = list.generation.wrapping_add(1);
    }
}

/// Takes this frame's placeables and doors into the render world, and the
/// per-slot rooms' meshes when their map changed.
fn extract(mut main: ResMut<MainWorld>, structures: Option<ResMut<RayStructures>>) {
    let Some(mut structures) = structures else {
        return;
    };
    if let Some(primary) = main.get_resource::<PrimaryRaySlot>() {
        structures.primary_slot = primary.0;
    }
    if let Some(origins) = main.get_resource::<SlotOrigins>() {
        structures.slot_origins.clone_from(&origins.0);
    }
    if let Some(mut theirs) = main.get_resource_mut::<RayProps>() {
        std::mem::swap(&mut structures.props, &mut theirs.0);
    }
    if let Some(theirs) = main.get_resource::<RayRooms>()
        && theirs.generation != structures.rooms_generation
    {
        structures.rooms.clone_from(&theirs.slots);
        structures.rooms_generation = theirs.generation;
    }
}

/// `placed` as an instance's transform: three rows of four.
fn rows(placed: Mat4) -> [f32; 12] {
    let rows = placed.transpose();
    let mut out = [0.0; 12];
    out[0..4].copy_from_slice(&rows.x_axis.to_array());
    out[4..8].copy_from_slice(&rows.y_axis.to_array());
    out[8..12].copy_from_slice(&rows.z_axis.to_array());
    out
}

/// The bytes of a geometry's matrix in a merged structure's transform
/// buffer. wgpu takes three rows of four floats (`rows`), as Vulkan does.
/// wgpu 30's Metal backend hands the buffer to Metal as it is, and Metal
/// reads it as four columns of three floats. So under Metal the matrix is
/// written as columns, or each geometry stands at a scrambled place and no
/// ray meets it.
fn matrix_bytes(rows: [f32; 12], metal: bool) -> [u8; MATRIX_BYTES as usize] {
    let values = match metal {
        false => rows,
        true => std::array::from_fn(|at| rows[(at % 3) * 4 + at / 3]),
    };
    let mut bytes = [0; MATRIX_BYTES as usize];
    for (at, value) in values.into_iter().enumerate() {
        bytes[at * 4..at * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// A placed vertex is already in the world.
const IDENTITY: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

/// The geometry flags of a mesh. A mesh cut by a texture is not opaque, so
/// a later part can reject a hit on it. Under Ultra every hit comes as a
/// candidate, and such a mesh casts whole (`odyssey_ray_shadows.wesl`'s
/// `ray_visibility`).
fn geometry_flags(opaque: bool) -> AccelerationStructureGeometryFlags {
    if opaque {
        AccelerationStructureGeometryFlags::OPAQUE
    } else {
        AccelerationStructureGeometryFlags::empty()
    }
}

/// Where a mesh's triangles lie in Bevy's buffers, for building its
/// structure from them. None when its position is not the first three
/// floats of its vertex, it has no indices, or a buffer was made without
/// `BLAS_INPUT`.
struct Source<'a> {
    vertices: Option<(&'a Buffer, u32, u64)>,
    indices: (&'a Buffer, u32),
    size: BlasTriangleGeometrySizeDescriptor,
}

/// The mesh `id` as a structure reads it from Bevy's buffers. With
/// `placed`, the vertices are the skin-once pass's instead: that buffer, the
/// mesh's first vertex in it, and how many it has.
fn source_of<'a>(
    id: AssetId<Mesh>,
    (meshes, allocator): (&RenderAssets<RenderMesh>, &'a MeshAllocator),
    placed: Option<(u32, u32)>,
    opaque: bool,
) -> Option<Source<'a>> {
    let mesh = meshes.get(id)?;
    let RenderMeshBufferInfo::Indexed {
        count: index_count,
        index_format,
    } = mesh.buffer_info
    else {
        return None;
    };
    let indices = allocator.mesh_index_slice(&id)?;
    if !indices.buffer.usage().contains(BufferUsages::BLAS_INPUT) {
        return None;
    }
    let (vertices, vertex_count) = match placed {
        Some((_, count)) => (None, count),
        None => {
            let layout = mesh.layout.0.layout();
            let at = mesh
                .layout
                .0
                .attribute_ids()
                .iter()
                .position(|&attribute| attribute == Mesh::ATTRIBUTE_POSITION.id)?;
            let position = &layout.attributes[at];
            if position.offset != 0 || position.format != VertexFormat::Float32x3 {
                return None;
            }
            let slice = allocator.mesh_vertex_slice(&id)?;
            if !slice.buffer.usage().contains(BufferUsages::BLAS_INPUT) {
                return None;
            }
            (
                Some((slice.buffer, slice.range.start, layout.array_stride)),
                mesh.vertex_count,
            )
        }
    };
    Some(Source {
        vertices,
        indices: (indices.buffer, indices.range.start),
        size: BlasTriangleGeometrySizeDescriptor {
            vertex_format: VertexFormat::Float32x3,
            vertex_count,
            index_format: Some(index_format),
            index_count: Some(index_count),
            flags: geometry_flags(opaque),
        },
    })
}

/// The bytes a built structure takes per triangle. Vulkan drivers build them
/// in 64 to 112 bytes a triangle, so this errs on the large side.
const BLAS_BYTES_PER_TRIANGLE: u64 = 96;

/// The estimated video memory of each slot's merged structures of rooms and
/// placeables, as the render world last built them (`publish_slot_bytes`).
static SLOT_BYTES: std::sync::Mutex<Option<BTreeMap<StreamSlot, usize>>> =
    std::sync::Mutex::new(None);

/// The estimated bytes of one merged structure: its triangles and its
/// buffer of transforms.
fn part_bytes(part: &Part) -> usize {
    usize::try_from(part.triangles * BLAS_BYTES_PER_TRIANGLE + part.transforms.size())
        .unwrap_or(usize::MAX)
}

/// Publishes each slot's estimated structure bytes for the main world's
/// ledger (`take_slot_bytes`, `CellVramLedger::set_slot_blas_bytes`). The
/// structures change every frame they are built, so the bytes are published
/// only when the count of merged structures or their bytes changed.
fn publish_slot_bytes(
    structures: Option<Res<RayStructures>>,
    mut published: Local<(usize, usize)>,
) {
    let Some(structures) = structures.filter(|structures| structures.is_changed()) else {
        return;
    };
    let rooms = structures
        .merged_rooms
        .slots
        .iter()
        .flat_map(|(slot, entry)| entry.parts.iter().map(move |part| (*slot, &part.part)));
    let props = structures
        .merged_props
        .iter()
        .flat_map(|merged| merged.chunks.iter().flatten())
        .map(|chunk| (chunk.slot, &chunk.part));
    let parts = || rooms.clone().chain(props.clone());
    let now = parts().fold((0, 0), |(count, total), (_, part)| {
        (count + 1, total + part_bytes(part))
    });
    if now == *published {
        return;
    }
    *published = now;
    let mut bytes: BTreeMap<StreamSlot, usize> = BTreeMap::new();
    for (slot, part) in parts() {
        *bytes.entry(slot).or_default() += part_bytes(part);
    }
    *SLOT_BYTES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(bytes);
}

/// The structure bytes of each slot published since the last call.
pub fn take_slot_bytes() -> Option<BTreeMap<StreamSlot, usize>> {
    SLOT_BYTES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}

/// A new bottom-level structure for one or more geometries of `sizes`, or
/// `None` when the graphics card has no memory for it
/// (`RenderDevice::try_make`). The meshes are then left out of the rays this
/// frame and tried again on the next.
fn new_blas_multi(
    device: &RenderDevice,
    sizes: &[BlasTriangleGeometrySizeDescriptor],
    fast: bool,
) -> Option<Blas> {
    let blas = device.try_make(|| make_blas(device, sizes, fast))?;
    BLAS_CREATED.fetch_add(1, Ordering::Relaxed);
    Some(blas)
}

fn make_blas(
    device: &RenderDevice,
    sizes: &[BlasTriangleGeometrySizeDescriptor],
    fast: bool,
) -> Blas {
    device.wgpu_device().create_blas(
        &CreateBlasDescriptor {
            label: Some("ray_structures_mesh"),
            flags: if fast {
                AccelerationStructureFlags::PREFER_FAST_BUILD
                    | AccelerationStructureFlags::ALLOW_UPDATE
            } else {
                AccelerationStructureFlags::PREFER_FAST_TRACE
            },
            update_mode: if fast {
                AccelerationStructureUpdateMode::PreferUpdate
            } else {
                AccelerationStructureUpdateMode::Build
            },
        },
        BlasGeometrySizeDescriptors::Triangles {
            descriptors: sizes.to_vec(),
        },
    )
}

/// A new bottom-level structure for one mesh of `size`, or `None` when the
/// graphics card has no memory for it (`new_blas_multi`).
fn new_blas(
    device: &RenderDevice,
    size: &BlasTriangleGeometrySizeDescriptor,
    fast: bool,
) -> Option<Blas> {
    new_blas_multi(device, std::slice::from_ref(size), fast)
}

/// The mesh `id` as one geometry of a merged structure, placed by `placed`.
/// None when it cannot have a structure yet, or at all (`source_of`).
fn input_of(
    id: AssetId<Mesh>,
    buffers: (&RenderAssets<RenderMesh>, &MeshAllocator),
    opaque: bool,
    placed: [f32; 12],
) -> Option<Input> {
    let source = source_of(id, buffers, None, opaque)?;
    let (vertices, first_vertex, stride) = source.vertices?;
    Some(Input {
        vertices: vertices.clone(),
        first_vertex,
        stride,
        indices: source.indices.0.clone(),
        first_index: source.indices.1,
        size: source.size,
        placed,
    })
}

/// The most geometries one merged structure may hold on this device.
fn geometries_per(device: &RenderDevice) -> usize {
    GEOMETRIES
        .min(device.limits().max_blas_geometry_count as usize)
        .max(1)
}

/// Builds one merged `Part` for `inputs` at numbers-buffer offset `base`.
/// `None` when the graphics card has no memory for its transforms or its
/// structure (`RenderDevice::try_make`). The caller then leaves those meshes
/// out of the rays for now, and the refusal never reaches the program.
fn merged_one_part(
    device: &RenderDevice,
    inputs: &[Input],
    (base, metal): (u32, bool),
    label: &'static str,
) -> Option<Part> {
    let mut bytes = Vec::with_capacity(inputs.len() * MATRIX_BYTES as usize);
    for input in inputs {
        bytes.extend_from_slice(&matrix_bytes(input.placed, metal));
    }
    let transforms = device.try_create_buffer_with_data(&BufferInitDescriptor {
        label: Some(label),
        contents: &bytes,
        usage: BufferUsages::BLAS_INPUT,
    })?;
    let blas = device.try_make(|| {
        device.wgpu_device().create_blas(
            &CreateBlasDescriptor {
                label: Some(label),
                flags: AccelerationStructureFlags::PREFER_FAST_TRACE
                    | AccelerationStructureFlags::USE_TRANSFORM,
                update_mode: AccelerationStructureUpdateMode::Build,
            },
            BlasGeometrySizeDescriptors::Triangles {
                descriptors: inputs.iter().map(|input| input.size.clone()).collect(),
            },
        )
    })?;
    BLAS_CREATED.fetch_add(1, Ordering::Relaxed);
    Some(Part {
        blas,
        transforms,
        geometries: inputs.len() as u32,
        triangles: inputs
            .iter()
            .map(|input| u64::from(input.size.index_count.unwrap_or(0) / 3))
            .sum(),
        base,
    })
}

/// The entry that builds one merged `part` from `inputs`.
fn one_part_entry<'a>(part: &'a Part, inputs: &'a [Input]) -> BlasBuildEntry<'a> {
    BlasBuildEntry {
        blas: &part.blas,
        geometry: BlasGeometries::TriangleGeometries(
            inputs
                .iter()
                .enumerate()
                .map(|(at, input)| BlasTriangleGeometry {
                    size: &input.size,
                    vertex_buffer: &input.vertices,
                    first_vertex: input.first_vertex,
                    vertex_stride: input.stride,
                    index_buffer: Some(&input.indices),
                    first_index: Some(input.first_index),
                    transform_buffer: Some(&part.transforms),
                    transform_buffer_offset: Some(at as u64 * MATRIX_BYTES),
                })
                .collect(),
        ),
    }
}

/// Which of the placeables' (0) or doors' (1) chunked merged structures a
/// mesh of `number` belongs in.
fn kind_of(number: u32) -> usize {
    usize::from(number & DOOR != 0)
}

/// The numbers-buffer region `(from, capacity)` and chunk size for placeables
/// (`kind == 0`) or doors (`kind == 1`).
fn region_and_chunk(kind: usize, device_per: usize) -> (usize, usize, usize) {
    if kind == 0 {
        (
            0,
            DOOR_NUMBERS_FROM,
            PROP_CHUNK_GEOMETRIES.min(device_per).max(1),
        )
    } else {
        (
            DOOR_NUMBERS_FROM,
            NUMBERS - DOOR_NUMBERS_FROM,
            DOOR_CHUNK_GEOMETRIES.min(device_per).max(1),
        )
    }
}

/// Keeps the placeables' (`kind == 0`) or doors' (`kind == 1`) chunked merged
/// structures up to date with this frame's `props`, rebuilding only the
/// specific chunks whose membership changed.
fn settle_props(
    (merged, kind, primary_slot): (&mut MergedProps, usize, StreamSlot),
    props: &[PropDraw],
    (frame, device_per, metal): (u32, usize, bool),
    buffers: (&RenderAssets<RenderMesh>, &MeshAllocator),
    (device, queue, numbers): (&RenderDevice, &RenderQueue, &Buffer),
) -> Vec<(usize, Vec<Input>)> {
    let (from, room, chunk_cap) = region_and_chunk(kind, device_per);
    let max_chunks = (room / chunk_cap).max(1);
    let label = ["ray_structures_placeables", "ray_structures_doors"][kind];
    let build_counter = [&PROP_BUILDS, &DOOR_BUILDS][kind];
    for prop in props.iter().filter(|prop| kind_of(prop.number) == kind) {
        let standing = merged
            .standing
            .entry(PropKey::of(prop))
            .or_insert((frame, frame));
        standing.1 = frame;
    }
    merged.standing.retain(|_, (_, last)| *last == frame);
    let settled = |first: u32| frame.wrapping_sub(first) >= SETTLE_FRAMES;

    let mut dirty_chunks: HashSet<usize> = HashSet::new();
    let mut removed_keys: Vec<PropKey> = Vec::new();
    for (&key, &chunk_idx) in &merged.member_chunk {
        if !merged.standing.contains_key(&key) {
            dirty_chunks.insert(chunk_idx);
            removed_keys.push(key);
        }
    }
    for key in removed_keys {
        merged.member_chunk.remove(&key);
    }

    let mut to_add: Vec<(PropKey, PropDraw)> = Vec::new();
    let allow_add = frame.wrapping_sub(merged.built) >= SETTLE_FRAMES || merged.chunks.is_empty();
    if allow_add && merged.member_chunk.len() < max_chunks * chunk_cap {
        let mut seen_new: HashSet<PropKey> = HashSet::new();
        for prop in props {
            if kind_of(prop.number) != kind {
                continue;
            }
            let key = PropKey::of(prop);
            if merged.member_chunk.contains_key(&key)
                || !seen_new.insert(key)
                || !merged
                    .standing
                    .get(&key)
                    .is_some_and(|&(first, _)| settled(first))
            {
                continue;
            }
            if source_of(prop.mesh, buffers, None, false)
                .is_some_and(|source| source.vertices.is_some())
            {
                to_add.push((key, *prop));
            }
        }
    }

    if dirty_chunks.is_empty() && to_add.is_empty() {
        return Vec::new();
    }

    // Lookup from PropKey to PropDraw for rebuilding dirty chunks.
    let mut prop_by_key: HashMap<PropKey, PropDraw> = HashMap::new();
    for prop in props {
        if kind_of(prop.number) == kind {
            prop_by_key.entry(PropKey::of(prop)).or_insert(*prop);
        }
    }

    let mut rebuilt: Vec<(usize, Vec<Input>)> = Vec::new();
    let mut dirty_sorted: Vec<usize> = dirty_chunks.into_iter().collect();
    dirty_sorted.sort_unstable();

    // 1. Rebuild only the chunks that lost a mesh.
    for chunk_idx in dirty_sorted {
        let Some(old) = merged.chunks.get_mut(chunk_idx).and_then(Option::take) else {
            continue;
        };
        BLAS_DROPPED.fetch_add(1, Ordering::Relaxed);
        let mut keys = Vec::new();
        let mut inputs = Vec::new();
        let mut written = Vec::new();
        for key in old.keys {
            if !merged.member_chunk.contains_key(&key) {
                continue;
            }
            let Some(prop) = prop_by_key.get(&key) else {
                merged.member_chunk.remove(&key);
                continue;
            };
            let Some(input) = input_of(prop.mesh, buffers, false, rows(prop.placed)) else {
                merged.member_chunk.remove(&key);
                continue;
            };
            keys.push(key);
            inputs.push(input);
            written.extend_from_slice(&prop.number.to_le_bytes());
        }
        if !inputs.is_empty() {
            let base = (from + chunk_idx * chunk_cap) as u32;
            let Some(part) = merged_one_part(device, &inputs, (base, metal), label) else {
                // No memory for the chunk: its meshes are merged again
                // later, as newly settled ones.
                for key in &keys {
                    merged.member_chunk.remove(key);
                }
                continue;
            };
            queue.write_buffer(numbers, u64::from(base) * 4, &written);
            merged.chunks[chunk_idx] = Some(PropChunk {
                slot: old.slot,
                part,
                keys,
            });
            rebuilt.push((chunk_idx, inputs));
            build_counter.fetch_add(1, Ordering::Relaxed);
        }
    }

    // 2. Pack newly settled meshes per `StreamSlot` into empty chunk slots
    //    (prioritizing `primary_slot` first) so different slots never share a
    //    `PropChunk` and unloading slot B never rebuilds slot A's chunks.
    if !to_add.is_empty() {
        let initial_settle = merged.chunks.is_empty();
        // Sort primary slot first, then ascending slot ID.
        to_add.sort_by_key(|(key, _)| (u8::from(key.slot != primary_slot), key.slot));
        let mut remaining = to_add.into_iter().peekable();
        let mut added_chunks = 0usize;
        while let Some(&(first_key, _)) = remaining.peek() {
            if !initial_settle && added_chunks >= 1 {
                break;
            }
            let chunk_slot = first_key.slot;
            let chunk_idx = if let Some(empty_idx) = merged.chunks.iter().position(Option::is_none)
            {
                empty_idx
            } else if merged.chunks.len() < max_chunks {
                merged.chunks.push(None);
                merged.chunks.len() - 1
            } else {
                break;
            };
            let mut keys = Vec::new();
            let mut inputs = Vec::new();
            let mut written = Vec::new();
            while keys.len() < chunk_cap {
                let Some(&(next_key, _)) = remaining.peek() else {
                    break;
                };
                if next_key.slot != chunk_slot {
                    break;
                }
                let Some((key, prop)) = remaining.next() else {
                    break;
                };
                let Some(input) = input_of(prop.mesh, buffers, false, rows(prop.placed)) else {
                    continue;
                };
                merged.member_chunk.insert(key, chunk_idx);
                keys.push(key);
                inputs.push(input);
                written.extend_from_slice(&prop.number.to_le_bytes());
            }
            if !inputs.is_empty() {
                let base = (from + chunk_idx * chunk_cap) as u32;
                let Some(part) = merged_one_part(device, &inputs, (base, metal), label) else {
                    for key in &keys {
                        merged.member_chunk.remove(key);
                    }
                    break;
                };
                queue.write_buffer(numbers, u64::from(base) * 4, &written);
                merged.chunks[chunk_idx] = Some(PropChunk {
                    slot: chunk_slot,
                    part,
                    keys,
                });
                rebuilt.push((chunk_idx, inputs));
                build_counter.fetch_add(1, Ordering::Relaxed);
                added_chunks += 1;
            }
        }
        if remaining.peek().is_none() {
            merged.built = frame;
        }
    }

    rebuilt
}

/// Keeps each `StreamSlot`'s merged room structures up to date independently.
/// A slot is never built again because another one loads or unloads (`H5`).
/// Each frame takes one step (`RoomBuild`) for the primary slot and at most
/// `max_non_primary_chunks` for the others. A slot's old structures are
/// traced until all its new ones are built. Returns the structures to build
/// this frame.
#[allow(clippy::too_many_arguments)]
fn settle_rooms(
    merged: &mut MergedRooms,
    rooms_by_slot: &BTreeMap<StreamSlot, SlotRoomList>,
    rooms_since: &BTreeMap<StreamSlot, (u64, u32)>,
    primary_slot: StreamSlot,
    max_non_primary_chunks: usize,
    (frame, per, metal): (u32, usize, bool),
    buffers: (&RenderAssets<RenderMesh>, &MeshAllocator),
    (device, queue): (&RenderDevice, &RenderQueue),
    (headers, table): (&Buffer, &mut RoomTable),
) -> Vec<(StreamSlot, usize, Vec<Input>)> {
    let mut changed = merged.last_primary != primary_slot;
    merged.last_primary = primary_slot;
    let gone: Vec<StreamSlot> = merged
        .slots
        .keys()
        .copied()
        .filter(|slot| rooms_by_slot.get(slot).is_none_or(|l| l.list.is_empty()))
        .collect();
    for slot in gone {
        if let Some(old) = merged.slots.remove(&slot) {
            changed |= !old.parts.is_empty();
            for part in &old.parts {
                MergedRooms::drop_part(table, part);
            }
            MergedRooms::drop_build(table, old.next);
        }
    }

    let mut to_build: Vec<(StreamSlot, usize, Vec<Input>)> = Vec::new();
    let mut finished: Vec<StreamSlot> = Vec::new();
    let mut too_small: Option<u32> = None;
    let mut neighbours_left = max_non_primary_chunks.max(1);
    let mut order: Vec<StreamSlot> = rooms_by_slot.keys().copied().collect();
    order.sort_by_key(|&slot| (slot != primary_slot, slot));
    for slot in order {
        let Some(SlotRoomList {
            list: rooms,
            generation,
        }) = rooms_by_slot.get(&slot)
        else {
            continue;
        };
        if rooms.is_empty() {
            continue;
        }
        let generation = *generation;
        let is_primary = slot == primary_slot;
        let entry = merged.slots.entry(slot).or_default();
        if entry.seen != generation {
            entry.seen = generation;
            // The list changed under a build, which is begun again once the
            // list stands still.
            MergedRooms::drop_build(table, entry.next.take());
            if !entry.meshes.is_empty()
                && !rooms.iter().any(|room| entry.meshes.contains(&room.mesh))
            {
                changed |= !entry.parts.is_empty();
                for part in entry.parts.drain(..) {
                    MergedRooms::drop_part(table, &part);
                }
                entry.meshes.clear();
                entry.built = None;
            }
        }

        if entry.next.is_none() {
            let complete = entry.built == Some((generation, rooms.len()));
            let look = entry.built.map(|(built, _)| built) != Some(generation)
                || frame.is_multiple_of(STABLE_FRAMES);
            if complete || !look {
                continue;
            }
            let fit: Vec<RoomDraw> = rooms
                .iter()
                .filter(|room| {
                    source_of(room.mesh, buffers, None, true)
                        .is_some_and(|source| source.vertices.is_some())
                })
                .cloned()
                .collect();
            let wanted = (generation, fit.len());
            if entry.wanted != Some(wanted) {
                let first_look = entry.wanted.is_none();
                entry.wanted = Some(wanted);
                entry.since = rooms_since
                    .get(&slot)
                    .filter(|&&(stood, _)| first_look && stood == generation)
                    .map_or(frame, |&(_, since)| since);
            }
            entry.unfit = rooms.len() - fit.len();
            if fit.is_empty()
                || entry.built == Some(wanted)
                || frame.wrapping_sub(entry.since) < STABLE_FRAMES
            {
                continue;
            }
            entry.next = Some(RoomBuild::begin(generation, &fit, per));
        }

        let Some(next) = entry.next.as_mut() else {
            continue;
        };
        if !is_primary && neighbours_left == 0 {
            continue;
        }
        if next.writing.is_none() {
            let packed = next
                .packed
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .try_recv();
            match packed {
                Err(std::sync::mpsc::TryRecvError::Empty) => continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    next.refused = true;
                    next.pieces.clear();
                }
                Ok(rows) => {
                    next.writing = Some(RowsWritten {
                        rows,
                        at: None,
                        written: 0,
                    });
                }
            }
        }
        if let Some(writing) = next.writing.as_mut() {
            if !is_primary {
                neighbours_left -= 1;
            }
            let triangles = writing.rows.triangles();
            if writing.at.is_none() {
                writing.at = table.used.alloc(triangles);
            }
            if let Some(at) = writing.at {
                let end = triangles.min(writing.written + ROOM_ROWS_PER_FRAME);
                table.write(&writing.rows, at, writing.written..end, queue);
                writing.written = end;
            } else if !merged.room_tris_short {
                too_small = Some(triangles);
                continue;
            }
            // Without memory for a larger table, the rooms are built all the
            // same, and their surfaces are left out until there is some.
            if writing.at.is_some() && writing.written < triangles {
                continue;
            }
        }
        if let Some(writing) = next.writing.take() {
            let piece = next.pieces.pop_front().unwrap_or_else(Vec::new);
            let inputs: Vec<Input> = piece
                .iter()
                .filter_map(|room| input_of(room.mesh, buffers, true, rows(room.placed)))
                .collect();
            // The rows were packed for every mesh of the structure, so one
            // that lost a mesh since is built again with the slot.
            let part = (inputs.len() == piece.len())
                .then(|| merged_one_part(device, &inputs, (0, metal), "ray_structures_rooms"))
                .flatten();
            if let Some(part) = part {
                next.meshes.extend(piece.iter().map(|room| room.mesh));
                to_build.push((slot, next.parts.len(), inputs));
                next.parts.push(RoomPart {
                    part,
                    rows: writing.rows,
                    at: writing.at,
                });
            } else {
                table.free(writing.at, &writing.rows);
                next.refused = true;
            }
        }
        if next.pieces.is_empty() {
            finished.push(slot);
        }
    }

    if merged.room_tris_short && frame.is_multiple_of(STABLE_FRAMES) {
        too_small = Some(merged.without_place());
    }
    if let Some(more) = too_small {
        merged.grow_table(table, more, (device, queue));
        changed = true;
    }
    for slot in finished {
        let Some(entry) = merged.slots.get_mut(&slot) else {
            continue;
        };
        let Some(next) = entry.next.take() else {
            continue;
        };
        for part in std::mem::replace(&mut entry.parts, next.parts) {
            MergedRooms::drop_part(table, &part);
        }
        let meshes: usize = entry
            .parts
            .iter()
            .map(|part| part.part.geometries as usize)
            .sum();
        entry.meshes = next.meshes;
        // A build with a piece missing does not count, so the slot is built
        // again `STABLE_FRAMES` frames later, once memory may be free.
        entry.built = (!next.refused).then_some((next.generation, meshes));
        entry.since = frame;
        ROOM_BUILDS.fetch_add(1, Ordering::Relaxed);
        changed = true;
    }
    if changed {
        merged.write_headers(primary_slot, headers, queue);
    }
    to_build
}

/// Builds the structures for this frame, after the tile pass has placed
/// the characters' vertices (`shadow_tiles::draw`). A character's
/// structure is built anew only on a frame in which the skin-once pass
/// placed the vertices again, which is a frame in which a character moved.
/// A swaying mesh's structure is built anew on a frame that moved a vertex
/// of the sway list. A mesh with an instance of its own is built the first
/// time it is shown.
/// The merged structures are built when `settle_props` and `settle_rooms`
/// make them anew. The top-level structure is built every frame.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build(
    structures: Option<ResMut<RayStructures>>,
    queries: Res<RayQueries>,
    ready: Option<Res<Ready>>,
    skin: Option<Res<SkinOnce>>,
    (meshes, allocator): (Res<RenderAssets<RenderMesh>>, Res<MeshAllocator>),
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    (lists, sway): (
        Res<RenderAssets<GpuShaderBuffer>>,
        Option<Res<kjk_game::dangly::SwayWrites>>,
    ),
    mut ctx: RenderContext,
) {
    let Some(mut structures) = structures else {
        return;
    };
    let build_started = Instant::now();
    let structures = &mut *structures;
    structures.frame = structures.frame.wrapping_add(1);
    let frame = structures.frame;
    let RayStructures {
        rooms, rooms_since, ..
    } = structures;
    rooms_since.retain(|slot, _| rooms.contains_key(slot));
    for (&slot, list) in rooms.iter() {
        let since = rooms_since.entry(slot).or_insert((list.generation, frame));
        if since.0 != list.generation {
            *since = (list.generation, frame);
        }
    }
    if !queries.traced || queries.held {
        forget(structures, &mut ctx);
        return;
    }
    let per = geometries_per(&device);
    let buffers = (&*meshes, &*allocator);
    let skinned = skin
        .as_deref()
        .and_then(SkinOnce::skinned)
        .filter(|buffer| buffer.usage().contains(BufferUsages::BLAS_INPUT));
    let skinned_id = skinned.map(Buffer::id);
    let skinned_changed = skinned_id != structures.last_skinned;
    structures.last_skinned = skinned_id;
    let sway_list = lists
        .get(kjk_game::dangly::SWAY.id())
        .map(|list| &list.buffer)
        .filter(|buffer| buffer.usage().contains(BufferUsages::BLAS_INPUT));
    let sway_id = sway_list.map(Buffer::id);
    let sway_changed = sway_id != structures.last_sway;
    structures.last_sway = sway_id;
    let sway_moved = sway.is_some_and(|sway| sway.sent());
    let (pieces, matrices, _moved) = match ready.as_deref() {
        Some(ready) => (ready.ray_pieces(), ready.matrices(), ready.moved()),
        None => (&[][..], &[][..], false),
    };
    // Each instance: which structure, where it is placed, and its number.
    enum Of {
        Posed(u32),
        Swayed(PosedKey),
        Still(AssetId<Mesh>),
        Props(usize, usize),
        Rooms(StreamSlot, usize),
    }
    let primary_slot = structures.primary_slot;
    let mut candidates: Vec<TlasCandidate<(Of, [f32; 12], u32)>> = Vec::new();
    let mut seq = 0u64;
    let mut push_cand = |slot: StreamSlot, kind: TlasKind, item: (Of, [f32; 12], u32)| {
        let tie_break = seq;
        seq += 1;
        candidates.push(TlasCandidate {
            slot,
            kind,
            tie_break,
            payload: item,
        });
    };
    let mut unfit = 0u64;
    let mut character_triangles = 0u64;
    let mut rigid = 0u64;
    let mut active_posed = 0u64;
    // Dirty or unbuilt character pieces to rebuild this frame.
    let mut character_to_build: Vec<(u32, Vec<u32>)> = Vec::new();
    let mut swayed_to_build: Vec<(PosedKey, u32)> = Vec::new();
    type PosedOwnerEntry = (PosedKey, PosedGeom, u32, bool);
    let mut posed_by_owner: HashMap<u32, (u32, Vec<PosedOwnerEntry>)> = HashMap::new();
    for piece in pieces {
        match piece.placed {
            RayPlaced::Posed { first, count } => {
                let Some(source) = skinned
                    .and_then(|_| source_of(piece.mesh, buffers, Some((first, count)), false))
                else {
                    unfit += 1;
                    continue;
                };
                let owner = piece.key.0;
                let entry = posed_by_owner
                    .entry(owner)
                    .or_insert_with(|| (piece.number, Vec::new()));
                entry.1.push((
                    piece.key,
                    PosedGeom {
                        mesh: piece.mesh,
                        first,
                        size: source.size,
                    },
                    source.indices.1,
                    piece.dirty,
                ));
            }
            RayPlaced::Swayed {
                matrix,
                first,
                count,
            } => {
                let Some(&placed) = matrices.get(matrix as usize) else {
                    continue;
                };
                let Some(source) = sway_list
                    .and_then(|_| source_of(piece.mesh, buffers, Some((first, count)), false))
                else {
                    unfit += 1;
                    continue;
                };
                let key = piece.key;
                let need_build = if let Some(held) = structures.swayed.get_mut(&key)
                    && held.mesh == piece.mesh
                    && held.size == source.size
                {
                    let offset_changed = held.first != first;
                    held.first = first;
                    held.shown = frame;
                    !held.built || sway_moved || piece.dirty || offset_changed || sway_changed
                } else {
                    let Some(blas) = new_blas(&device, &source.size, true) else {
                        unfit += 1;
                        continue;
                    };
                    if structures.swayed.contains_key(&key) {
                        BLAS_DROPPED.fetch_add(1, Ordering::Relaxed);
                    }
                    structures.swayed.insert(
                        key,
                        Posed {
                            mesh: piece.mesh,
                            first,
                            blas,
                            size: source.size,
                            built: false,
                            shown: frame,
                        },
                    );
                    true
                };
                if need_build {
                    swayed_to_build.push((key, source.indices.1));
                }
                if let Some(held) = structures.swayed.get(&key) {
                    character_triangles += u64::from(held.size.index_count.unwrap_or(0) / 3);
                }
                push_cand(
                    primary_slot,
                    TlasKind::Character,
                    (Of::Swayed(key), rows(placed), piece.number),
                );
            }
            RayPlaced::Rigid(matrix) => {
                let Some(&placed) = matrices.get(matrix as usize) else {
                    continue;
                };
                if still_structure((&mut structures.still, frame), piece.mesh, buffers, &device) {
                    push_cand(
                        primary_slot,
                        TlasKind::Character,
                        (Of::Still(piece.mesh), rows(placed), piece.number),
                    );
                    rigid += 1;
                } else {
                    unfit += 1;
                }
            }
        }
    }
    let mut posed_owners: Vec<(u32, (u32, Vec<PosedOwnerEntry>))> =
        posed_by_owner.into_iter().collect();
    posed_owners.sort_unstable_by_key(|(owner, _)| *owner);
    for (owner, (number, mut entries)) in posed_owners {
        entries.sort_unstable_by_key(|(key, ..)| *key);
        if entries.len() > per {
            let dropped = entries.len() - per;
            unfit += dropped as u64;
            warn_once!(
                owner,
                dropped,
                per,
                "ray_structures: character owner exceeded device max_blas_geometry_count"
            );
            entries.truncate(per);
        }
        if entries.is_empty() {
            continue;
        }
        // Require matching mesh IDs as well as descriptor sizes so swapping a
        // mesh with identical vertex/index counts never runs an invalid in-place
        // BLAS refit (`PreferUpdate`) against different index topology.
        let same_layout = structures.posed.get(&owner).is_some_and(|held| {
            held.geoms.len() == entries.len()
                && held
                    .geoms
                    .iter()
                    .zip(entries.iter())
                    .all(|(h, (_, g, _, _))| h.mesh == g.mesh && h.size == g.size)
        });
        let need_build = if same_layout {
            let held = structures.posed.get_mut(&owner).unwrap();
            let mut changed = false;
            for (h, (_, g, _, dirty)) in held.geoms.iter_mut().zip(entries.iter()) {
                if h.first != g.first || *dirty {
                    changed = true;
                }
                h.first = g.first;
            }
            held.shown = frame;
            !held.built || changed || skinned_changed
        } else {
            let sizes: Vec<BlasTriangleGeometrySizeDescriptor> =
                entries.iter().map(|(_, g, _, _)| g.size.clone()).collect();
            let Some(blas) = new_blas_multi(&device, &sizes, true) else {
                unfit += entries.len() as u64;
                continue;
            };
            if structures.posed.contains_key(&owner) {
                BLAS_DROPPED.fetch_add(1, Ordering::Relaxed);
            }
            let geoms: Vec<PosedGeom> = entries
                .iter()
                .map(|(_, g, _, _)| PosedGeom {
                    mesh: g.mesh,
                    first: g.first,
                    size: g.size.clone(),
                })
                .collect();
            structures.posed.insert(
                owner,
                PosedGroup {
                    geoms,
                    blas,
                    built: false,
                    shown: frame,
                },
            );
            true
        };
        if need_build {
            let first_indices: Vec<u32> = entries.iter().map(|(_, _, fi, _)| *fi).collect();
            character_to_build.push((owner, first_indices));
        }
        if let Some(held) = structures.posed.get(&owner) {
            for g in &held.geoms {
                character_triangles += u64::from(g.size.index_count.unwrap_or(0) / 3);
            }
            active_posed += held.geoms.len() as u64;
        }
        push_cand(
            primary_slot,
            TlasKind::Character,
            (Of::Posed(owner), IDENTITY, number),
        );
    }
    let posed_before = structures.posed.len();
    structures
        .posed
        .retain(|_, held| frame.wrapping_sub(held.shown) <= KEEP_POSED_FRAMES);
    let swayed_before = structures.swayed.len();
    structures
        .swayed
        .retain(|_, held| frame.wrapping_sub(held.shown) <= KEEP_POSED_FRAMES);
    let dropped_posed = posed_before.saturating_sub(structures.posed.len()) as u64;
    let dropped_swayed = swayed_before.saturating_sub(structures.swayed.len()) as u64;
    if dropped_posed + dropped_swayed > 0 {
        BLAS_DROPPED.fetch_add(dropped_posed + dropped_swayed, Ordering::Relaxed);
    }
    // Settled placeables (0) and settled doors (1) are merged into separate
    // incremental chunks so TLAS instance counts stay small while any opening
    // door or moving placeable only rebuilds its own small chunk.
    let props = std::mem::take(&mut structures.props);
    let prop_inputs = [0, 1].map(|kind| {
        settle_props(
            (&mut structures.merged_props[kind], kind, primary_slot),
            &props,
            (frame, per, queries.metal),
            buffers,
            (&device, &queue, &structures.numbers),
        )
    });
    let mut props_apart = 0u64;
    let mut doors = 0u64;
    for prop in &props {
        let door = prop.number & DOOR != 0;
        if structures.merged_props[kind_of(prop.number)]
            .member_chunk
            .contains_key(&PropKey::of(prop))
        {
            continue;
        }
        if still_structure((&mut structures.still, frame), prop.mesh, buffers, &device) {
            let origin = structures.slot_origin(prop.slot);
            let world_mat = if origin.is_identity() {
                prop.placed
            } else {
                origin.to_tlas_mat() * prop.placed
            };
            push_cand(
                prop.slot,
                TlasKind::PropOrDoor,
                (Of::Still(prop.mesh), rows(world_mat), prop.number),
            );
            if door {
                doors += 1;
            } else {
                props_apart += 1;
            }
        } else {
            unfit += 1;
        }
    }
    for (kind, merged) in structures.merged_props.iter().enumerate() {
        for (chunk_idx, chunk) in merged.chunks.iter().enumerate() {
            if let Some(chunk) = chunk {
                let origin = structures.slot_origin(chunk.slot);
                let xf = if origin.is_identity() {
                    IDENTITY
                } else {
                    rows(origin.to_tlas_mat())
                };
                push_cand(
                    chunk.slot,
                    TlasKind::PropOrDoor,
                    (Of::Props(kind, chunk_idx), xf, MERGED | chunk.part.base),
                );
            }
        }
    }
    let structures_props = props.len();
    structures.props = props;
    // The rooms come last (primary slot strictly before neighbor slots).
    let rooms = std::mem::take(&mut structures.rooms);
    let max_non_primary_chunks =
        kjk_game::hardware_budget::HardwareBudget::current().rt_room_chunks_per_frame;
    let room_inputs = settle_rooms(
        &mut structures.merged_rooms,
        &rooms,
        &structures.rooms_since,
        primary_slot,
        max_non_primary_chunks,
        (frame, per, queries.metal),
        buffers,
        (&device, &queue),
        (&structures.room_geoms, &mut structures.room_tris),
    );
    for (&slot, slot_merged) in &structures.merged_rooms.slots {
        let origin = structures.slot_origin(slot);
        let xf = if origin.is_identity() {
            IDENTITY
        } else {
            rows(origin.to_tlas_mat())
        };
        for (at, part) in slot_merged.parts.iter().enumerate() {
            push_cand(
                slot,
                TlasKind::Room,
                (Of::Rooms(slot, at), xf, ROOM | (part.part.base & 0xffff)),
            );
        }
    }
    let room_meshes: usize = rooms.values().map(|l| l.list.len()).sum();
    structures.rooms = rooms;
    let (instances, dropped) = pack_tlas_instances(primary_slot, candidates, INSTANCES);
    // What the instances hold, and which structures they still use.
    let mut triangles = 0u64;
    for (of, ..) in &instances {
        match of {
            Of::Still(mesh) => {
                if let Some(still) = structures.still.get_mut(mesh) {
                    still.shown = frame;
                    triangles += u64::from(still.size.index_count.unwrap_or(0) / 3);
                }
            }
            Of::Props(kind, chunk_idx) => {
                if let Some(Some(chunk)) = structures.merged_props[*kind].chunks.get(*chunk_idx) {
                    triangles += chunk.part.triangles;
                }
            }
            Of::Posed(_) | Of::Swayed(_) | Of::Rooms(_, _) => {}
        }
    }
    triangles += character_triangles;
    let still_before = structures.still.len();
    structures
        .still
        .retain(|_, still| frame.wrapping_sub(still.shown) <= KEEP_FRAMES);
    let dropped_still = still_before.saturating_sub(structures.still.len()) as u64;
    if dropped_still > 0 {
        BLAS_DROPPED.fetch_add(dropped_still, Ordering::Relaxed);
    }

    // Mark every BLAS that will be built in the coalesced pass below as built
    // before populating TLAS slots so TLAS and all BLASes build in one call.
    let mut valid_char_builds: Vec<(u32, Vec<u32>)> = Vec::new();
    if skinned.is_some() {
        for (owner, first_indices) in character_to_build {
            if let Some(held) = structures.posed.get_mut(&owner)
                && held
                    .geoms
                    .iter()
                    .all(|g| allocator.mesh_index_slice(&g.mesh).is_some())
            {
                held.built = true;
                valid_char_builds.push((owner, first_indices));
            }
        }
    }
    let mut valid_swayed_builds: Vec<(PosedKey, u32)> = Vec::new();
    if sway_list.is_some() {
        for (key, first_index) in swayed_to_build {
            if let Some(held) = structures.swayed.get_mut(&key)
                && allocator.mesh_index_slice(&held.mesh).is_some()
            {
                held.built = true;
                valid_swayed_builds.push((key, first_index));
            }
        }
    }
    let still_to_build: Vec<AssetId<Mesh>> = structures
        .still
        .iter()
        .filter(|(_, still)| !still.built)
        .filter(|(mesh, _)| {
            source_of(**mesh, buffers, None, true).is_some_and(|s| s.vertices.is_some())
        })
        .map(|(&mesh, _)| mesh)
        .collect();
    for &mesh in &still_to_build {
        if let Some(still) = structures.still.get_mut(&mesh) {
            still.built = true;
        }
    }

    let count = instances.len();
    let mut used = 0;
    let mut dependencies = 0u64;
    let mut used_stills: HashSet<AssetId<Mesh>> = HashSet::new();
    let RayStructures {
        tlas,
        posed,
        swayed,
        still,
        merged_props,
        merged_rooms,
        used: was_used,
        ..
    } = structures;
    if let Some(slots) = tlas.get_mut_slice(0..count.max(*was_used)) {
        for slot in slots.iter_mut() {
            *slot = None;
        }
        for (of, transform, number) in &instances {
            let mask = if number & ROOM != 0 {
                ROOM_MASK
            } else if number & DOOR != 0 || matches!(of, Of::Props(1, _)) {
                MASK | PROP_MASK | DOOR_MASK
            } else if number & (PROP | MERGED) != 0 {
                MASK | PROP_MASK
            } else {
                let slot = (number >> 10) & 63;
                MASK | (CHAR_MASK << (slot & 3))
            };
            let blas = match of {
                Of::Posed(key) => posed
                    .get(key)
                    .filter(|held| held.built)
                    .map(|held| &held.blas),
                Of::Swayed(key) => swayed
                    .get(key)
                    .filter(|held| held.built)
                    .map(|held| &held.blas),
                Of::Still(mesh) => still
                    .get(mesh)
                    .filter(|still| still.built)
                    .map(|still| &still.blas),
                Of::Props(kind, chunk_idx) => merged_props[*kind]
                    .chunks
                    .get(*chunk_idx)
                    .and_then(Option::as_ref)
                    .map(|chunk| &chunk.part.blas),
                Of::Rooms(slot, at) => merged_rooms
                    .slots
                    .get(slot)
                    .and_then(|s| s.parts.get(*at))
                    .map(|part| &part.part.blas),
            };
            if let Some(blas) = blas {
                slots[used] = Some(TlasInstance::new(blas, *transform, *number, mask));
                used += 1;
                if !matches!(of, Of::Still(mesh) if !used_stills.insert(*mesh)) {
                    dependencies += 1;
                }
            }
        }
    }
    *was_used = used;

    let mut all_blas: Vec<BlasBuildEntry> = Vec::with_capacity(
        valid_char_builds.len()
            + valid_swayed_builds.len()
            + still_to_build.len()
            + prop_inputs[0].len()
            + prop_inputs[1].len()
            + room_inputs.len(),
    );
    if let Some(skinned) = skinned {
        for (owner, first_indices) in &valid_char_builds {
            if let Some(held) = posed.get(owner) {
                let mut geoms = Vec::with_capacity(held.geoms.len());
                for (g, &first_index) in held.geoms.iter().zip(first_indices.iter()) {
                    if let Some(indices) = allocator.mesh_index_slice(&g.mesh) {
                        geoms.push(BlasTriangleGeometry {
                            size: &g.size,
                            vertex_buffer: skinned,
                            first_vertex: g.first,
                            vertex_stride: skin_once::PLACED,
                            index_buffer: Some(indices.buffer),
                            first_index: Some(first_index),
                            transform_buffer: None,
                            transform_buffer_offset: None,
                        });
                    }
                }
                if geoms.len() == held.geoms.len() {
                    all_blas.push(BlasBuildEntry {
                        blas: &held.blas,
                        geometry: BlasGeometries::TriangleGeometries(geoms),
                    });
                }
            }
        }
    }
    if let Some(list) = sway_list {
        for (key, first_index) in &valid_swayed_builds {
            if let Some(held) = swayed.get(key)
                && let Some(indices) = allocator.mesh_index_slice(&held.mesh)
            {
                all_blas.push(BlasBuildEntry {
                    blas: &held.blas,
                    geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
                        size: &held.size,
                        vertex_buffer: list,
                        first_vertex: held.first,
                        vertex_stride: kjk_game::dangly::SLOT_BYTES as u64,
                        index_buffer: Some(indices.buffer),
                        first_index: Some(*first_index),
                        transform_buffer: None,
                        transform_buffer_offset: None,
                    }]),
                });
            }
        }
    }
    for &mesh in &still_to_build {
        if let Some(s) = still.get(&mesh)
            && let Some(source) = source_of(mesh, buffers, None, true)
            && let Some((vertices, first_vertex, stride)) = source.vertices
        {
            all_blas.push(BlasBuildEntry {
                blas: &s.blas,
                geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
                    size: &s.size,
                    vertex_buffer: vertices,
                    first_vertex,
                    vertex_stride: stride,
                    index_buffer: Some(source.indices.0),
                    first_index: Some(source.indices.1),
                    transform_buffer: None,
                    transform_buffer_offset: None,
                }]),
            });
        }
    }
    for (kind, rebuilt) in prop_inputs.iter().enumerate() {
        for (chunk_idx, inputs) in rebuilt {
            if let Some(Some(chunk)) = merged_props[kind].chunks.get(*chunk_idx) {
                all_blas.push(one_part_entry(&chunk.part, inputs));
            }
        }
    }
    for (slot, part_idx, inputs) in &room_inputs {
        if let Some(part) = merged_rooms.slots.get(slot).and_then(|entry| {
            // The last piece has just taken the old structures' place.
            let parts = entry.next.as_ref().map_or(&entry.parts, |next| &next.parts);
            parts.get(*part_idx)
        }) {
            all_blas.push(one_part_entry(&part.part, inputs));
        }
    }

    let built_characters = !valid_char_builds.is_empty() || !valid_swayed_builds.is_empty();
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let encoder = ctx.command_encoder();
    let span = diagnostics.time_span(encoder, "ray_structures");
    encoder.build_acceleration_structures(all_blas.iter(), [&*tlas]);
    span.end(encoder);

    let chunk_count = |m: &MergedProps| m.chunks.iter().filter(|c| c.is_some()).count() as u64;
    let chunk_geoms = |m: &MergedProps| {
        m.chunks
            .iter()
            .flatten()
            .map(|chunk| u64::from(chunk.part.geometries))
            .sum()
    };
    let room_structures: u64 = merged_rooms
        .slots
        .values()
        .map(|s| s.parts.len() as u64)
        .sum();
    let room_geometries: u64 = merged_rooms
        .slots
        .values()
        .flat_map(|s| s.parts.iter())
        .map(|part| u64::from(part.part.geometries))
        .sum();
    let room_triangles: u64 = merged_rooms
        .slots
        .values()
        .flat_map(|s| s.parts.iter())
        .map(|part| part.part.triangles)
        .sum();
    let room_unfit: u64 = merged_rooms.slots.values().map(|s| s.unfit as u64).sum();
    CHARACTER_STRUCTURES.store(active_posed, Ordering::Relaxed);
    STILL_STRUCTURES.store(still.len() as u64, Ordering::Relaxed);
    INSTANCES_USED.store(used as u64, Ordering::Relaxed);
    DEPENDENCIES.store(dependencies, Ordering::Relaxed);
    TRIANGLES.store(triangles, Ordering::Relaxed);
    CHARACTER_TRIANGLES.store(character_triangles, Ordering::Relaxed);
    DROPPED.store(dropped as u64, Ordering::Relaxed);
    UNFIT.store(unfit, Ordering::Relaxed);
    PROPS.store(structures_props as u64, Ordering::Relaxed);
    PROPS_APART.store(props_apart, Ordering::Relaxed);
    DOORS_APART.store(doors, Ordering::Relaxed);
    RIGID_MESHES.store(rigid, Ordering::Relaxed);
    PROP_STRUCTURES.store(chunk_count(&merged_props[0]), Ordering::Relaxed);
    PROP_GEOMETRIES.store(chunk_geoms(&merged_props[0]), Ordering::Relaxed);
    DOOR_STRUCTURES.store(chunk_count(&merged_props[1]), Ordering::Relaxed);
    DOOR_GEOMETRIES.store(chunk_geoms(&merged_props[1]), Ordering::Relaxed);
    ROOM_STRUCTURES.store(room_structures, Ordering::Relaxed);
    ROOM_GEOMETRIES.store(room_geometries, Ordering::Relaxed);
    ROOM_TRIANGLES.store(room_triangles, Ordering::Relaxed);
    ROOM_MESHES.store(room_meshes as u64, Ordering::Relaxed);
    ROOM_UNFIT.store(room_unfit, Ordering::Relaxed);
    FRAMES.fetch_add(1, Ordering::Relaxed);
    if built_characters {
        CHARACTER_BUILDS.fetch_add(1, Ordering::Relaxed);
    }
    let build_us = build_started.elapsed().as_micros() as u64;
    BUILD_CPU_US.fetch_add(build_us, Ordering::Relaxed);
    BUILD_CPU_MAX_US.fetch_max(build_us, Ordering::Relaxed);
}

/// Drops every structure while nothing is traced, so their memory is given
/// back. The top-level structure is built empty once. A frame that traces
/// again builds them all anew.
fn forget(structures: &mut RayStructures, ctx: &mut RenderContext) {
    if structures.used == 0
        && structures.posed.is_empty()
        && structures.swayed.is_empty()
        && structures.still.is_empty()
        && structures
            .merged_props
            .iter()
            .all(|merged| merged.chunks.is_empty() && merged.standing.is_empty())
        && structures.merged_rooms.slots.is_empty()
    {
        return;
    }
    if let Some(slots) = structures.tlas.get_mut_slice(0..structures.used) {
        for slot in slots.iter_mut() {
            *slot = None;
        }
    }
    structures.used = 0;
    structures.posed.clear();
    structures.swayed.clear();
    structures.last_skinned = None;
    structures.last_sway = None;
    structures.still.clear();
    structures.props.clear();
    structures.merged_props = Default::default();
    structures.merged_rooms = MergedRooms::default();
    structures.room_tris.used.reset();
    structures.rooms.clear();
    structures.rooms_generation = 0;
    ctx.command_encoder()
        .build_acceleration_structures(&[], [&structures.tlas]);
    for count in [
        &CHARACTER_STRUCTURES,
        &STILL_STRUCTURES,
        &INSTANCES_USED,
        &DEPENDENCIES,
        &TRIANGLES,
        &CHARACTER_TRIANGLES,
        &DROPPED,
        &UNFIT,
        &PROPS,
        &PROPS_APART,
        &DOORS_APART,
        &RIGID_MESHES,
        &PROP_STRUCTURES,
        &PROP_GEOMETRIES,
        &DOOR_STRUCTURES,
        &DOOR_GEOMETRIES,
        &ROOM_STRUCTURES,
        &ROOM_GEOMETRIES,
        &ROOM_TRIANGLES,
        &ROOM_MESHES,
        &ROOM_UNFIT,
    ] {
        count.store(0, Ordering::Relaxed);
    }
}

/// Makes the structure of the mesh `id` with no skin in `held` if there is
/// none yet, to be built this frame. Always built non-opaque so candidate
/// filtering in `ray_blocks` runs without `RAY_FLAG_FORCE_NO_OPAQUE` (rooms
/// use `settle_rooms` with `OPAQUE`). False when the mesh cannot have one.
fn still_structure(
    (held, frame): (&mut HashMap<AssetId<Mesh>, Still>, u32),
    id: AssetId<Mesh>,
    buffers: (&RenderAssets<RenderMesh>, &MeshAllocator),
    device: &RenderDevice,
) -> bool {
    let Some(source) = source_of(id, buffers, None, false) else {
        return false;
    };
    // A mesh written anew with another size gets a new structure.
    if let Some(kept) = held.get(&id)
        && kept.size.vertex_count == source.size.vertex_count
        && kept.size.index_count == source.size.index_count
    {
        return true;
    }
    let Some(blas) = new_blas(device, &source.size, false) else {
        return false;
    };
    if held.contains_key(&id) {
        BLAS_DROPPED.fetch_add(1, Ordering::Relaxed);
    }
    held.insert(
        id,
        Still {
            blas,
            size: source.size,
            built: false,
            shown: frame,
        },
    );
    true
}

/// Gives the dump the structures' counts. `instances` are the top-level
/// structure's instances. At the frame's submit, wgpu walks each of them
/// once for each bind group set that holds the structure.
/// `dependencies` are the bottom-level structures the instances use, each
/// counted once. `character_structures` are the characters' placed meshes'
/// structures, and `still_structures` the structures of meshes with an
/// instance of their own. `triangles` are what the instances hold, without
/// the rooms'. `character_builds` counts the frames since the last dump that
/// built the characters' structures, out of `frames`.
fn facts(queries: Res<RayQueries>, mut facts: ResMut<console::DumpFacts>) {
    if !facts.wanted() {
        return;
    }
    let load = |count: &AtomicU64| count.load(Ordering::Relaxed);
    facts.0.insert(
        "ray_structures".into(),
        serde_json::json!({
            "offered": queries.offered,
            "available": queries.available,
            "traced": queries.traced,
            "held": queries.held,
            "instances": load(&INSTANCES_USED),
            "dependencies": load(&DEPENDENCIES),
            "character_structures": load(&CHARACTER_STRUCTURES),
            "still_structures": load(&STILL_STRUCTURES),
            "triangles": load(&TRIANGLES),
            "character_triangles": load(&CHARACTER_TRIANGLES),
            // Instances past `INSTANCES`, and meshes that could not have a
            // structure (no indices, or the position not first in the
            // vertex).
            "dropped": load(&DROPPED),
            "unfit": load(&UNFIT),
            // The placeables' and doors' meshes listed this frame. Of them,
            // `props_apart` placeables' meshes and `doors_apart` doors'
            // meshes have instances of their own, as they moved or appeared
            // within the last `SETTLE_FRAMES` frames. `rigid_meshes` are the
            // characters' weapons and helmets, each with its own instance.
            "props": load(&PROPS),
            "props_apart": load(&PROPS_APART),
            "doors_apart": load(&DOORS_APART),
            "rigid_meshes": load(&RIGID_MESHES),
            // The placeables' merged structures, their geometries, and how
            // many times they were built since the run started.
            "prop_structures": load(&PROP_STRUCTURES),
            "prop_geometries": load(&PROP_GEOMETRIES),
            "prop_builds": load(&PROP_BUILDS),
            // The same for the doors' merged structures.
            "door_structures": load(&DOOR_STRUCTURES),
            "door_geometries": load(&DOOR_GEOMETRIES),
            "door_builds": load(&DOOR_BUILDS),
            "frames": FRAMES.swap(0, Ordering::Relaxed),
            "character_builds": CHARACTER_BUILDS.swap(0, Ordering::Relaxed),
            // The rooms' merged structures, their geometries and triangles,
            // which `triangles` leaves out. `room_meshes` are the room
            // meshes listed, and `room_unfit` those that could not be
            // merged. `room_moving` are the room meshes left out because
            // they move. `room_lists` counts how many times the room list
            // was made, and `room_builds` how many times the rooms' merged
            // structures were built, since the run started.
            "room_structures": load(&ROOM_STRUCTURES),
            "room_geometries": load(&ROOM_GEOMETRIES),
            "room_triangles": load(&ROOM_TRIANGLES),
            "room_meshes": load(&ROOM_MESHES),
            "room_unfit": load(&ROOM_UNFIT),
            "room_moving": load(&ROOM_MOVING),
            "room_lists": load(&ROOM_LISTS),
            "room_builds": load(&ROOM_BUILDS),
            "blas_created": BLAS_CREATED.swap(0, Ordering::Relaxed),
            "blas_dropped": BLAS_DROPPED.swap(0, Ordering::Relaxed),
            "build_cpu_us": BUILD_CPU_US.swap(0, Ordering::Relaxed),
            "build_cpu_max_us": BUILD_CPU_MAX_US.swap(0, Ordering::Relaxed),
        }),
    );
}

/// Verifies `gather_rooms` per-`StreamSlot` generation isolation, `RemovedComponents`
/// slot routing (`M6`), spatial sorting (`H6`), and RT-off zero-work invariance
/// inside a real Bevy `App` (invoked by M2 probes).
#[cfg(feature = "probes")]
pub fn probe_gather_rooms_slot_isolation() -> Result<String, String> {
    let mut app = App::new();
    app.insert_resource(RayQueries {
        offered: true,
        available: true,
        traced: true,
        held: false,
        metal: false,
    })
    .insert_resource(PrimaryRaySlot(StreamSlot(1)))
    .init_resource::<RayRooms>()
    .init_resource::<SlotOrigins>()
    .init_resource::<Assets<Mesh>>()
    .add_systems(Update, gather_rooms);

    let mesh_a1 = app
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Mesh::new(
            bevy::mesh::PrimitiveTopology::TriangleList,
            bevy::asset::RenderAssetUsages::default(),
        ));
    let mesh_a2 = app
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Mesh::new(
            bevy::mesh::PrimitiveTopology::TriangleList,
            bevy::asset::RenderAssetUsages::default(),
        ));
    let mesh_b1 = app
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Mesh::new(
            bevy::mesh::PrimitiveTopology::TriangleList,
            bevy::asset::RenderAssetUsages::default(),
        ));

    // Spawn Slot 1 rooms (one explicit RaySlot(1), one unmarked defaulting to PrimaryRaySlot(1)).
    let s1_a = app
        .world_mut()
        .spawn((
            Mesh3d(mesh_a1.clone()),
            GlobalTransform::from_xyz(100.0, 0.0, 0.0),
            RayRoom(0),
            RaySlot(StreamSlot(1)),
        ))
        .id();
    let s1_b = app
        .world_mut()
        .spawn((
            Mesh3d(mesh_a2.clone()),
            GlobalTransform::from_xyz(1.0, 0.0, 0.0),
            RayRoom(1),
        ))
        .id();
    app.update();

    let slot1_gen_initial = app
        .world()
        .resource::<RayRooms>()
        .slots
        .get(&StreamSlot(1))
        .map(|s| (s.generation, s.list.len(), s.list[0].placed.w_axis.x))
        .ok_or("slot 1 missing after initial gather_rooms")?;
    if slot1_gen_initial.1 != 2 {
        return Err(format!(
            "expected 2 rooms in slot 1, got {}",
            slot1_gen_initial.1
        ));
    }
    // Spatial sort should place x=1.0 before x=100.0.
    if slot1_gen_initial.2 > 50.0 {
        return Err(format!(
            "spatial sort failed: first room x={}",
            slot1_gen_initial.2
        ));
    }

    // Stream in Slot 2 room -> Slot 1's generation MUST NOT bump!
    let slot2_ent = app
        .world_mut()
        .spawn((
            Mesh3d(mesh_b1.clone()),
            GlobalTransform::from_xyz(500.0, 0.0, 0.0),
            RayRoom(0),
            RaySlot(StreamSlot(2)),
        ))
        .id();
    app.update();

    let (s1_after_add, s2_after_add) = {
        let rr = app.world().resource::<RayRooms>();
        (
            rr.slots.get(&StreamSlot(1)).map(|s| s.generation),
            rr.slots
                .get(&StreamSlot(2))
                .map(|s| (s.generation, s.list.len())),
        )
    };
    if s1_after_add != Some(slot1_gen_initial.0) {
        return Err(format!(
            "slot 1 generation bumped when slot 2 loaded: {:?} vs {}",
            s1_after_add, slot1_gen_initial.0
        ));
    }
    if s2_after_add.map(|(_, len)| len) != Some(1) {
        return Err(format!("slot 2 expected 1 room, got {s2_after_add:?}"));
    }

    // Despawn Slot 2 room -> RemovedComponents routes ONLY to Slot 2; Slot 1 untouched!
    app.world_mut().entity_mut(slot2_ent).despawn();
    app.update();

    let (s1_after_rm, s2_present) = {
        let rr = app.world().resource::<RayRooms>();
        (
            rr.slots.get(&StreamSlot(1)).map(|s| s.generation),
            rr.slots.contains_key(&StreamSlot(2)),
        )
    };
    if s1_after_rm != Some(slot1_gen_initial.0) || s2_present {
        return Err(format!(
            "slot 2 removal leaked into slot 1 or left slot 2 behind: s1={s1_after_rm:?}, s2_present={s2_present}"
        ));
    }

    // H3 regression check: hiding slot 1 with `DormantCell` empties slot 1, and
    // promoting slot 1 (removing `DormantCell`) MUST repopulate slot 1's 2 rooms!
    app.world_mut()
        .entity_mut(s1_a)
        .insert(kjk_game::scene::DormantCell);
    app.world_mut()
        .entity_mut(s1_b)
        .insert(kjk_game::scene::DormantCell);
    app.update();
    if app
        .world()
        .resource::<RayRooms>()
        .slots
        .contains_key(&StreamSlot(1))
    {
        return Err("H3: dormant slot 1 rooms were not excluded from RayRooms!".into());
    }
    app.world_mut()
        .entity_mut(s1_a)
        .remove::<kjk_game::scene::DormantCell>();
    app.world_mut()
        .entity_mut(s1_b)
        .remove::<kjk_game::scene::DormantCell>();
    app.update();
    let revived = app
        .world()
        .resource::<RayRooms>()
        .slots
        .get(&StreamSlot(1))
        .map_or(0, |s| s.list.len());
    if revived != 2 {
        return Err(format!(
            "H3: removing DormantCell failed to repopulate slot 1 RayRooms (got {revived}, expected 2)!"
        ));
    }

    // RT-off zero-work check: turning traced=false clears lists and does no work.
    app.world_mut().resource_mut::<RayQueries>().traced = false;
    app.update();
    let gen_after_off = app.world().resource::<RayRooms>().generation;
    app.update();
    let gen_after_off_2 = app.world().resource::<RayRooms>().generation;
    if !app.world().resource::<RayRooms>().slots.is_empty() || gen_after_off != gen_after_off_2 {
        return Err("RT-off did not short-circuit cleanly".into());
    }

    Ok(format!(
        "slot 1 gen stayed {} across slot 2 load/unload; spatial sort & RT-off verified",
        slot1_gen_initial.0
    ))
}
