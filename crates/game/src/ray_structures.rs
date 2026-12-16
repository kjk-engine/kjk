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
//!   with a geometry for each mesh (`RayRoom`, `MergedRooms`). Skies,
//!   backdrops and see-through meshes are left out (`scene`'s
//!   `Spawner::walled`). The merged structures are built again only once
//!   the list of room meshes has stayed the same for `STABLE_FRAMES`
//!   frames. The old ones are traced meanwhile. When no mesh of the old ones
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

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
use bevy::render::{Extract, ExtractSchedule, MainWorld, RenderApp, RenderStartup};

use crate::material::OdysseyMaterial;
use crate::shadow_tiles::{ModelMeshes, RayPlaced, Ready};
use crate::skin_once::{self, SkinOnce};

/// The features a card without ray queries lacks. `KJK_RAYS=off` takes
/// them away from the render device as it is made.
pub const RAY_FEATURES: WgpuFeatures = WgpuFeatures::EXPERIMENTAL_RAY_QUERY
    .union(WgpuFeatures::EXPERIMENTAL_RAY_HIT_VERTEX_RETURN)
    .union(WgpuFeatures::EXTENDED_ACCELERATION_STRUCTURE_VERTEX_FORMATS)
    .union(WgpuFeatures::ACCELERATION_STRUCTURE_BINDING_ARRAY);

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
const KEEP_POSED_FRAMES: u32 = 180;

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

/// Extra mask bit carried only by characters (`MASK | CHAR_MASK = 17`) so
/// character-only rays (such as baked-room fitted light shadows) skip
/// placeables and doors in hardware BVH traversal.
const CHAR_MASK: u8 = 16;

/// What `KJK_RAYS` asks for: Some(true) for `on`, Some(false) for `off`,
/// and None when it is unset.
pub fn asked() -> Option<bool> {
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| match std::env::var("KJK_RAYS").as_deref() {
        Ok("on") => Some(true),
        Ok("off") => Some(false),
        _ => None,
    })
}

/// Whether the structures can be built this run. It is set when the
/// plugins finish (`RayStructuresPlugin::finish`). The material's static
/// functions read it, as they cannot read a resource.
static AVAILABLE: AtomicBool = AtomicBool::new(false);

/// Whether ray-traced acceleration structures are actively traced this frame
/// (`RayQueries::traced`). Material specialization reads it alongside `available()`.
static TRACED_IN_SHADERS: AtomicBool = AtomicBool::new(false);

/// Whether the structures can be built this run (`RayQueries::available`).
/// The Odyssey material's layout then has the top-level structure, and a
/// build can read Bevy's buffers.
pub fn available() -> bool {
    AVAILABLE.load(Ordering::Relaxed)
}

/// How many times the rooms' merged structures were built since the run
/// started.
pub fn room_builds() -> u64 {
    ROOM_BUILDS.load(Ordering::Relaxed)
}

/// Whether ray-traced structures are actively traced (`RayQueries::traced`).
pub fn traced_in_shaders() -> bool {
    TRACED_IN_SHADERS.load(Ordering::Relaxed)
}

/// Records whether ray-traced structures are actively traced for material
/// key specialization.
pub fn set_traced_in_shaders(traced: bool) {
    TRACED_IN_SHADERS.store(traced, Ordering::Relaxed);
}

/// Whether the card offers ray queries, whether the structures can be
/// built, and whether they are built and traced this frame. It is in the
/// main world and the render world. The first two are set when the plugins
/// finish, after Bevy has made the render device. `traced` is chosen each
/// frame in the main world (`choose`) and copied to the render world.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct RayQueries {
    /// The render device has `WgpuFeatures::EXPERIMENTAL_RAY_QUERY`.
    pub offered: bool,
    /// The card offers ray queries and `KJK_RAYS` is not `off`. The options
    /// then offer Shadows at Ultra.
    pub available: bool,
    /// The structures are built and traced this frame. They are available,
    /// Shadows is at Ultra or `KJK_RAYS=on` asks for it, and the
    /// anti-aliasing is TAA or DLSS.
    pub traced: bool,
    /// The scene cameras are currently held on the warm-up layer while
    /// pipelines compile (`lifecycle_view::SceneHold`). Structures are kept
    /// empty without rebuilding BLAS/TLAS until the hold lifts.
    pub held: bool,
    /// The backend is Metal. A merged structure's matrices are then written
    /// as Metal reads them (`matrix_bytes`).
    pub metal: bool,
}

/// On a door's model root. Its meshes get structures as a placeable's do.
#[derive(Component, Clone, Copy, Debug)]
pub struct DoorModel;

/// One casting mesh of a placeable or a door: its mesh, where it is placed,
/// its instance's number, and whether it is opaque. A mesh cut by a
/// texture is not opaque.
#[derive(Clone, Copy, Debug)]
struct PropDraw {
    mesh: AssetId<Mesh>,
    placed: Mat4,
    number: u32,
    opaque: bool,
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

/// The rooms' meshes, listed in the main world while the structures are
/// traced. The list is made again only when a room mesh appears, goes,
/// moves or changes its mesh, and `generation` then counts up. The render
/// world copies the list only when the generation changed.
#[derive(Resource, Default)]
struct RayRooms {
    generation: u64,
    list: Vec<RoomDraw>,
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
        app.init_resource::<RayQueries>().add_systems(Last, facts);
    }

    /// Asks the render device whether it offers ray queries. With the
    /// structures available, has Bevy make its vertex and index buffers so
    /// that a structure can be built from them. Adds the systems that choose
    /// whether the structures are traced and that build them. Bevy makes its
    /// mesh allocator after this.
    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        let offered = render_app
            .world()
            .get_resource::<RenderDevice>()
            .is_some_and(|device| {
                device
                    .features()
                    .contains(WgpuFeatures::EXPERIMENTAL_RAY_QUERY)
            });
        let metal = render_app
            .world()
            .get_resource::<RenderAdapterInfo>()
            .is_some_and(|adapter| Backends::from(adapter.backend) == Backends::METAL);
        let queries = RayQueries {
            offered,
            available: offered && asked() != Some(false),
            traced: false,
            held: false,
            metal,
        };
        AVAILABLE.store(queries.available, Ordering::Relaxed);
        info!(
            offered = queries.offered,
            metal,
            available = queries.available,
            asked = ?asked(),
            "ray queries"
        );
        render_app.insert_resource(queries);
        if queries.available {
            // The skin-once pass reads the vertex buffers, and the
            // structures are built from them and the index buffers.
            render_app
                .world_mut()
                .get_resource_or_init::<MeshAllocatorSettings>()
                .extra_buffer_usages |= BufferUsages::STORAGE | BufferUsages::BLAS_INPUT;
            render_app
                .add_systems(RenderStartup, init)
                .add_systems(
                    ExtractSchedule,
                    (
                        extract_traced,
                        extract.run_if(resource_exists::<RayStructures>),
                    ),
                )
                .add_systems(
                    RenderGraph,
                    build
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
                .get_mut(&crate::dangly::SWAY)
        {
            list.buffer_usage |= BufferUsages::BLAS_INPUT;
        }
        if queries.available {
            app.init_resource::<RayProps>()
                .init_resource::<RayRooms>()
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
    settings: Res<crate::shadows::ShadowSettings>,
    temporal: Option<Res<crate::temporal::Temporal>>,
    mut queries: ResMut<RayQueries>,
) {
    let ultra = *settings == crate::shadows::ShadowSettings::Ultra || asked() == Some(true);
    let blended = temporal.is_some_and(|temporal| temporal.used.temporal());
    let traced = queries.available && ultra && blended;
    TRACED_IN_SHADERS.store(traced, Ordering::Relaxed);
    if queries.traced != traced {
        info!(traced, "ray-traced shadows");
        queries.traced = traced;
    }
}

/// Copies whether the structures are traced and whether the scene is held for
/// pipeline warm-up into the render world.
fn extract_traced(
    main: Extract<Res<RayQueries>>,
    hold: Extract<Option<Res<crate::lifecycle_view::SceneHold>>>,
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

/// A character's mesh's structure, built from the placed vertices. Keyed by
/// stable `(owner_model, mesh, ordinal)` so shifting `SkinOnce` offsets never
/// invalidates the BLAS handle. `first` is its current first vertex in the
/// vertex buffer, and `shown` is the last frame an instance used it.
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

/// A placeable's mesh as it stands this frame: its mesh, where it is
/// placed, its number, and whether it is opaque. A mesh with the same key on
/// two frames stood still between them.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PropKey {
    mesh: AssetId<Mesh>,
    placed: [u32; 16],
    number: u32,
    opaque: bool,
}

impl PropKey {
    fn of(prop: &PropDraw) -> Self {
        Self {
            mesh: prop.mesh,
            placed: prop.placed.to_cols_array().map(f32::to_bits),
            number: prop.number,
            opaque: prop.opaque,
        }
    }
}

/// One chunk of merged static placeables and the keys currently inside it.
struct PropChunk {
    part: Part,
    keys: Vec<PropKey>,
}

/// The placeables' chunked merged structures. Doors are never merged here;
/// they stay as individual cached `Still` structures moved via TLAS transforms.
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

/// The rooms' merged structures.
#[derive(Default)]
struct MergedRooms {
    parts: Vec<Part>,
    /// The meshes in them.
    meshes: HashSet<AssetId<Mesh>>,
    /// The generation of the room list they were built from, and how many
    /// of its meshes they hold.
    built: Option<(u64, usize)>,
    /// The same for the list as it stands now, and the frame from which it
    /// has stood so.
    wanted: Option<(u64, usize)>,
    since: u32,
    /// The generation of the room list last looked at.
    seen: u64,
    /// The listed room meshes that could not be merged.
    unfit: usize,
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
    room_tris: Buffer,
    /// Allocated triangle capacity of `room_tris`.
    room_tris_cap: usize,
    posed: HashMap<PosedKey, Posed>,
    swayed: HashMap<PosedKey, Posed>,
    last_skinned: Option<BufferId>,
    last_sway: Option<BufferId>,
    still: HashMap<AssetId<Mesh>, Still>,
    /// This frame's placeables and doors (`RayProps`).
    props: Vec<PropDraw>,
    /// The placeables' (0) and doors' (1) chunked merged structures.
    merged_props: [MergedProps; 2],
    /// The rooms' meshes (`RayRooms`), and the generation of the list they
    /// were copied from.
    rooms: Vec<RoomDraw>,
    rooms_generation: u64,
    merged_rooms: MergedRooms,
    /// How many instances the top-level structure held last frame.
    used: usize,
    frame: u32,
}

impl RayStructures {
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
        &self.room_tris
    }
}

/// Makes the top-level structure, the empty stand-in structure, and the
/// numbers buffer. Builds both top-level structures empty once, as a structure
/// must be built before a shader may read it.
fn init(mut commands: Commands, device: Res<RenderDevice>, queue: Res<RenderQueue>) {
    let tlas = device.wgpu_device().create_tlas(&CreateTlasDescriptor {
        label: Some("ray_structures"),
        flags: AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: AccelerationStructureUpdateMode::Build,
        max_instances: INSTANCES as u32,
    });
    let empty_tlas = device.wgpu_device().create_tlas(&CreateTlasDescriptor {
        label: Some("ray_structures_empty"),
        flags: AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: AccelerationStructureUpdateMode::Build,
        max_instances: 0,
    });
    let numbers = device.create_buffer(&BufferDescriptor {
        label: Some("ray_structures_numbers"),
        size: (NUMBERS * 4) as u64,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let room_geoms = device.create_buffer(&BufferDescriptor {
        label: Some("ray_structures_room_geoms"),
        size: (ROOM_GEOMS * 8) as u64,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let room_tris = device.create_buffer(&BufferDescriptor {
        label: Some("ray_structures_room_tris"),
        size: (INITIAL_ROOM_TRIS as u64) * ROOM_TRI_BYTES,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("ray_structures_first"),
    });
    encoder.build_acceleration_structures(&[], [&tlas, &empty_tlas]);
    queue.submit([encoder.finish()]);
    commands.insert_resource(RayStructures {
        tlas,
        empty_tlas,
        numbers,
        room_geoms,
        room_tris,
        room_tris_cap: INITIAL_ROOM_TRIS,
        posed: HashMap::new(),
        swayed: HashMap::new(),
        last_skinned: None,
        last_sway: None,
        still: HashMap::new(),
        props: Vec::new(),
        merged_props: Default::default(),
        rooms: Vec::new(),
        rooms_generation: 0,
        merged_rooms: MergedRooms::default(),
        used: 0,
        frame: 0,
    });
}

/// Lists the casting meshes of the shown placeables and doors, each with
/// where it is placed, while the structures are traced. A placeable casts
/// when it has a shadow box (`shadows::ShadowBox`), which is what gets its
/// kept tiles. A skinned mesh is left out.
#[allow(clippy::type_complexity)]
fn gather_props(
    queries: Res<RayQueries>,
    roots: Query<
        (
            &crate::scene::SceneModel,
            &InheritedVisibility,
            Has<DoorModel>,
        ),
        Or<(With<crate::shadows::ShadowBox>, With<DoorModel>)>,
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
    props.0.clear();
    if !queries.traced {
        return;
    }
    for (model, shown, door) in &roots {
        if !shown.get() {
            continue;
        }
        let number = (model.index as u32 & 0x3ff) | PROP | if door { DOOR } else { 0 };
        for &entity in models.of(model.index) {
            let Ok((mesh, placed, shown, material)) = meshes.get(entity) else {
                continue;
            };
            if !shown.get() {
                continue;
            }
            // A mesh casts as it does into a kept tile.
            let Some(cut) = materials
                .get(&material.0)
                .and_then(crate::shadow_tiles::casts)
            else {
                continue;
            };
            props.0.push(PropDraw {
                mesh: mesh.id(),
                placed: placed.to_matrix(),
                number,
                opaque: cut.is_none(),
            });
        }
    }
}

/// Lists the rooms' meshes, each with where it is placed, while the
/// structures are traced. The list is made again only on a frame on which
/// a room mesh appeared, went, moved or changed its mesh, or the structures
/// began to be traced. Rooms are listed whether they are shown or not, as a
/// wall of a room the camera cannot see still stops a fight's light. While
/// nothing is traced, the list is empty.
///
/// A room mesh that still moves `STABLE_FRAMES` frames after it was first
/// seen is left out of the list from then on (`RayRooms::moving`), and its
/// moves no longer make the list again. Such a mesh stops no ray.
#[allow(clippy::type_complexity)]
fn gather_rooms(
    queries: Res<RayQueries>,
    rooms: Query<
        (
            Entity,
            &Mesh3d,
            &GlobalTransform,
            &RayRoom,
            Option<&RayTriSurface>,
        ),
        With<RayRoom>,
    >,
    changed: Query<
        (Entity, Ref<Mesh3d>),
        (
            With<RayRoom>,
            Or<(Changed<GlobalTransform>, Changed<Mesh3d>)>,
        ),
    >,
    mut removed: RemovedComponents<RayRoom>,
    mut list: ResMut<RayRooms>,
) {
    let list = &mut *list;
    list.frame = list.frame.wrapping_add(1);
    // Read every frame, so that a room left while nothing was traced is not
    // counted later.
    let mut gone = false;
    for entity in removed.read() {
        list.seen.remove(&entity);
        list.moving.remove(&entity);
        gone = true;
    }
    if !queries.traced {
        if list.traced || !list.list.is_empty() {
            list.list.clear();
            list.traced = false;
            list.generation += 1;
        }
        return;
    }
    let mut fresh = false;
    for (entity, mesh) in &changed {
        if list.moving.contains(&entity) && !mesh.is_changed() {
            continue;
        }
        fresh = true;
        if let Some(&first) = list.seen.get(&entity)
            && list.frame.wrapping_sub(first) > STABLE_FRAMES
            && !mesh.is_changed()
        {
            list.moving.insert(entity);
        }
    }
    if list.traced && !gone && !fresh {
        return;
    }
    let frame = list.frame;
    let mut made = Vec::with_capacity(list.list.len());
    for (entity, mesh, placed, ray_room, tri_surf) in &rooms {
        list.seen.entry(entity).or_insert(frame);
        if !list.moving.contains(&entity) {
            let draw = RoomDraw {
                mesh: mesh.id(),
                placed: placed.to_matrix(),
                room: ray_room.0.min(255) as u8,
                tris: tri_surf.map(|s| Arc::clone(&s.0)),
            };
            made.push((entity, draw));
        }
    }
    // In the entities' order, as a query's order changes when an entity
    // gains or loses a component.
    made.sort_unstable_by_key(|(entity, _)| *entity);
    let made: Vec<RoomDraw> = made.into_iter().map(|(_, draw)| draw).collect();
    ROOM_MOVING.store(list.moving.len() as u64, Ordering::Relaxed);
    // A list with the same meshes in the same places, in the same order,
    // is not made again. In the Peragus hangar the room meshes were
    // otherwise listed again every few frames, and the structures were
    // never built while game time ran.
    if list.traced && made == list.list {
        return;
    }
    ROOM_LISTS.fetch_add(1, Ordering::Relaxed);
    list.list = made;
    list.traced = true;
    list.generation += 1;
}

/// Takes this frame's placeables and doors into the render world, and the
/// rooms' meshes when their list was made again.
fn extract(mut main: ResMut<MainWorld>, structures: Option<ResMut<RayStructures>>) {
    let Some(mut structures) = structures else {
        return;
    };
    if let Some(mut theirs) = main.get_resource_mut::<RayProps>() {
        std::mem::swap(&mut structures.props, &mut theirs.0);
    }
    if let Some(theirs) = main.get_resource::<RayRooms>()
        && theirs.generation != structures.rooms_generation
    {
        structures.rooms.clone_from(&theirs.list);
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

/// A new bottom-level structure for one mesh of `size`.
fn new_blas(device: &RenderDevice, size: &BlasTriangleGeometrySizeDescriptor, fast: bool) -> Blas {
    BLAS_CREATED.fetch_add(1, Ordering::Relaxed);
    device.wgpu_device().create_blas(
        &CreateBlasDescriptor {
            label: Some("ray_structures_mesh"),
            flags: if fast {
                AccelerationStructureFlags::PREFER_FAST_BUILD
            } else {
                AccelerationStructureFlags::PREFER_FAST_TRACE
            },
            update_mode: AccelerationStructureUpdateMode::Build,
        },
        BlasGeometrySizeDescriptors::Triangles {
            descriptors: vec![size.clone()],
        },
    )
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

/// New merged structures for `inputs`, with at most `per` geometries in
/// each. Each geometry's matrix is written to the structure's transform
/// buffer as the buffer is made. `part_entries` builds the structures.
fn merged_parts(
    device: &RenderDevice,
    inputs: &[Input],
    (per, metal): (usize, bool),
    label: &'static str,
) -> Vec<Part> {
    inputs
        .chunks(per)
        .enumerate()
        .map(|(at, chunk)| {
            let mut bytes = Vec::with_capacity(chunk.len() * MATRIX_BYTES as usize);
            for input in chunk {
                bytes.extend_from_slice(&matrix_bytes(input.placed, metal));
            }
            let transforms = device.create_buffer_with_data(&BufferInitDescriptor {
                label: Some(label),
                contents: &bytes,
                usage: BufferUsages::BLAS_INPUT,
            });
            BLAS_CREATED.fetch_add(1, Ordering::Relaxed);
            let blas = device.wgpu_device().create_blas(
                &CreateBlasDescriptor {
                    label: Some(label),
                    flags: AccelerationStructureFlags::PREFER_FAST_TRACE
                        | AccelerationStructureFlags::USE_TRANSFORM,
                    update_mode: AccelerationStructureUpdateMode::Build,
                },
                BlasGeometrySizeDescriptors::Triangles {
                    descriptors: chunk.iter().map(|input| input.size.clone()).collect(),
                },
            );
            Part {
                blas,
                transforms,
                geometries: chunk.len() as u32,
                triangles: chunk
                    .iter()
                    .map(|input| u64::from(input.size.index_count.unwrap_or(0) / 3))
                    .sum(),
                base: (at * per) as u32,
            }
        })
        .collect()
}

/// The entries that build `parts` from `inputs`, as `merged_parts` made
/// them with at most `per` geometries in each.
fn part_entries<'a>(parts: &'a [Part], inputs: &'a [Input], per: usize) -> Vec<BlasBuildEntry<'a>> {
    parts
        .iter()
        .zip(inputs.chunks(per))
        .map(|(part, chunk)| BlasBuildEntry {
            blas: &part.blas,
            geometry: BlasGeometries::TriangleGeometries(
                chunk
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
        })
        .collect()
}

/// Builds one merged `Part` for `inputs` at numbers-buffer offset `base`.
fn merged_one_part(
    device: &RenderDevice,
    inputs: &[Input],
    (base, metal): (u32, bool),
    label: &'static str,
) -> Part {
    let mut bytes = Vec::with_capacity(inputs.len() * MATRIX_BYTES as usize);
    for input in inputs {
        bytes.extend_from_slice(&matrix_bytes(input.placed, metal));
    }
    let transforms = device.create_buffer_with_data(&BufferInitDescriptor {
        label: Some(label),
        contents: &bytes,
        usage: BufferUsages::BLAS_INPUT,
    });
    BLAS_CREATED.fetch_add(1, Ordering::Relaxed);
    let blas = device.wgpu_device().create_blas(
        &CreateBlasDescriptor {
            label: Some(label),
            flags: AccelerationStructureFlags::PREFER_FAST_TRACE
                | AccelerationStructureFlags::USE_TRANSFORM,
            update_mode: AccelerationStructureUpdateMode::Build,
        },
        BlasGeometrySizeDescriptors::Triangles {
            descriptors: inputs.iter().map(|input| input.size.clone()).collect(),
        },
    );
    Part {
        blas,
        transforms,
        geometries: inputs.len() as u32,
        triangles: inputs
            .iter()
            .map(|input| u64::from(input.size.index_count.unwrap_or(0) / 3))
            .sum(),
        base,
    }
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
    (merged, kind): (&mut MergedProps, usize),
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
            if source_of(prop.mesh, buffers, None, prop.opaque)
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
            let Some(input) = input_of(prop.mesh, buffers, prop.opaque, rows(prop.placed)) else {
                merged.member_chunk.remove(&key);
                continue;
            };
            keys.push(key);
            inputs.push(input);
            written.extend_from_slice(&prop.number.to_le_bytes());
        }
        if !inputs.is_empty() {
            let base = (from + chunk_idx * chunk_cap) as u32;
            let part = merged_one_part(device, &inputs, (base, metal), label);
            queue.write_buffer(numbers, u64::from(base) * 4, &written);
            merged.chunks[chunk_idx] = Some(PropChunk { part, keys });
            rebuilt.push((chunk_idx, inputs));
            build_counter.fetch_add(1, Ordering::Relaxed);
        }
    }

    // 2. Pack newly settled meshes into empty chunk slots (or append new
    //    chunks) without disturbing existing untouched chunks.
    if !to_add.is_empty() {
        let mut remaining = to_add.into_iter().peekable();
        while remaining.peek().is_some() {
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
                let Some((key, prop)) = remaining.next() else {
                    break;
                };
                let Some(input) = input_of(prop.mesh, buffers, prop.opaque, rows(prop.placed))
                else {
                    continue;
                };
                merged.member_chunk.insert(key, chunk_idx);
                keys.push(key);
                inputs.push(input);
                written.extend_from_slice(&prop.number.to_le_bytes());
            }
            if !inputs.is_empty() {
                let base = (from + chunk_idx * chunk_cap) as u32;
                let part = merged_one_part(device, &inputs, (base, metal), label);
                queue.write_buffer(numbers, u64::from(base) * 4, &written);
                merged.chunks[chunk_idx] = Some(PropChunk { part, keys });
                rebuilt.push((chunk_idx, inputs));
                build_counter.fetch_add(1, Ordering::Relaxed);
            }
        }
        merged.built = frame;
    }

    rebuilt
}

/// Keeps the rooms' merged structures up to date with the room list
/// `rooms` of the generation `generation`, and returns the geometries to
/// build when it makes them anew. They are made anew once the list, and how
/// many of its meshes are on the GPU, have stayed the same for
/// `STABLE_FRAMES` frames. Until then the old ones are traced. When no mesh
/// of the old ones is listed any more, the area was left, and they are
/// dropped at once.
fn settle_rooms(
    merged: &mut MergedRooms,
    (rooms, generation): (&[RoomDraw], u64),
    (frame, per, metal): (u32, usize, bool),
    buffers: (&RenderAssets<RenderMesh>, &MeshAllocator),
    (device, queue): (&RenderDevice, &RenderQueue),
    surfaces: (&Buffer, &mut Buffer, &mut usize),
) -> Option<Vec<Input>> {
    if merged.seen != generation {
        merged.seen = generation;
        if !merged.meshes.is_empty() && !rooms.iter().any(|room| merged.meshes.contains(&room.mesh))
        {
            merged.parts.clear();
            merged.meshes.clear();
            merged.built = None;
        }
    }
    let complete = merged.built == Some((generation, rooms.len()));
    // A list built while some of its meshes were not on the GPU yet is
    // looked at again once in `STABLE_FRAMES` frames, in case they came.
    let look = merged.built.map(|(built, _)| built) != Some(generation)
        || frame.is_multiple_of(STABLE_FRAMES);
    if complete || !look {
        return None;
    }
    let mut inputs: Vec<Input> = Vec::with_capacity(rooms.len());
    let mut kept_rooms: Vec<&RoomDraw> = Vec::with_capacity(rooms.len());
    for room in rooms {
        if let Some(input) = input_of(room.mesh, buffers, true, rows(room.placed)) {
            inputs.push(input);
            kept_rooms.push(room);
        }
    }
    let wanted = (generation, inputs.len());
    if merged.wanted != Some(wanted) {
        merged.wanted = Some(wanted);
        merged.since = frame;
    }
    merged.unfit = rooms.len() - inputs.len();
    if merged.built == Some(wanted) || frame.wrapping_sub(merged.since) < STABLE_FRAMES {
        return None;
    }
    merged.parts = merged_parts(device, &inputs, (per, metal), "ray_structures_rooms");
    merged.meshes = rooms.iter().map(|room| room.mesh).collect();
    merged.built = Some(wanted);

    // Upload per-geometry headers and per-triangle surface records in exact `inputs` order.
    let (room_geoms, room_tris, room_tris_cap) = surfaces;
    let geom_count = kept_rooms.len().min(ROOM_GEOMS);
    let mut geom_bytes = Vec::with_capacity(geom_count * 8);
    let mut tri_bytes = Vec::new();
    let mut tri_cursor = 0u32;
    for room in kept_rooms.iter().take(geom_count) {
        let first_tri = tri_cursor;
        let tri_count = if let Some(tris) = room.tris.as_deref() {
            tri_bytes.reserve(tris.len() * ROOM_TRI_BYTES as usize);
            for t in tris.iter() {
                let wn = room
                    .placed
                    .transform_vector3(Vec3::from_array(t.local_normal))
                    .normalize_or_zero();
                let packed_n = pack_oct_normal(wn);
                tri_bytes.extend_from_slice(&t.albedo_flags.to_le_bytes());
                tri_bytes.extend_from_slice(&t.emissive_rgb9e5.to_le_bytes());
                tri_bytes.extend_from_slice(&packed_n.to_le_bytes());
            }
            let n = tris.len().min(0x00ff_ffff) as u32;
            tri_cursor = tri_cursor.saturating_add(n);
            n
        } else {
            0
        };
        let meta = (tri_count << 8) | u32::from(room.room);
        geom_bytes.extend_from_slice(&first_tri.to_le_bytes());
        geom_bytes.extend_from_slice(&meta.to_le_bytes());
    }
    if !geom_bytes.is_empty() {
        queue.write_buffer(room_geoms, 0, &geom_bytes);
    }
    let total_tris = tri_cursor as usize;
    if total_tris > *room_tris_cap {
        let new_cap = total_tris.next_power_of_two().max(INITIAL_ROOM_TRIS);
        *room_tris = device.create_buffer(&BufferDescriptor {
            label: Some("ray_structures_room_tris"),
            size: (new_cap as u64) * ROOM_TRI_BYTES,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        *room_tris_cap = new_cap;
    }
    if !tri_bytes.is_empty() {
        queue.write_buffer(room_tris, 0, &tri_bytes);
    }

    if !inputs.is_empty() {
        ROOM_BUILDS.fetch_add(1, Ordering::Relaxed);
    }
    Some(inputs)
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
        Option<Res<crate::dangly::SwayWrites>>,
    ),
    mut ctx: RenderContext,
) {
    let Some(mut structures) = structures else {
        return;
    };
    let build_started = Instant::now();
    let structures = &mut *structures;
    if !queries.traced || queries.held {
        forget(structures, &mut ctx);
        return;
    }
    structures.frame = structures.frame.wrapping_add(1);
    let frame = structures.frame;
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
        .get(crate::dangly::SWAY.id())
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
        Posed(PosedKey),
        Swayed(PosedKey),
        Still(AssetId<Mesh>),
        Props(usize, usize),
        Rooms(usize),
    }
    let mut instances: Vec<(Of, [f32; 12], u32)> = Vec::new();
    let mut unfit = 0u64;
    let mut character_triangles = 0u64;
    let mut rigid = 0u64;
    let mut active_posed = 0u64;
    // Dirty or unbuilt character pieces to rebuild this frame: (key, first_index).
    let mut character_to_build: Vec<(PosedKey, u32)> = Vec::new();
    let mut swayed_to_build: Vec<(PosedKey, u32)> = Vec::new();
    for piece in pieces {
        match piece.placed {
            RayPlaced::Posed { first, count } => {
                let Some(source) = skinned.and_then(|_| {
                    source_of(piece.mesh, buffers, Some((first, count)), piece.opaque)
                }) else {
                    unfit += 1;
                    continue;
                };
                let key = piece.key;
                let need_build = if let Some(held) = structures.posed.get_mut(&key)
                    && held.size == source.size
                {
                    let offset_changed = held.first != first;
                    held.first = first;
                    held.shown = frame;
                    !held.built || piece.dirty || offset_changed || skinned_changed
                } else {
                    if structures.posed.contains_key(&key) {
                        BLAS_DROPPED.fetch_add(1, Ordering::Relaxed);
                    }
                    structures.posed.insert(
                        key,
                        Posed {
                            mesh: piece.mesh,
                            first,
                            blas: new_blas(&device, &source.size, true),
                            size: source.size,
                            built: false,
                            shown: frame,
                        },
                    );
                    true
                };
                if need_build {
                    character_to_build.push((key, source.indices.1));
                }
                if let Some(held) = structures.posed.get(&key) {
                    character_triangles += u64::from(held.size.index_count.unwrap_or(0) / 3);
                }
                active_posed += 1;
                instances.push((Of::Posed(key), IDENTITY, piece.number));
            }
            RayPlaced::Swayed {
                matrix,
                first,
                count,
            } => {
                let Some(&placed) = matrices.get(matrix as usize) else {
                    continue;
                };
                let Some(source) = sway_list.and_then(|_| {
                    source_of(piece.mesh, buffers, Some((first, count)), piece.opaque)
                }) else {
                    unfit += 1;
                    continue;
                };
                let key = piece.key;
                let need_build = if let Some(held) = structures.swayed.get_mut(&key)
                    && held.size == source.size
                {
                    let offset_changed = held.first != first;
                    held.first = first;
                    held.shown = frame;
                    !held.built || sway_moved || piece.dirty || offset_changed || sway_changed
                } else {
                    if structures.swayed.contains_key(&key) {
                        BLAS_DROPPED.fetch_add(1, Ordering::Relaxed);
                    }
                    structures.swayed.insert(
                        key,
                        Posed {
                            mesh: piece.mesh,
                            first,
                            blas: new_blas(&device, &source.size, true),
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
                instances.push((Of::Swayed(key), rows(placed), piece.number));
            }
            RayPlaced::Rigid(matrix) => {
                let Some(&placed) = matrices.get(matrix as usize) else {
                    continue;
                };
                if still_structure(
                    (&mut structures.still, frame),
                    piece.mesh,
                    buffers,
                    piece.opaque,
                    &device,
                ) {
                    instances.push((Of::Still(piece.mesh), rows(placed), piece.number));
                    rigid += 1;
                } else {
                    unfit += 1;
                }
            }
        }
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
            (&mut structures.merged_props[kind], kind),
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
        if still_structure(
            (&mut structures.still, frame),
            prop.mesh,
            buffers,
            prop.opaque,
            &device,
        ) {
            instances.push((Of::Still(prop.mesh), rows(prop.placed), prop.number));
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
                instances.push((
                    Of::Props(kind, chunk_idx),
                    IDENTITY,
                    MERGED | chunk.part.base,
                ));
            }
        }
    }
    let structures_props = props.len();
    structures.props = props;
    // The rooms come last.
    let rooms = std::mem::take(&mut structures.rooms);
    let room_inputs = settle_rooms(
        &mut structures.merged_rooms,
        (&rooms, structures.rooms_generation),
        (frame, per, queries.metal),
        buffers,
        (&device, &queue),
        (
            &structures.room_geoms,
            &mut structures.room_tris,
            &mut structures.room_tris_cap,
        ),
    );
    for (at, part) in structures.merged_rooms.parts.iter().enumerate() {
        instances.push((Of::Rooms(at), IDENTITY, ROOM | (part.base & 0xffff)));
    }
    let room_meshes = rooms.len();
    structures.rooms = rooms;
    let dropped = instances.len().saturating_sub(INSTANCES);
    instances.truncate(INSTANCES);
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
            Of::Posed(_) | Of::Swayed(_) | Of::Rooms(_) => {}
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
    let mut valid_char_builds: Vec<(PosedKey, u32)> = Vec::new();
    if skinned.is_some() {
        for (key, first_index) in character_to_build {
            if let Some(held) = structures.posed.get_mut(&key)
                && allocator.mesh_index_slice(&held.mesh).is_some()
            {
                held.built = true;
                valid_char_builds.push((key, first_index));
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
                MASK | CHAR_MASK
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
                Of::Rooms(at) => merged_rooms.parts.get(*at).map(|part| &part.blas),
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
            + merged_rooms.parts.len(),
    );
    if let Some(skinned) = skinned {
        for (key, first_index) in &valid_char_builds {
            if let Some(held) = posed.get(key)
                && let Some(indices) = allocator.mesh_index_slice(&held.mesh)
            {
                all_blas.push(BlasBuildEntry {
                    blas: &held.blas,
                    geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
                        size: &held.size,
                        vertex_buffer: skinned,
                        first_vertex: held.first,
                        vertex_stride: skin_once::PLACED,
                        index_buffer: Some(indices.buffer),
                        first_index: Some(*first_index),
                        transform_buffer: None,
                        transform_buffer_offset: None,
                    }]),
                });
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
                        vertex_stride: crate::dangly::SLOT_BYTES as u64,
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
    if let Some(inputs) = room_inputs.as_deref() {
        all_blas.extend(part_entries(&merged_rooms.parts, inputs, per));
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
    let room_geometries: u64 = merged_rooms
        .parts
        .iter()
        .map(|part| u64::from(part.geometries))
        .sum();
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
    ROOM_STRUCTURES.store(merged_rooms.parts.len() as u64, Ordering::Relaxed);
    ROOM_GEOMETRIES.store(room_geometries, Ordering::Relaxed);
    ROOM_TRIANGLES.store(
        merged_rooms.parts.iter().map(|part| part.triangles).sum(),
        Ordering::Relaxed,
    );
    ROOM_MESHES.store(room_meshes as u64, Ordering::Relaxed);
    ROOM_UNFIT.store(merged_rooms.unfit as u64, Ordering::Relaxed);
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
        && structures.merged_rooms.parts.is_empty()
        && structures.merged_rooms.built.is_none()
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
/// none yet, to be built this frame. False when the mesh cannot have one.
fn still_structure(
    (held, frame): (&mut HashMap<AssetId<Mesh>, Still>, u32),
    id: AssetId<Mesh>,
    buffers: (&RenderAssets<RenderMesh>, &MeshAllocator),
    opaque: bool,
    device: &RenderDevice,
) -> bool {
    let Some(source) = source_of(id, buffers, None, opaque) else {
        return false;
    };
    // A mesh written anew with another size gets a new structure.
    if let Some(kept) = held.get(&id)
        && kept.size.vertex_count == source.size.vertex_count
        && kept.size.index_count == source.size.index_count
    {
        return true;
    }
    if held.contains_key(&id) {
        BLAS_DROPPED.fetch_add(1, Ordering::Relaxed);
    }
    held.insert(
        id,
        Still {
            blas: new_blas(device, &source.size, false),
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
